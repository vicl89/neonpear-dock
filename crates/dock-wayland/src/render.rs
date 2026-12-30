use std::time::{Duration, Instant};

use dock_core::desktop::DockEntryKind;
use dock_core::HideMode;
use smithay_client_toolkit::{
    shell::wlr_layer::KeyboardInteractivity,
    shell::WaylandSurface,
};

use crate::{DockApp, screenshot, stack_thumbs, StackLayout, WindowPreviewState};

impl DockApp {
    pub(super) fn should_hide_now(&self) -> bool {
        match self.config.effective_hide_mode() {
            HideMode::None => false,
            HideMode::AutoHide => true,
            HideMode::DodgeWindows => self.window_tracker.is_dock_obstructed(
                self.dock_global_rect(),
                false,
                &self.config.namespace,
            ),
            HideMode::DodgeActive => self.window_tracker.is_dock_obstructed(
                self.dock_global_rect(),
                true,
                &self.config.namespace,
            ),
        }
    }

    /// Evalúa si el dock debe ocultarse o mostrarse según el modo activo y las ventanas abiertas.
    /// Devuelve `true` si cambió inmediatamente el estado de visibilidad.
    pub(super) fn evaluate_hide_state(&mut self, delay_ms: u64) -> bool {
        if !self.config.hiding_enabled() {
            self.hide_deadline = None;
            return self.physics.set_hidden(false);
        }

        if self.physics.is_cursor_inside() || self.physics.has_menu() {
            self.hide_deadline = None;
            return self.physics.set_hidden(false);
        }

        if self.should_hide_now() {
            if !self.physics.is_hidden() && self.hide_deadline.is_none() {
                self.hide_deadline = Some(Instant::now() + Duration::from_millis(delay_ms));
            }
            false
        } else {
            self.hide_deadline = None;
            self.physics.set_hidden(false)
        }
    }

    pub(super) fn set_window_peek(&mut self, uuid: Option<String>) {
        let effective = if self.config.aero_peek { uuid } else { None };
        if self.peeked_uuid != effective {
            self.peeked_uuid = effective.clone();
            screenshot::highlight_windows(effective.into_iter().collect());
        }
    }

    pub(super) fn open_window_preview_for(&mut self, idx: usize) -> bool {
        if !self.config.show_window_previews {
            return false;
        }
        let Some(entry) = self.entries.get(idx) else {
            return false;
        };
        let DockEntryKind::App(ref app) = entry.kind else {
            return false;
        };
        let windows = self.window_tracker.preview_windows_for_app(app);
        if windows.is_empty() {
            return false;
        }
        let same_already_open = self.window_preview.as_ref().is_some_and(|p| {
            p.entry_idx == idx && p.entry_key == entry.key && p.windows == windows
        });
        if same_already_open {
            return false;
        }
        let targets: Vec<(u64, String)> = windows
            .iter()
            .filter(|w| !w.uuid.is_empty())
            .map(|w| (w.id, w.uuid.clone()))
            .collect();
        self.window_preview = Some(WindowPreviewState {
            entry_idx: idx,
            entry_key: entry.key.clone(),
            app_name: app.name.clone(),
            windows,
            thumbnails: std::collections::HashMap::new(),
            layout: None,
            hovered_card: None,
            hovered_close: None,
            dirty: true,
        });
        let cap_scale = self
            .config
            .window_preview_scale
            .clamp(
                dock_core::preview::PREVIEW_SCALE_MIN,
                dock_core::preview::PREVIEW_SCALE_MAX,
            )
            * self.scale_factor.max(1.0);
        let cap_w = (460.0 * cap_scale).round().clamp(460.0, 1280.0) as u32;
        let cap_h = (288.0 * cap_scale).round().clamp(288.0, 800.0) as u32;
        screenshot::request_window_thumbnails(targets, cap_w, cap_h, self.event_tx.clone());
        true
    }

    pub(super) fn clear_window_preview(&mut self) -> bool {
        self.preview_open_deadline = None;
        self.preview_close_deadline = None;
        self.preview_hover_idx = None;
        self.set_window_peek(None);
        self.window_preview.take().is_some()
    }

    pub(super) fn next_timeout(&self) -> Option<Duration> {
        let now = Instant::now();
        let mut min_dur: Option<Duration> = None;
        for deadline in [
            self.hide_deadline,
            self.menu_leave_deadline,
            self.preview_open_deadline,
            self.preview_close_deadline,
        ]
            .into_iter()
            .flatten()
        {
            let dur = deadline.saturating_duration_since(now);
            min_dur = Some(match min_dur {
                Some(cur) => cur.min(dur),
                None => dur,
            });
        }
        min_dur
    }

    pub(super) fn check_deadlines(&mut self) {
        let now = Instant::now();

        if let Some(deadline) = self.menu_leave_deadline {
            if now >= deadline {
                self.menu_leave_deadline = None;
                if !self.physics.is_cursor_inside() && self.physics.close_menu() {
                    if self.config.hiding_enabled() && self.should_hide_now() {
                        self.hide_deadline = Some(
                            now + Duration::from_millis(self.config.auto_hide_delay_ms),
                        );
                    }
                    self.request_redraw();
                }
            }
        }

        if let Some(deadline) = self.preview_open_deadline {
            if now >= deadline {
                self.preview_open_deadline = None;
                if self.fan_stack.is_none()
                    && !self.physics.is_menu_open()
                    && self.drag_state.is_none()
                    && self.divider_resize.is_none()
                {
                    if let Some(idx) = self.preview_hover_idx {
                        if self.open_window_preview_for(idx) {
                            self.request_redraw();
                        }
                    }
                }
            }
        }

        if let Some(deadline) = self.preview_close_deadline {
            if now >= deadline {
                self.preview_close_deadline = None;
                self.set_window_peek(None);
                if self.window_preview.take().is_some() {
                    if self.config.hiding_enabled()
                        && !self.physics.is_cursor_inside()
                        && self.should_hide_now()
                    {
                        self.hide_deadline = Some(
                            now + Duration::from_millis(self.config.auto_hide_delay_ms),
                        );
                    }
                    self.request_redraw();
                }
            }
        }

        if let Some(deadline) = self.hide_deadline {
            if now >= deadline {
                self.hide_deadline = None;
                if self.config.hiding_enabled()
                    && !self.physics.is_cursor_inside()
                    && !self.physics.has_menu()
                    && self.window_preview.is_none()
                    && self.should_hide_now()
                    && self.physics.set_hidden(true)
                {
                    self.request_redraw();
                }
            }
        }
    }

    pub(super) fn draw(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;

        let polarity_anim = self.theme.step(dt);
        let tint_anim = self.tint_transition.step(dt);
        let theme_anim = polarity_anim || tint_anim;
        let mut fan_anim = false;
        let mut fan_close_done = false;
        if let Some(ref mut fs) = self.fan_stack {
            let speed = 5.5;
            if fs.closing {
                fs.progress = (fs.progress - dt * speed).max(0.0);
                fs.dirty = true;
                if fs.progress <= 0.001 {
                    fan_close_done = true;
                } else {
                    fan_anim = true;
                }
            } else if fs.progress < 1.0 {
                fs.progress = (fs.progress + dt * speed).min(1.0);
                fs.dirty = true;
                if fs.progress < 1.0 {
                    fan_anim = true;
                }
            }
        }
        if fan_close_done {
            self.fan_stack = None;
            stack_thumbs::cancel_pending();
                    self.layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
                    self.layer_surface.commit();
            self.sync_canvas_size();
        }
        let phys_anim = self.physics.step(dt, &self.config) || fan_anim;

        if self.sync_canvas_size() {
            return;
        }
        if self.logical_width != self.requested_width
            || self.logical_height != self.requested_height
        {
            return;
        }

        let mut layout = self.physics.compute_frame(&self.config);

        if self.drag_state.as_ref().is_some_and(|d| d.active) || self.window_preview.is_some() {
            layout.tooltip = None;
        }

        if layout.hide_progress < 0.05 && !layout.icons.is_empty() {
            let icon_rects: Vec<(u32, u32, u32, u32)> = layout
                .icons
                .iter()
                .map(|slot| {
                    let w = slot.width.round().max(1.0) as u32;
                    let h = slot.height.round().max(1.0) as u32;
                    let x = (slot.x - slot.width * 0.5).round().max(0.0) as u32;
                    let y = (slot.y - slot.height * 0.5).round().max(0.0) as u32;
                    (x, y, w, h)
                })
                .collect();
            self.window_tracker.sync_minimized_geometries(
                self.layer_surface.wl_surface(),
                &self.entries,
                &icon_rects,
            );
        }

        let effective_dark = match self.config.glass_theme {
            dock_core::GlassTheme::Auto
            | dock_core::GlassTheme::Wallpaper
            | dock_core::GlassTheme::Custom => self.theme.current,
            dock_core::GlassTheme::Dark => 1.0,
            dock_core::GlassTheme::Light => 0.0,
        };
        let target_dark = match self.config.glass_theme {
            dock_core::GlassTheme::Auto
            | dock_core::GlassTheme::Wallpaper
            | dock_core::GlassTheme::Custom => self.theme.target,
            dock_core::GlassTheme::Dark => 1.0,
            dock_core::GlassTheme::Light => 0.0,
        };
        let popover_glass_style = dock_render::GlassStyle {
            is_dark: target_dark,
            opacity: self.config.glass_opacity,
            border_strength: self.config.border_intensity,
            custom_tint: self.tint_transition.target,
        };
        let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let popover_tint_key = [
            to_u8(popover_glass_style.custom_tint[0]),
            to_u8(popover_glass_style.custom_tint[1]),
            to_u8(popover_glass_style.custom_tint[2]),
            to_u8(popover_glass_style.custom_tint[3]),
        ];
        let preview_style_key = (target_dark >= 0.5, popover_tint_key);
        let preview_style_changed = self.last_preview_style_key != Some(preview_style_key);
        if preview_style_changed {
            self.last_preview_style_key = Some(preview_style_key);
        }

        // Actualizar layout de vista previa antes de calcular regiones de blur y de entrada
        if let Some(ref mut wp) = self.window_preview {
            if !self.config.show_window_previews
                || self.physics.is_menu_open()
                || self.fan_stack.is_some()
            {
                self.window_preview = None;
            } else if let Some(slot) = layout.icons.get(wp.entry_idx) {
                let anchor_axis = if self.config.position.is_vertical() {
                    slot.y + slot.height * 0.5
                } else {
                    slot.x + slot.width * 0.5
                };
                let pill_rect = [
                    layout.pill.x,
                    layout.pill.y,
                    layout.pill.width,
                    layout.pill.height,
                ];
                let computed = dock_core::preview::PreviewLayout::compute(
                    wp.app_name.clone(),
                    &wp.windows,
                    anchor_axis,
                    pill_rect,
                    (layout.canvas_width, layout.canvas_height),
                    self.config.position,
                    self.config.window_preview_scale,
                );
                if let Some(pl) = computed {
                    let prev_rect = wp.layout.as_ref().map(|prev| prev.box_rect);
                    if prev_rect != Some(pl.box_rect) || preview_style_changed {
                        wp.dirty = true;
                    }
                    wp.layout = Some(pl);
                } else {
                    self.window_preview = None;
                }
            } else {
                self.window_preview = None;
            }
        }

        let stack_blur_rect = self.fan_stack.as_ref().and_then(|fs| {
            if fs.progress <= 0.35 {
                return None;
            }
            match &fs.layout {
                StackLayout::Grid(gl) => Some((gl.box_rect[0], gl.box_rect[1], gl.box_rect[2], gl.box_rect[3], 14.0)),
                StackLayout::List(ll) => Some((ll.box_rect[0], ll.box_rect[1], ll.box_rect[2], ll.box_rect[3], 12.0)),
                StackLayout::Fan(_) => None,
            }
        });
        let preview_blur_rect = self
            .window_preview
            .as_ref()
            .and_then(|wp| wp.layout.as_ref())
            .map(|pl| {
                let [bx, by, bw, bh] = pl.box_rect;
                (bx, by, bw, bh, 14.0)
            });
        self.blur.update_regions(
            &self.compositor_state,
            &layout.pill,
            self.config.corner_radius,
            layout.menu.as_ref(),
            stack_blur_rect,
            preview_blur_rect,
            layout.canvas_height,
        );
        self.update_input_region(&layout);

        self.animating = theme_anim || phys_anim;
        if self.renderer.is_some() && !self.frame_pending {
            let surf = self.layer_surface.wl_surface();
            surf.frame(&self.qh, surf.clone());
            self.frame_pending = true;
        }

        if let Some(renderer) = &mut self.renderer {
            let glass_style = dock_render::GlassStyle {
                is_dark: effective_dark,
                opacity: self.config.glass_opacity,
                border_strength: self.config.border_intensity,
                custom_tint: self.tint_transition.current,
            };
            let stack_tint_rgb = if popover_glass_style.custom_tint[3] > 0.05 {
                Some([
                    popover_tint_key[0],
                    popover_tint_key[1],
                    popover_tint_key[2],
                ])
            } else {
                None
            };
            if self.last_stack_tint_key != stack_tint_rgb || preview_style_changed {
                self.last_stack_tint_key = stack_tint_rgb;
                if let Some(ref mut fs) = self.fan_stack {
                    fs.dirty = true;
                }
            }
            if let Some(ref mut fs) = self.fan_stack {
                let req_w = self.requested_width.max(1);
                let req_h = self.requested_height.max(1);
                let cw = req_w as f32;
                let ch = req_h as f32;
                let (ax, ay) = match fs.anchor {
                    Some((ax, ay, aw, ah)) if aw == req_w && ah == req_h => (ax, ay),
                    _ => {
                        let computed = if let Some(slot) = layout.icons.get(fs.entry_idx) {
                            match self.config.position {
                                dock_core::DockPosition::Bottom => (slot.x, layout.pill.y - 10.0),
                                dock_core::DockPosition::Top => (slot.x, layout.pill.y + layout.pill.height + 10.0),
                                dock_core::DockPosition::Left => (layout.pill.x + layout.pill.width + 10.0, slot.y),
                                dock_core::DockPosition::Right => (layout.pill.x - 10.0, slot.y),
                            }
                        } else {
                            (cw * 0.5, (layout.pill.y - 10.0).max(120.0))
                        };
                        fs.anchor = Some((computed.0, computed.1, req_w, req_h));
                        fs.dirty = true;
                        computed
                    }
                };

                match fs.view_mode {
                    dock_core::FolderViewMode::List => {
                        let list_layout = dock_core::stack::compute_list_layout(
                            &fs.data,
                            ax,
                            ay,
                            cw,
                            ch,
                            self.config.icon_size,
                            self.config.position,
                            fs.progress,
                            self.config.language.resolve(),
                            fs.can_go_back(),
                        );
                        if fs.dirty {
                            renderer.set_list_stack(
                                &fs.data,
                                &list_layout,
                                fs.hovered_slot,
                                fs.hover_more,
                                fs.hover_back,
                                target_dark >= 0.5,
                                stack_tint_rgb,
                                self.config.glass_opacity,
                                fs.progress.clamp(0.0, 1.0),
                            );
                            fs.dirty = false;
                        }
                        fs.layout = StackLayout::List(list_layout);
                    }
                    dock_core::FolderViewMode::Grid => {
                        let grid_layout = dock_core::stack::compute_grid_layout(
                            &fs.data,
                            ax,
                            ay,
                            cw,
                            ch,
                            self.config.icon_size,
                            self.config.position,
                            fs.progress,
                            self.config.language.resolve(),
                            fs.can_go_back(),
                        );
                        if fs.dirty {
                            renderer.set_grid_stack(
                                &fs.data,
                                &grid_layout,
                                fs.hovered_slot,
                                fs.hover_more,
                                fs.hover_back,
                                target_dark >= 0.5,
                                stack_tint_rgb,
                                self.config.glass_opacity,
                                fs.progress.clamp(0.0, 1.0),
                            );
                            fs.dirty = false;
                        }
                        fs.layout = StackLayout::Grid(grid_layout);
                    }
                    _ => {
                        let fan_layout = dock_core::stack::compute_fan_layout(
                            &fs.data,
                            ax,
                            ay,
                            cw,
                            ch,
                            self.config.icon_size,
                            self.config.position,
                            fs.progress,
                            self.config.language.resolve(),
                        );
                        if fs.dirty {
                            renderer.set_fan_stack(
                                &fs.data,
                                &fan_layout,
                                fs.hovered_slot,
                                fs.hover_more,
                                target_dark >= 0.5,
                                stack_tint_rgb,
                                fs.progress.clamp(0.0, 1.0),
                            );
                            fs.dirty = false;
                        }
                        fs.layout = StackLayout::Fan(fan_layout);
                    }
                }
                if !fs.pending_thumbs.is_empty() {
                    for (slot_idx, decoded) in fs.pending_thumbs.drain(..) {
                        renderer.update_stack_slot_icon(slot_idx, &decoded);
                    }
                }
            } else {
                renderer.clear_fan_stack();
            }

            if let Some(ref mut wp) = self.window_preview {
                if let Some(ref pl) = wp.layout {
                    if wp.dirty {
                        renderer.set_window_preview(
                            pl,
                            &wp.thumbnails,
                            wp.hovered_card,
                            wp.hovered_close,
                            popover_glass_style,
                        );
                        wp.dirty = false;
                    }
                } else {
                    renderer.clear_window_preview();
                }
            } else {
                renderer.clear_window_preview();
            }

            renderer.render(
                &layout,
                self.config.corner_radius,
                glass_style,
                popover_glass_style,
                self.blur.is_glass_active(),
            );
        }
    }

    pub(super) fn request_redraw(&mut self) {
        if self.renderer.is_some() {
            if self.frame_pending {
                self.dirty = true;
            } else {
                self.dirty = false;
                self.last_tick = Instant::now();
                self.draw();
            }
        }
    }
}
