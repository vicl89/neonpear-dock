use std::ffi::c_void;
use std::time::Instant;

use dock_core::physics::FrameLayout;
use dock_render::DockRenderer;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, Region},
    delegate_compositor,
    delegate_layer,
    delegate_output,
    delegate_shm,
    output::{OutputHandler, OutputState},
    shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    shell::WaylandSurface,
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use wayland_client::{
    protocol::{wl_output, wl_shm, wl_surface},
    Connection, QueueHandle, Proxy,
};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{self, WpFractionalScaleV1};

use crate::{stack_thumbs, BlurController, DockApp, EdgeTrigger, StackLayout, DODGE_HIDE_DELAY_MS};

impl DockApp {
    pub(super) fn connected_monitor_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .output_state
            .outputs()
            .filter_map(|o| self.output_state.info(&o).and_then(|i| i.name))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    fn find_output_by_name(&self, preferred: &str) -> Option<wl_output::WlOutput> {
        let target = preferred.trim();
        if target.is_empty() {
            return None;
        }
        self.output_state.outputs().find(|o| {
            self.output_state
                .info(o)
                .and_then(|i| i.name)
                .is_some_and(|n| n.eq_ignore_ascii_case(target))
        })
    }

    pub(super) fn recreate_layer_surface(&mut self, target_output: Option<&wl_output::WlOutput>, bound_name: Option<String>) {
        tracing::info!(monitor = ?bound_name, "Recreando layer_surface para cambio de monitor");
        // Liberar renderer y objetos de escalado antes de destruir la wl_surface anterior
        self.renderer = None;
        if let Some(fs) = self.fractional_scale.take() {
            fs.destroy();
        }
        if let Some(vp) = self.viewport.take() {
            vp.destroy();
        }
        self.fan_stack = None;
            stack_thumbs::cancel_pending();
        self.window_preview = None;
        self.clear_media_preview();
        self.preview_hover_idx = None;
        self.preview_open_deadline = None;
        self.preview_close_deadline = None;
        self.set_window_peek(None);
        let surface = self.compositor_state.create_surface(&self.qh);
        let layer_surface = self.layer_shell.create_layer_surface(
            &self.qh,
            surface,
            Layer::Overlay,
            Some("dock"),
            target_output,
        );
        let anchor = match self.config.position {
            dock_core::DockPosition::Bottom => Anchor::BOTTOM,
            dock_core::DockPosition::Top => Anchor::TOP,
            dock_core::DockPosition::Left => Anchor::LEFT,
            dock_core::DockPosition::Right => Anchor::RIGHT,
        };
        let (canvas_w, canvas_h) = self.physics.canvas_size(&self.config);
        let resting_pill_h = (self.config.icon_size + self.config.pill_padding_y * 2.0).round() as i32;
        layer_surface.set_anchor(anchor);
        layer_surface.set_size(canvas_w, canvas_h);
        layer_surface.set_margin(0, 0, 0, 0);
        if self.config.hiding_enabled() {
            layer_surface.set_exclusive_zone(-1);
        } else {
            layer_surface.set_exclusive_zone(resting_pill_h + self.config.bottom_margin);
        }
        layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);

        self.blur = BlurController::new(
            self.config.blur_mode,
            &self.config.namespace,
            &self.globals,
            layer_surface.wl_surface(),
            &self.qh,
        );
        self.frame_pending = false;
        self.surface_needs_recreate = false;
        if let (Some(mgr), Some(vp_mgr)) = (&self.fractional_scale_manager, &self.viewporter) {
            self.fractional_scale = Some(mgr.get_fractional_scale(layer_surface.wl_surface(), &self.qh, ()));
            self.viewport = Some(vp_mgr.get_viewport(layer_surface.wl_surface(), &self.qh, ()));
        }
        self.active_output = target_output.cloned();
        self.bound_monitor = bound_name;
        self.layer_surface = layer_surface;
        self.layer_surface.commit();
        let _ = self.conn.flush();
    }

    pub(super) fn is_follow_cursor_mode(&self) -> bool {
        self.config
            .monitor
            .as_deref()
            .map_or("", str::trim)
            .is_empty()
    }

    pub(super) fn sync_edge_triggers(&mut self) {
        if !self.is_follow_cursor_mode() {
            self.edge_triggers.clear();
            return;
        }

        let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        if outputs.len() <= 1 {
            self.edge_triggers.clear();
            return;
        }

        if self.edge_triggers_position != self.config.position {
            self.edge_triggers.clear();
            self.edge_triggers_position = self.config.position;
        }

        let active = self.active_output.as_ref();
        self.edge_triggers.retain(|t| {
            outputs.iter().any(|o| o == &t.output) && active != Some(&t.output)
        });

        let (anchor, size) = match self.config.position {
            dock_core::DockPosition::Bottom => {
                (Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT, (0, 2))
            }
            dock_core::DockPosition::Top => (Anchor::TOP | Anchor::LEFT | Anchor::RIGHT, (0, 2)),
            dock_core::DockPosition::Left => (Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM, (2, 0)),
            dock_core::DockPosition::Right => {
                (Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM, (2, 0))
            }
        };

        for output in outputs {
            if active == Some(&output)
                || self.edge_triggers.iter().any(|t| t.output == output)
            {
                continue;
            }
            let surface = self.compositor_state.create_surface(&self.qh);
            let layer_surface = self.layer_shell.create_layer_surface(
                &self.qh,
                surface,
                Layer::Overlay,
                Some("neonpear-edge-trigger"),
                Some(&output),
            );
            layer_surface.set_anchor(anchor);
            layer_surface.set_size(size.0, size.1);
            layer_surface.set_margin(0, 0, 0, 0);
            layer_surface.set_exclusive_zone(-1);
            layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
            layer_surface.commit();

            self.edge_triggers.push(EdgeTrigger {
                output,
                layer_surface,
                _pool: None,
                _buffer: None,
            });
        }
        let _ = self.conn.flush();
    }

    pub(super) fn apply_monitor_config(&mut self) {
        let desired = self
            .config
            .monitor
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string);
        if desired == self.bound_monitor {
            self.sync_edge_triggers();
            return;
        }
        match desired {
            Some(name) => {
                if let Some(out) = self.find_output_by_name(&name) {
                    self.recreate_layer_surface(Some(&out), Some(name));
                }
            }
            None => {
                let current = self.active_output.clone();
                self.recreate_layer_surface(current.as_ref(), None);
            }
        }
        self.sync_edge_triggers();
    }

    /// Traduce coordenadas locales del dock a coordenadas lógicas sobre el monitor activo.
    pub(super) fn dock_to_output_pos(&self, local_x: f32, local_y: f32) -> (f32, f32) {
        let output = self
            .active_output
            .clone()
            .or_else(|| self.output_state.outputs().next());
        let (ow, oh) = output
            .and_then(|o| self.output_state.info(&o))
            .and_then(|info| {
                info.logical_size.or_else(|| {
                    info.modes
                        .iter()
                        .find(|m| m.current)
                        .map(|m| m.dimensions)
                })
            })
            .unwrap_or((self.logical_width as i32, self.logical_height as i32));
        let ow = ow.max(1) as f32;
        let oh = oh.max(1) as f32;
        let lw = self.logical_width.max(1) as f32;
        let lh = self.logical_height.max(1) as f32;
        let (ox, oy) = match self.config.position {
            dock_core::DockPosition::Bottom => ((ow - lw) * 0.5, oh - lh),
            dock_core::DockPosition::Top => ((ow - lw) * 0.5, 0.0),
            dock_core::DockPosition::Left => (0.0, (oh - lh) * 0.5),
            dock_core::DockPosition::Right => (ow - lw, (oh - lh) * 0.5),
        };
        (ox + local_x, oy + local_y)
    }

    /// Calcula el rectángulo global `(x, y, ancho, alto)` de la píldora en reposo sobre el monitor activo.
    pub(super) fn dock_global_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let output = self
            .active_output
            .clone()
            .or_else(|| self.output_state.outputs().next())?;
        let info = self.output_state.info(&output)?;

        let (ox, oy) = info.logical_position.unwrap_or(info.location);
        let (ow, oh) = info.logical_size.or_else(|| {
            info.modes
                .iter()
                .find(|m| m.current)
                .map(|m| m.dimensions)
        })?;

        let (pill_w, pill_h) = self.physics.resting_pill_size(&self.config);
        let margin = self.config.bottom_margin.max(0);
        let (dx, dy, dw, dh) = if self.config.position.is_vertical() {
            let dw = pill_w.ceil() as i32 + margin;
            let dh = pill_h.ceil() as i32;
            let dy = oy + (oh - dh) / 2;
            let dx = match self.config.position {
                dock_core::DockPosition::Left => ox,
                dock_core::DockPosition::Right => ox + ow - dw,
                _ => ox,
            };
            (dx, dy, dw, dh)
        } else {
            let dw = pill_w.ceil() as i32;
            let dh = pill_h.ceil() as i32 + margin;
            let dx = ox + (ow - dw) / 2;
            let dy = match self.config.position {
                dock_core::DockPosition::Top => oy,
                _ => oy + oh - dh,
            };
            (dx, dy, dw, dh)
        };
        Some((dx, dy, dw, dh))
    }

    fn update_max_axis_extent(&mut self) -> bool {
        let extent = self
            .active_output
            .clone()
            .or_else(|| self.output_state.outputs().next())
            .and_then(|out| self.output_state.info(&out))
            .and_then(|info| {
                info.logical_size.or_else(|| {
                    info.modes
                        .iter()
                        .find(|m| m.current)
                        .map(|m| m.dimensions)
                })
            })
            .map(|(ow, oh)| {
                if self.config.position.is_vertical() {
                    oh as f32
                } else {
                    ow as f32
                }
            });
        self.physics.set_max_axis_extent(extent)
    }

    pub(super) fn sync_canvas_size(&mut self) -> bool {
        self.update_max_axis_extent();
        let (target_w, target_h) = self.physics.canvas_size(&self.config);
        if target_w != self.requested_width || target_h != self.requested_height {
            self.requested_width = target_w;
            self.requested_height = target_h;
            self.layer_surface.set_size(target_w, target_h);
            self.layer_surface.commit();
            return true;
        }
        false
    }

    pub(super) fn update_input_region(&mut self, layout: &FrameLayout) {
        let ch = layout.canvas_height as i32;
        let cw = layout.canvas_width as i32;
        let mut rects = Vec::new();
        let hiding = self.config.hiding_enabled();

        let base_rect =
            if hiding && self.physics.is_hidden() && layout.hide_progress > 0.95 {
                if self.config.position.is_vertical() {
                    let strip_w = 4;
                    let y0 = (layout.pill.y - 16.0).floor().max(0.0) as i32;
                    let y1 = (layout.pill.y + layout.pill.height + 16.0)
                        .ceil()
                        .min(ch as f32) as i32;
                    let strip_x = if self.config.position == dock_core::DockPosition::Left {
                        0
                    } else {
                        (cw - strip_w).max(0)
                    };
                    (strip_x, y0, strip_w, (y1 - y0).max(48))
                } else {
                    let strip_h = 4;
                    let x0 = (layout.pill.x - 16.0).floor().max(0.0) as i32;
                    let x1 = (layout.pill.x + layout.pill.width + 16.0)
                        .ceil()
                        .min(cw as f32) as i32;
                    let strip_y = if self.config.position == dock_core::DockPosition::Top {
                        0
                    } else {
                        (ch - strip_h).max(0)
                    };
                    (x0, strip_y, (x1 - x0).max(48), strip_h)
                }
            } else {
                let mut min_x = layout.pill.x;
                let mut min_y = layout.pill.y;
                let mut max_x = layout.pill.x + layout.pill.width;
                let mut max_y = layout.pill.y + layout.pill.height;

                for icon in &layout.icons {
                    min_x = min_x.min(icon.x);
                    min_y = min_y.min(icon.y);
                    max_x = max_x.max(icon.x + icon.width);
                    max_y = max_y.max(icon.y + icon.height);
                }

                if hiding {
                    let margin = self.config.bottom_margin.max(0) as f32;
                    match self.config.position {
                        dock_core::DockPosition::Top => {
                            min_y = 0.0;
                            if !self.physics.is_hidden() {
                                max_y = max_y.max(layout.pill.height + margin);
                            } else {
                                max_y = max_y.max(4.0);
                            }
                        }
                        dock_core::DockPosition::Bottom => {
                            max_y = ch as f32;
                            if !self.physics.is_hidden() {
                                min_y = min_y.min(ch as f32 - layout.pill.height - margin);
                            } else {
                                min_y = min_y.min((ch - 4) as f32);
                            }
                        }
                        dock_core::DockPosition::Left => {
                            min_x = 0.0;
                            if !self.physics.is_hidden() {
                                max_x = max_x.max(layout.pill.width + margin);
                            } else {
                                max_x = max_x.max(4.0);
                            }
                        }
                        dock_core::DockPosition::Right => {
                            max_x = cw as f32;
                            if !self.physics.is_hidden() {
                                min_x = min_x.min(cw as f32 - layout.pill.width - margin);
                            } else {
                                min_x = min_x.min((cw - 4) as f32);
                            }
                        }
                    }
                }

                let x0 = min_x.floor().clamp(0.0, cw as f32) as i32;
                let y0 = min_y.floor().clamp(0.0, ch as f32) as i32;
                let x1 = max_x.ceil().clamp(0.0, cw as f32) as i32;
                let y1 = max_y.ceil().clamp(0.0, ch as f32) as i32;
                (x0, y0, x1 - x0, y1 - y0)
            };

        if base_rect.2 > 0 && base_rect.3 > 0 {
            rects.push(base_rect);
        }

        // Cuando hay popover de carpeta (Grid/List) abierto, añadimos su caja y puente a la píldora
        if let Some(ref fs) = self.fan_stack {
            let box_rect = match &fs.layout {
                StackLayout::Grid(gl) => Some(gl.box_rect),
                StackLayout::List(ll) => Some(ll.box_rect),
                StackLayout::Fan(_) => None,
            };
            if let Some([bx, by, bw, bh]) = box_rect {
                let (sx0, sx1, sy0, sy1) = match self.config.position {
                    dock_core::DockPosition::Left => (
                        (layout.pill.x + layout.pill.width - 4.0).min(bx - 4.0).floor().clamp(0.0, cw as f32) as i32,
                        (bx + bw + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                        (by - 4.0).floor().clamp(0.0, ch as f32) as i32,
                        (by + bh + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                    ),
                    dock_core::DockPosition::Right => (
                        (bx - 4.0).floor().clamp(0.0, cw as f32) as i32,
                        (layout.pill.x + 4.0).max(bx + bw + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                        (by - 4.0).floor().clamp(0.0, ch as f32) as i32,
                        (by + bh + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                    ),
                    dock_core::DockPosition::Top => (
                        (bx - 4.0).floor().clamp(0.0, cw as f32) as i32,
                        (bx + bw + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                        (layout.pill.y + layout.pill.height - 4.0).min(by - 4.0).floor().clamp(0.0, ch as f32) as i32,
                        (by + bh + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                    ),
                    dock_core::DockPosition::Bottom => (
                        (bx - 4.0).floor().clamp(0.0, cw as f32) as i32,
                        (bx + bw + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                        (by - 4.0).floor().clamp(0.0, ch as f32) as i32,
                        (layout.pill.y + 4.0).max(by + bh + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                    ),
                };
                if sx1 > sx0 && sy1 > sy0 {
                    rects.push((sx0, sy0, sx1 - sx0, sy1 - sy0));
                }
            }
        }

        // Cuando hay vista previa de ventanas o tarjeta multimedia abierta, añadimos su caja y puente a la píldora
        let hover_popover_box = self
            .window_preview
            .as_ref()
            .and_then(|wp| wp.layout.as_ref().map(|pl| pl.box_rect))
            .or_else(|| {
                self.media_preview
                    .as_ref()
                    .and_then(|mp| mp.layout.as_ref().map(|ml| ml.box_rect))
            });
        if let Some([bx, by, bw, bh]) = hover_popover_box {
            let (px0, px1, py0, py1) = match self.config.position {
                dock_core::DockPosition::Left => (
                    (layout.pill.x + layout.pill.width - 4.0)
                        .min(bx - 4.0)
                        .floor()
                        .clamp(0.0, cw as f32) as i32,
                    (bx + bw + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                    (by - 4.0).floor().clamp(0.0, ch as f32) as i32,
                    (by + bh + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                ),
                dock_core::DockPosition::Right => (
                    (bx - 4.0).floor().clamp(0.0, cw as f32) as i32,
                    (layout.pill.x + 4.0)
                        .max(bx + bw + 4.0)
                        .ceil()
                        .clamp(0.0, cw as f32) as i32,
                    (by - 4.0).floor().clamp(0.0, ch as f32) as i32,
                    (by + bh + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                ),
                dock_core::DockPosition::Top => (
                    (bx - 4.0).floor().clamp(0.0, cw as f32) as i32,
                    (bx + bw + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                    (layout.pill.y + layout.pill.height - 4.0)
                        .min(by - 4.0)
                        .floor()
                        .clamp(0.0, ch as f32) as i32,
                    (by + bh + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                ),
                dock_core::DockPosition::Bottom => (
                    (bx - 4.0).floor().clamp(0.0, cw as f32) as i32,
                    (bx + bw + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                    (by - 4.0).floor().clamp(0.0, ch as f32) as i32,
                    (layout.pill.y + 4.0)
                        .max(by + bh + 4.0)
                        .ceil()
                        .clamp(0.0, ch as f32) as i32,
                ),
            };
            if px1 > px0 && py1 > py0 {
                rects.push((px0, py0, px1 - px0, py1 - py0));
            }
        }

        // Cuando hay menú abierto, añadimos su caja y el puente continuo hasta la píldora
        if self.physics.is_menu_open() {
            if let Some(menu) = &layout.menu {
                let (mx0, mx1, my0, my1) = match self.config.position {
                    dock_core::DockPosition::Left => {
                        let bridge_left = (layout.pill.x + layout.pill.width - 4.0).min(menu.x - 4.0);
                        (
                            bridge_left.floor().clamp(0.0, cw as f32) as i32,
                            (menu.x + menu.width + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                            (menu.y - 4.0).floor().clamp(0.0, ch as f32) as i32,
                            (menu.y + menu.height + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                        )
                    }
                    dock_core::DockPosition::Right => {
                        let bridge_right = (layout.pill.x + 4.0).max(menu.x + menu.width + 4.0);
                        (
                            (menu.x - 4.0).floor().clamp(0.0, cw as f32) as i32,
                            bridge_right.ceil().clamp(0.0, cw as f32) as i32,
                            (menu.y - 4.0).floor().clamp(0.0, ch as f32) as i32,
                            (menu.y + menu.height + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                        )
                    }
                    dock_core::DockPosition::Top => {
                        let bridge_top = (layout.pill.y + layout.pill.height - 4.0).min(menu.y - 4.0);
                        (
                            (menu.x - 4.0).floor().clamp(0.0, cw as f32) as i32,
                            (menu.x + menu.width + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                            bridge_top.floor().clamp(0.0, ch as f32) as i32,
                            (menu.y + menu.height + 4.0).ceil().clamp(0.0, ch as f32) as i32,
                        )
                    }
                    dock_core::DockPosition::Bottom => {
                        let bridge_bottom = (layout.pill.y + 4.0).max(menu.anchor_y + 4.0);
                        (
                            (menu.x - 4.0).floor().clamp(0.0, cw as f32) as i32,
                            (menu.x + menu.width + 4.0).ceil().clamp(0.0, cw as f32) as i32,
                            (menu.y - 4.0).floor().clamp(0.0, ch as f32) as i32,
                            bridge_bottom.ceil().clamp(0.0, ch as f32) as i32,
                        )
                    }
                };
                if mx1 > mx0 && my1 > my0 {
                    rects.push((mx0, my0, mx1 - mx0, my1 - my0));
                }
            }
        }

        if self.fan_stack.is_some() {
            rects.clear();
            rects.push((0, 0, cw, ch));
        }

        if rects.is_empty() || self.last_input_rects == rects {
            return;
        }
        self.last_input_rects = rects.clone();

        if let Ok(region) = Region::new(&self.compositor_state) {
            for (x, y, w, h) in rects {
                region.add(x, y, w, h);
            }
            self.layer_surface
                .wl_surface()
                .set_input_region(Some(region.wl_region()));
        }
    }

    pub(super) fn max_icon_phys_px(&self) -> u32 {
        let base = if self.config.magnification_enabled {
            self.config.max_icon_size.max(self.config.icon_size)
        } else {
            self.config.icon_size
        };
        (base * self.scale_factor).ceil() as u32
    }

    fn physical_surface_size(&self) -> (u32, u32) {
        let w = (self.logical_width as f32 * self.scale_factor)
            .round()
            .max(1.0) as u32;
        let h = (self.logical_height as f32 * self.scale_factor)
            .round()
            .max(1.0) as u32;
        (w, h)
    }

    fn apply_surface_scale_and_viewport(&self, surface: &wl_surface::WlSurface) {
        if let Some(ref vp) = self.viewport {
            surface.set_buffer_scale(1);
            if self.logical_width > 0 && self.logical_height > 0 {
                vp.set_destination(self.logical_width as i32, self.logical_height as i32);
            }
        } else {
            surface.set_buffer_scale(self.scale_factor.round().max(1.0) as i32);
        }
    }

    fn apply_scale_factor(&mut self, new_scale: f32) {
        let clamped = new_scale.clamp(0.5, 4.0);
        if (clamped - self.scale_factor).abs() < 0.001 {
            return;
        }
        self.scale_factor = clamped;
        let surface = self.layer_surface.wl_surface().clone();
        self.apply_surface_scale_and_viewport(&surface);

        if self.logical_width == 0 || self.logical_height == 0 {
            return;
        }
        let (phys_w, phys_h) = self.physical_surface_size();
        let icon_px = self.max_icon_phys_px();
        if let Some(renderer) = &mut self.renderer {
            renderer.resize(phys_w, phys_h, self.scale_factor);
            renderer.sync_icons(&self.entries, icon_px);
            self.draw();
        }
    }
}

impl CompositorHandler for DockApp {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        if surface != self.layer_surface.wl_surface() {
            return;
        }
        if self.fractional_scale.is_some() && self.viewport.is_some() {
            return;
        }
        self.apply_scale_factor(new_factor.max(1) as f32);
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self.drag_ghost.as_ref().is_some_and(|g| g.is_surface(surface)) {
            let keep = self
                .drag_ghost
                .as_mut()
                .is_some_and(|g| g.tick_fade(qh));
            if !keep {
                self.drag_ghost = None;
            }
            return;
        }
        self.frame_pending = false;
        if self.dirty || self.animating {
            self.dirty = false;
            self.draw();
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        if surface != self.layer_surface.wl_surface() {
            return;
        }
        self.active_output = Some(output.clone());
        if self.evaluate_hide_state(DODGE_HIDE_DELAY_MS) {
            self.request_redraw();
        }
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for DockApp {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let matches_preferred = self
            .config
            .monitor
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .and_then(|preferred| {
                self.output_state
                    .info(&output)
                    .and_then(|info| info.name)
                    .map(|name| name.eq_ignore_ascii_case(preferred.trim()))
            })
            .unwrap_or(false);

        if self.surface_needs_recreate {
            let bound = if matches_preferred {
                self.config.monitor.clone().map(|m| m.trim().to_string())
            } else {
                None
            };
            tracing::info!("Monitor detectado tras desconexión; restaurando superficie del dock");
            self.recreate_layer_surface(Some(&output), bound);
        } else if matches_preferred {
            let pref = self.config.monitor.clone().map(|m| m.trim().to_string());
            if self.bound_monitor != pref {
                self.recreate_layer_surface(Some(&output), pref);
            }
        }
        if matches_preferred || self.active_output.is_none() {
            self.active_output = Some(output);
            if self.update_max_axis_extent() {
                self.sync_canvas_size();
                self.request_redraw();
            }
        }
        self.sync_edge_triggers();
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        let extent_changed = self.update_max_axis_extent();
        let hide_changed = self.evaluate_hide_state(DODGE_HIDE_DELAY_MS);
        if extent_changed {
            self.sync_canvas_size();
        }
        if extent_changed || hide_changed {
            self.request_redraw();
        }
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let was_active = self.active_output.as_ref() == Some(&output);
        let destroyed_name = self.output_state.info(&output).and_then(|i| i.name);
        let was_bound = self.bound_monitor.as_deref().is_some_and(|bound| {
            destroyed_name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(bound))
        });

        if was_bound || was_active {
            self.bound_monitor = None;
        }
        if was_active {
            self.active_output = None;
            if let Some(fallback) = self.output_state.outputs().find(|o| o != &output) {
                tracing::info!("Monitor activo desconectado; migrando dock a otro monitor");
                self.recreate_layer_surface(Some(&fallback), None);
            }
        }
        self.sync_edge_triggers();
    }
}

impl LayerShellHandler for DockApp {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.drag_ghost.as_ref().is_some_and(|g| g.is_surface(layer.wl_surface())) {
            self.drag_ghost = None;
            return;
        }
        if self.edge_triggers.iter().any(|t| t.layer_surface.wl_surface() == layer.wl_surface()) {
            self.edge_triggers
                .retain(|t| t.layer_surface.wl_surface() != layer.wl_surface());
            return;
        }
        if layer.wl_surface() != self.layer_surface.wl_surface() {
            return;
        }
        let fallback = self
            .output_state
            .outputs()
            .find(|o| self.active_output.as_ref() != Some(o));
        if let Some(target) = fallback {
            tracing::warn!("Superficie layer cerrada por el compositor; migrando a monitor disponible");
            self.recreate_layer_surface(Some(&target), None);
            self.sync_edge_triggers();
        } else {
            tracing::warn!("Superficie layer cerrada sin monitores activos; esperando reconexión de salida");
            self.renderer = None;
            if let Some(fs) = self.fractional_scale.take() {
                fs.destroy();
            }
            if let Some(vp) = self.viewport.take() {
                vp.destroy();
            }
            self.active_output = None;
            self.bound_monitor = None;
            self.frame_pending = false;
            self.surface_needs_recreate = true;
        }
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if self.drag_ghost.as_ref().is_some_and(|g| g.is_surface(layer.wl_surface())) {
            if let Some(ref mut ghost) = self.drag_ghost {
                ghost.on_configure(qh);
            }
            return;
        }
        if let Some(trigger) = self
            .edge_triggers
            .iter_mut()
            .find(|t| t.layer_surface.wl_surface() == layer.wl_surface())
        {
            let w = configure.new_size.0.max(1);
            let h = configure.new_size.1.max(1);
            let stride = (w * 4) as i32;
            let byte_len = (w * h * 4) as usize;
            if let Ok(mut pool) = SlotPool::new(byte_len, &self.shm) {
                if let Ok((buffer, canvas)) =
                    pool.create_buffer(w as i32, h as i32, stride, wl_shm::Format::Argb8888)
                {
                    canvas.fill(0);
                    let surface = trigger.layer_surface.wl_surface();
                    surface.attach(Some(buffer.wl_buffer()), 0, 0);
                    surface.damage_buffer(0, 0, w as i32, h as i32);
                    surface.commit();
                    trigger._buffer = Some(buffer);
                    trigger._pool = Some(pool);
                }
            }
            return;
        }
        let old_w = self.logical_width;
        let old_h = self.logical_height;

        if configure.new_size.0 > 0 {
            self.logical_width = configure.new_size.0;
        }
        if configure.new_size.1 > 0 {
            self.logical_height = configure.new_size.1;
        }

        if old_w != self.logical_width || old_h != self.logical_height {
            self.physics
                .adjust_cursor_for_resize(old_w, old_h, self.logical_width, self.logical_height);
        }

        let (phys_w, phys_h) = self.physical_surface_size();
        self.apply_surface_scale_and_viewport(layer.wl_surface());

        let icon_px = self.max_icon_phys_px();
        if let Some(renderer) = &mut self.renderer {
            renderer.resize(phys_w, phys_h, self.scale_factor);
            renderer.sync_icons(&self.entries, icon_px);
        } else {
            let display_ptr = self.conn.backend().display_ptr().cast::<c_void>();
            let surface_ptr = layer.wl_surface().id().as_ptr().cast::<c_void>();
            match unsafe {
                DockRenderer::new(
                    display_ptr,
                    surface_ptr,
                    phys_w,
                    phys_h,
                    self.scale_factor,
                )
            } {
                Ok(mut r) => {
                    r.sync_icons(&self.entries, icon_px);
                    r.set_text_styles(self.config.tooltip_text, self.config.stack_text);
                    self.renderer = Some(r);
                }
                Err(e) => {
                    tracing::error!("No se pudo iniciar DockRenderer: {e}");
                    self.exit = true;
                    return;
                }
            }
        }

        if !self.frame_pending {
            self.last_tick = Instant::now();
        }
        self.draw();
    }
}

delegate_compositor!(DockApp);
delegate_output!(DockApp);

impl ShmHandler for DockApp {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_shm!(DockApp);
delegate_layer!(DockApp);

impl wayland_client::Dispatch<WpFractionalScaleV1, ()> for DockApp {
    fn event(
        state: &mut Self,
        proxy: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.fractional_scale.as_ref() != Some(proxy) {
            return;
        }
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            let new_scale = (scale.max(60) as f32) / 120.0;
            tracing::debug!(raw_scale = scale, scale = new_scale, "Escala fraccional preferida recibida");
            state.apply_scale_factor(new_scale);
        }
    }
}
