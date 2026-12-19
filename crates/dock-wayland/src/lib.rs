use smithay_client_toolkit::data_device_manager::{
    data_device::DataDevice,
    DataDeviceManagerState,
};
mod stack_thumbs;
mod blur;
mod dnd;
mod keyboard;
mod menu_actions;
mod pointer;
mod drag_ghost;

use smithay_client_toolkit::{delegate_shm, shm::{slot::{Buffer, SlotPool}, Shm, ShmHandler}};
mod screenshot;
mod windows;

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::{Duration, Instant};

use blur::BlurController;
use calloop::channel::{Channel, Event as ChannelEvent};
use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use dock_core::desktop::{
    normalize_id, AppCatalog, DesktopApp, DockEntry, DockEntryKind,
    DockSection,
};
use dock_core::physics::{DockPhysics, FrameLayout};
use dock_core::{DockConfig, HideMode, ThemeTransition};
use dock_render::DockRenderer;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry,
    delegate_seat,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::Modifiers,
        pointer::{CursorIcon, ThemeSpec, ThemedPointer},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport,
    wp_viewporter::WpViewporter,
};
use wayland_client::{
    delegate_noop,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_seat, wl_shm, wl_surface},
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};
use wayland_protocols_plasma::blur::client::{
    org_kde_kwin_blur::OrgKdeKwinBlur,
    org_kde_kwin_blur_manager::OrgKdeKwinBlurManager,
};
use wayland_protocols_plasma::plasma_virtual_desktop::client::{
    org_kde_plasma_virtual_desktop::{self, OrgKdePlasmaVirtualDesktop},
    org_kde_plasma_virtual_desktop_management::{self, OrgKdePlasmaVirtualDesktopManagement},
};
use wayland_protocols_plasma::plasma_window_management::client::{
    org_kde_plasma_window::{self, OrgKdePlasmaWindow},
    org_kde_plasma_window_management::{self, OrgKdePlasmaWindowManagement},
};
use windows::WindowTracker;

const MENU_LEAVE_GRACE_MS: u64 = 90;
const DODGE_HIDE_DELAY_MS: u64 = 140;
const SCROLL_CYCLE_COOLDOWN_MS: u64 = 180;

#[derive(Debug, Clone)]
pub enum SystemEvent {
    SetDark(bool),
    TrashChanged(bool),
    MountedDrivesChanged(Vec<dock_core::MountedDrive>),
    PinFolders(Vec<String>),
    BadgeUpdate { app_id: String, count: u64 },
    ConfigReloaded(DockConfig),
    PinDesktopFiles(Vec<String>),
    SystemFontChanged,
    WindowThumbnailReady {
        window_id: u64,
        thumbnail: dock_core::preview::PreviewThumbnail,
    },
    StackThumbnailReady {
        generation: u64,
        slot_idx: usize,
        decoded: dock_render::icons::DecodedIcon,
    },
}

enum DragTarget {
    PinnedApp(usize),
    PinnedFolder(String),
}

struct DragState {
    target: DragTarget,
    entry_key: String,
    icon_path: Option<std::path::PathBuf>,
    start_pos: (f32, f32),
    active: bool,
    outside: bool,
    reordered: bool,
}

enum StackLayout {
    Fan(dock_core::stack::FanLayout),
    Grid(dock_core::stack::GridLayout),
    List(dock_core::stack::ListLayout),
}

struct FanStackState {
    entry_idx: usize,
    view_mode: dock_core::FolderViewMode,
    sort_order: dock_core::FolderSortOrder,
    nav_stack: Vec<String>,
    data: dock_core::stack::FanStackData,
    layout: StackLayout,
    hovered_slot: Option<usize>,
    hover_more: bool,
    hover_back: bool,
    progress: f32,
    closing: bool,
    dirty: bool,
    anchor: Option<(f32, f32, u32, u32)>,
    generation: u64,
    pending_thumbs: Vec<(usize, dock_render::icons::DecodedIcon)>,
}

impl FanStackState {
    fn can_go_back(&self) -> bool {
        self.nav_stack.len() > 1
    }

    fn hit_test(&self, x: f32, y: f32) -> (Option<usize>, bool, bool) {
        match &self.layout {
            StackLayout::Fan(layout) => {
                for (i, slot) in layout.slots.iter().enumerate() {
                    let in_icon = x >= slot.icon_x
                        && x <= slot.icon_x + slot.icon_size
                        && y >= slot.icon_y
                        && y <= slot.icon_y + slot.icon_size;
                    let in_label = x >= slot.label_x
                        && x <= slot.label_x + slot.label_w
                        && y >= slot.label_y
                        && y <= slot.label_y + slot.label_h;
                    if in_icon || in_label {
                        return (Some(i), false, false);
                    }
                }
                if let Some([cx, cy]) = layout.more_button_center {
                    let r = layout.more_button_radius + 4.0;
                    if (x - cx).hypot(y - cy) <= r {
                        return (None, true, false);
                    }
                }
                if let Some([lx, ly, lw, lh]) = layout.more_label_rect {
                    if x >= lx && x <= lx + lw && y >= ly && y <= ly + lh {
                        return (None, true, false);
                    }
                }
                (None, false, false)
            }
            StackLayout::Grid(layout) => {
                if let Some([bx, by, bw, bh]) = layout.back_button_rect {
                    if x >= bx && x <= bx + bw && y >= by && y <= by + bh {
                        return (None, false, true);
                    }
                }
                for (i, slot) in layout.slots.iter().enumerate() {
                    let [cx, cy, cw, ch] = slot.cell_rect;
                    if x >= cx && x <= cx + cw && y >= cy && y <= cy + ch {
                        return (Some(i), false, false);
                    }
                }
                let [cx, cy, cw, ch] = layout.open_button_slot.cell_rect;
                if x >= cx && x <= cx + cw && y >= cy && y <= cy + ch {
                    return (None, true, false);
                }
                (None, false, false)
            }
            StackLayout::List(layout) => {
                if let Some([bx, by, bw, bh]) = layout.back_row_rect {
                    if x >= bx && x <= bx + bw && y >= by && y <= by + bh {
                        return (None, false, true);
                    }
                }
                for (i, slot) in layout.slots.iter().enumerate() {
                    let [rx, ry, rw, rh] = slot.row_rect;
                    if x >= rx && x <= rx + rw && y >= ry && y <= ry + rh {
                        return (Some(i), false, false);
                    }
                }
                let [rx, ry, rw, rh] = layout.open_row_rect;
                if x >= rx && x <= rx + rw && y >= ry && y <= ry + rh {
                    return (None, true, false);
                }
                (None, false, false)
            }
        }
    }
}

struct EdgeTrigger {
    output: wl_output::WlOutput,
    layer_surface: LayerSurface,
    _pool: Option<SlotPool>,
    _buffer: Option<Buffer>,
}

const PREVIEW_OPEN_DELAY_MS: u64 = 350;
const PREVIEW_CLOSE_GRACE_MS: u64 = 220;

struct WindowPreviewState {
    entry_idx: usize,
    entry_key: String,
    app_name: String,
    windows: Vec<dock_core::preview::PreviewWindowItem>,
    thumbnails: std::collections::HashMap<u64, dock_core::preview::PreviewThumbnail>,
    layout: Option<dock_core::preview::PreviewLayout>,
    hovered_card: Option<usize>,
    hovered_close: Option<usize>,
    dirty: bool,
}

struct DividerResizeState {
    start_edge_dist: f32,
    start_icon_size: f32,
    start_max_icon_size: f32,
}

struct DockApp {
    // `renderer` debe declararse primero para liberarse antes que los recursos de Wayland.
    renderer: Option<DockRenderer>,
    blur: BlurController,
    window_tracker: WindowTracker,
    pointer: Option<ThemedPointer>,
    current_cursor: Option<CursorIcon>,
    divider_resize: Option<DividerResizeState>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    modifiers: Modifiers,
    drag_state: Option<DragState>,
    drag_ghost: Option<drag_ghost::DragGhost>,
    layer_shell: LayerShell,
    shm: Shm,
    fan_stack: Option<FanStackState>,
    window_preview: Option<WindowPreviewState>,
    preview_hover_idx: Option<usize>,
    preview_open_deadline: Option<Instant>,
    preview_close_deadline: Option<Instant>,
    peeked_uuid: Option<String>,
    data_device_manager: Option<DataDeviceManagerState>,
    data_device: Option<DataDevice>,
    event_tx: calloop::channel::Sender<SystemEvent>,
    active_output: Option<wl_output::WlOutput>,
    bound_monitor: Option<String>,
    edge_triggers: Vec<EdgeTrigger>,
    edge_triggers_position: dock_core::DockPosition,
    globals: wayland_client::globals::GlobalList,
    layer_surface: LayerSurface,
    conn: Connection,
    qh: QueueHandle<Self>,

    registry_state: RegistryState,
    output_state: OutputState,
    compositor_state: CompositorState,
    seat_state: SeatState,

    config: DockConfig,
    catalog: AppCatalog,
    pinned_apps: Vec<DesktopApp>,
    recent_apps: Vec<DesktopApp>,
    entries: Vec<DockEntry>,
    trash_full: bool,
    mounted_drives: Vec<dock_core::MountedDrive>,
    badges: HashMap<String, u64>,

    physics: DockPhysics,
    logical_width: u32,
    logical_height: u32,
    requested_width: u32,
    requested_height: u32,
    scale_factor: f32,
    surface_needs_recreate: bool,
    fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
    viewporter: Option<WpViewporter>,
    fractional_scale: Option<WpFractionalScaleV1>,
    viewport: Option<WpViewport>,
    theme: ThemeTransition,
    hide_deadline: Option<Instant>,
    menu_leave_deadline: Option<Instant>,
    menu_pressed_item: Option<usize>,
    last_scroll: Option<Instant>,
    last_input_rects: Vec<(i32, i32, i32, i32)>,
    last_tick: Instant,
    frame_pending: bool,
    dirty: bool,
    animating: bool,
    exit: bool,
}

impl DockApp {
    fn dispatch_stack_thumbnails(
        &self,
        data: &dock_core::stack::FanStackData,
        view_mode: dock_core::FolderViewMode,
    ) -> u64 {
        let items: Vec<(usize, String)> = data
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.needs_async_thumb)
            .map(|(i, item)| (i, item.path.clone()))
            .collect();
        let base_px = match view_mode {
            dock_core::FolderViewMode::List => 28.0_f32,
            _ => self.config.icon_size,
        };
        let scale = self.renderer.as_ref().map_or(1.0, dock_render::DockRenderer::scale_factor);
        let target_px = (base_px * scale).round().max(32.0) as u32;
        stack_thumbs::request_stack_thumbnails(items, target_px, self.event_tx.clone())
    }

    /// Construye la lista ordenada de las 3 zonas: Fijadas | Abiertas/Recientes | Papelera.
    fn build_entries(&mut self) -> Vec<DockEntry> {
        let mut out = Vec::new();
        let own_namespace = normalize_id(&self.config.namespace);

        // Botón opcional tipo Launchpad al inicio del dock
        if self.config.show_launchpad {
            out.push(self.catalog.launchpad_entry());
        }

        // Zona 1: Aplicaciones fijadas (y espaciadores)
        if !self.config.active_apps_only {
            for app in &self.pinned_apps {
                if dock_core::desktop::is_spacer_id(&app.id) {
                    out.push(DockEntry::spacer(app.id.clone()));
                } else {
                    out.push(DockEntry::from_app(app.clone(), DockSection::Pinned));
                }
            }
        }

        // Zona 2: Aplicaciones abiertas no fijadas (en orden de apertura)
        let mut open_dynamic: Vec<DesktopApp> = Vec::new();
        let mut seen_dynamic: HashSet<String> = HashSet::new();

        for (app_id, title) in self.window_tracker.open_window_descriptors() {
            let norm_win = normalize_id(&app_id);
            if norm_win.is_empty() || norm_win == own_namespace {
                continue;
            }
            if !self.config.active_apps_only && self.pinned_apps.iter().any(|p| p.matches_app_id(&app_id)) {
                continue;
            }

            let resolved = self.catalog.resolve_window_app(&app_id, &title);
            let resolved_key = normalize_id(&resolved.id);
            if seen_dynamic.insert(resolved_key) {
                open_dynamic.push(resolved);
            }
        }

        // Actualiza el historial de recientes con las apps dinámicas que tienen comando Exec
        if self.config.show_recent_apps && !self.config.active_apps_only && self.config.max_recent_apps > 0 {
            for app in open_dynamic.iter().rev() {
                if app.exec.is_empty() {
                    continue;
                }
                let k = normalize_id(&app.id);
                self.recent_apps.retain(|r| normalize_id(&r.id) != k);
                self.recent_apps.insert(0, app.clone());
            }
            self.recent_apps.truncate(self.config.max_recent_apps + 8);
        }

        for app in &open_dynamic {
            out.push(DockEntry::from_app(app.clone(), DockSection::Dynamic));
        }

        // Completa los espacios recientes con apps cerradas recientemente
        if self.config.show_recent_apps && self.config.max_recent_apps > 0 {
            let mut shown_dynamic = open_dynamic.len();
            for recent in &self.recent_apps {
                if shown_dynamic >= self.config.max_recent_apps {
                    break;
                }
                let rk = normalize_id(&recent.id);
                if seen_dynamic.contains(&rk) {
                    continue;
                }
                if self.pinned_apps.iter().any(|p| normalize_id(&p.id) == rk) {
                    continue;
                }
                seen_dynamic.insert(rk);
                out.push(DockEntry::from_app(recent.clone(), DockSection::Dynamic));
                shown_dynamic += 1;
            }
        }

        // Zona 3: Utilidades (Unidades montadas y Papelera)
        if self.config.show_mounted_drives {
            for drive in &self.mounted_drives {
                out.push(self.catalog.mounted_drive_entry(drive));
            }
        }
        for folder in &self.config.pinned_folders {
            if std::path::Path::new(folder).exists() {
                out.push(self.catalog.folder_entry(folder));
            }
        }
        if self.config.show_trash {
            out.push(self.catalog.trash_entry(self.trash_full));
        }

        out
    }

    fn connected_monitor_names(&self) -> Vec<String> {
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

    fn recreate_layer_surface(&mut self, target_output: Option<&wl_output::WlOutput>, bound_name: Option<String>) {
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

    fn is_follow_cursor_mode(&self) -> bool {
        self.config
            .monitor
            .as_deref()
            .map_or("", str::trim)
            .is_empty()
    }

    fn sync_edge_triggers(&mut self) {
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

    fn apply_monitor_config(&mut self) {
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
    fn dock_to_output_pos(&self, local_x: f32, local_y: f32) -> (f32, f32) {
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
    fn dock_global_rect(&self) -> Option<(i32, i32, i32, i32)> {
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

    fn should_hide_now(&self) -> bool {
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
    fn evaluate_hide_state(&mut self, delay_ms: u64) -> bool {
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

    fn sync_canvas_size(&mut self) -> bool {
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

    fn sync_dock_state(&mut self) {
        let new_entries = self.build_entries();
        let entries_changed = self.entries.len() != new_entries.len()
            || self
                .entries
                .iter()
                .zip(new_entries.iter())
                .any(|(a, b)| a.key != b.key || a.section != b.section || a.icon_path != b.icon_path);

        self.entries = new_entries;
        let phys_changed = self.physics.sync_entries(&self.entries, &self.config);
        let flags = self.window_tracker.running_flags_for(&self.entries);
        let running_changed = self.physics.set_running_states(&flags);
        let min_flags = self.window_tracker.minimized_flags_for(&self.entries);
        let min_changed = self.physics.set_minimized_states(&min_flags);
        let attn_flags = self.window_tracker.attention_flags_for(&self.entries);
        let attn_changed = self.physics.set_attention_states(&attn_flags, &self.config);
        let badge_counts: Vec<u64> = self
            .entries
            .iter()
            .map(|entry| match &entry.kind {
                DockEntryKind::App(app) => self
                    .badges
                    .iter()
                    .find(|(k, _)| app.matches_app_id(k))
                    .map_or(0, |(_, &c)| c),
                DockEntryKind::Trash { .. } | DockEntryKind::Spacer { .. } | DockEntryKind::Launchpad | DockEntryKind::MountedDrive(_) | DockEntryKind::Folder { .. } => 0,
            })
            .collect();
        let badges_changed = self.physics.set_badge_counts(&badge_counts);
        let hide_changed = self.evaluate_hide_state(DODGE_HIDE_DELAY_MS);

        let icon_px = self.max_icon_phys_px();
        if let Some(renderer) = &mut self.renderer {
            renderer.sync_icons(&self.entries, icon_px);
        }

        if self.sync_canvas_size() {
            return;
        }

        if entries_changed || phys_changed || running_changed || min_changed || attn_changed || badges_changed || hide_changed {
            self.request_redraw();
        }
    }

    fn set_window_peek(&mut self, uuid: Option<String>) {
        let effective = if self.config.aero_peek { uuid } else { None };
        if self.peeked_uuid != effective {
            self.peeked_uuid = effective.clone();
            screenshot::highlight_windows(effective.into_iter().collect());
        }
    }

    fn open_window_preview_for(&mut self, idx: usize) -> bool {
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
        screenshot::request_window_thumbnails(targets, 384, 240, self.event_tx.clone());
        true
    }

    fn clear_window_preview(&mut self) -> bool {
        self.preview_open_deadline = None;
        self.preview_close_deadline = None;
        self.preview_hover_idx = None;
        self.set_window_peek(None);
        self.window_preview.take().is_some()
    }

    fn next_timeout(&self) -> Option<Duration> {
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

    fn check_deadlines(&mut self) {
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

    fn update_input_region(&mut self, layout: &FrameLayout) {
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
                    max_x = max_x.max(icon.x + icon.size);
                    max_y = max_y.max(icon.y + icon.size);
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

        // Cuando hay vista previa de ventanas abierta, añadimos su caja y puente a la píldora
        if let Some(ref wp) = self.window_preview {
            if let Some(ref pl) = wp.layout {
                let [bx, by, bw, bh] = pl.box_rect;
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

    fn max_icon_phys_px(&self) -> u32 {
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

    fn draw(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;

        let theme_anim = self.theme.step(dt);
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
                    let s = slot.size.round().max(1.0) as u32;
                    let x = (slot.x - slot.size * 0.5).round().max(0.0) as u32;
                    let y = (slot.y - slot.size * 0.5).round().max(0.0) as u32;
                    (x, y, s, s)
                })
                .collect();
            self.window_tracker.sync_minimized_geometries(
                self.layer_surface.wl_surface(),
                &self.entries,
                &icon_rects,
            );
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
        self.blur.update_regions(
            &self.compositor_state,
            &layout.pill,
            self.config.corner_radius,
            layout.menu.as_ref(),
            stack_blur_rect,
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
            let effective_dark = match self.config.glass_theme {
                dock_core::GlassTheme::Auto => self.theme.current,
                dock_core::GlassTheme::Dark => 1.0,
                dock_core::GlassTheme::Light => 0.0,
                dock_core::GlassTheme::Custom => self.theme.current,
            };
            let custom_tint = match self.config.glass_theme {
                dock_core::GlassTheme::Custom => [
                    self.config.custom_tint[0] as f32 / 255.0,
                    self.config.custom_tint[1] as f32 / 255.0,
                    self.config.custom_tint[2] as f32 / 255.0,
                    1.0,
                ],
                _ => [0.0, 0.0, 0.0, 0.0],
            };
            let glass_style = dock_render::GlassStyle {
                is_dark: effective_dark,
                opacity: self.config.glass_opacity,
                border_strength: self.config.border_intensity,
                custom_tint,
            };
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
                            let tint_rgb = if matches!(self.config.glass_theme, dock_core::GlassTheme::Custom) {
                                Some(self.config.custom_tint)
                            } else {
                                None
                            };
                            renderer.set_list_stack(
                                &fs.data,
                                &list_layout,
                                fs.hovered_slot,
                                fs.hover_more,
                                fs.hover_back,
                                effective_dark >= 0.5,
                                tint_rgb,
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
                            let tint_rgb = if matches!(self.config.glass_theme, dock_core::GlassTheme::Custom) {
                                Some(self.config.custom_tint)
                            } else {
                                None
                            };
                            renderer.set_grid_stack(
                                &fs.data,
                                &grid_layout,
                                fs.hovered_slot,
                                fs.hover_more,
                                fs.hover_back,
                                effective_dark >= 0.5,
                                tint_rgb,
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
                            let fan_tint = if self.config.glass_theme == dock_core::GlassTheme::Custom {
                                Some(self.config.custom_tint)
                            } else {
                                None
                            };
                            renderer.set_fan_stack(
                                &fs.data,
                                &fan_layout,
                                fs.hovered_slot,
                                fs.hover_more,
                                effective_dark >= 0.5,
                                fan_tint,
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
                if !self.config.show_window_previews
                    || self.physics.is_menu_open()
                    || self.fan_stack.is_some()
                {
                    self.window_preview = None;
                    renderer.clear_window_preview();
                } else if let Some(slot) = layout.icons.get(wp.entry_idx) {
                    let anchor_axis = if self.config.position.is_vertical() {
                        slot.y + slot.size * 0.5
                    } else {
                        slot.x + slot.size * 0.5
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
                    );
                    if let Some(pl) = computed {
                        if wp.dirty || wp.layout.is_none() {
                            renderer.set_window_preview(
                                &pl,
                                &wp.thumbnails,
                                wp.hovered_card,
                                wp.hovered_close,
                                glass_style.is_dark >= 0.5,
                            );
                            wp.dirty = false;
                        }
                        wp.layout = Some(pl);
                    } else {
                        self.window_preview = None;
                        renderer.clear_window_preview();
                    }
                } else {
                    self.window_preview = None;
                    renderer.clear_window_preview();
                }
            } else {
                renderer.clear_window_preview();
            }

            renderer.render(
                &layout,
                self.config.corner_radius,
                glass_style,
                self.blur.is_glass_active(),
            );
        }
    }

    fn request_redraw(&mut self) {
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

impl SeatHandler for DockApp {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if self.data_device.is_none() {
            if let Some(ddm) = &self.data_device_manager {
                self.data_device = Some(ddm.get_data_device(qh, &seat));
            }
        }
    }

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if self.data_device.is_none() {
            if let Some(ddm) = &self.data_device_manager {
                self.data_device = Some(ddm.get_data_device(qh, &seat));
                tracing::info!("DataDevice Wayland inicializado para Drag & Drop");
            }
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor_state.create_surface(qh);
            if let Ok(pointer) = self.seat_state.get_pointer_with_theme(
                qh,
                &seat,
                self.shm.wl_shm(),
                surface,
                ThemeSpec::default(),
            ) {
                self.pointer = Some(pointer);
            }
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            if let Ok(keyboard) = self.seat_state.get_keyboard(qh, &seat, None) {
                self.keyboard = Some(keyboard);
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.pointer().release();
            }
            self.current_cursor = None;
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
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

impl Dispatch<OrgKdePlasmaVirtualDesktopManagement, ()> for DockApp {
    fn event(
        state: &mut Self,
        proxy: &OrgKdePlasmaVirtualDesktopManagement,
        event: org_kde_plasma_virtual_desktop_management::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if state.window_tracker.handle_vd_manager_event(proxy, event, qh) {
            state.sync_dock_state();
        }
    }
}

impl Dispatch<OrgKdePlasmaVirtualDesktop, ()> for DockApp {
    fn event(
        state: &mut Self,
        proxy: &OrgKdePlasmaVirtualDesktop,
        event: org_kde_plasma_virtual_desktop::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.window_tracker.handle_vd_event(proxy, event) {
            state.window_preview = None;
            state.set_window_peek(None);
            state.sync_dock_state();
        }
    }
}

impl Dispatch<OrgKdePlasmaWindowManagement, ()> for DockApp {
    fn event(
        state: &mut Self,
        proxy: &OrgKdePlasmaWindowManagement,
        event: org_kde_plasma_window_management::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        state.window_tracker.handle_manager_event(proxy, event, qh);
    }
}

impl Dispatch<OrgKdePlasmaWindow, ()> for DockApp {
    fn event(
        state: &mut Self,
        proxy: &OrgKdePlasmaWindow,
        event: org_kde_plasma_window::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.window_tracker.handle_window_event(proxy, event) {
            state.sync_dock_state();
        }
    }
}

impl ProvidesRegistryState for DockApp {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(DockApp);
delegate_output!(DockApp);
delegate_seat!(DockApp);

impl ShmHandler for DockApp {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_shm!(DockApp);
delegate_layer!(DockApp);
delegate_registry!(DockApp);
delegate_noop!(DockApp: ignore ExtBackgroundEffectManagerV1);
delegate_noop!(DockApp: ignore ExtBackgroundEffectSurfaceV1);
delegate_noop!(DockApp: ignore OrgKdeKwinBlurManager);
delegate_noop!(DockApp: ignore OrgKdeKwinBlur);
delegate_noop!(DockApp: ignore WpFractionalScaleManagerV1);
delegate_noop!(DockApp: ignore WpViewporter);
delegate_noop!(DockApp: ignore WpViewport);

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

pub fn run_wayland_loop(
    config: DockConfig,
    catalog: AppCatalog,
    pinned_apps: Vec<DesktopApp>,
    trash_full: bool,
    event_tx: calloop::channel::Sender<SystemEvent>,
    event_rx: Channel<SystemEvent>,
) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init::<DockApp>(&conn)?;
    let qh = event_queue.handle();

    let compositor_state = CompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    let seat_state = SeatState::new(&globals, &qh);
    let fractional_scale_manager = globals
        .bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ())
        .ok();
    let viewporter = globals
        .bind::<WpViewporter, _, _>(&qh, 1..=1, ())
        .ok();

    let mut initial_entries: Vec<DockEntry> = pinned_apps
        .iter()
        .cloned()
        .map(|app| DockEntry::from_app(app, DockSection::Pinned))
        .collect();
    if config.show_trash {
        initial_entries.push(catalog.trash_entry(trash_full));
    }

    let physics = DockPhysics::new(&initial_entries, &config);
    let (canvas_w, canvas_h) = physics.canvas_size(&config);
    let resting_pill_h = (config.icon_size + config.pill_padding_y * 2.0).round() as i32;

    let surface = compositor_state.create_surface(&qh);
    let layer_surface = layer_shell.create_layer_surface(
        &qh,
        surface,
        Layer::Overlay,
        Some("dock"),
        None,
    );

    let anchor = match config.position {
        dock_core::DockPosition::Bottom => Anchor::BOTTOM,
        dock_core::DockPosition::Top => Anchor::TOP,
        dock_core::DockPosition::Left => Anchor::LEFT,
        dock_core::DockPosition::Right => Anchor::RIGHT,
    };
    layer_surface.set_anchor(anchor);
    layer_surface.set_size(canvas_w, canvas_h);
    layer_surface.set_margin(0, 0, 0, 0);
    if config.hiding_enabled() {
        layer_surface.set_exclusive_zone(-1);
    } else {
        layer_surface.set_exclusive_zone(resting_pill_h + config.bottom_margin);
    }
    layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);

    let blur = BlurController::new(
        config.blur_mode,
        &config.namespace,
        &globals,
        layer_surface.wl_surface(),
        &qh,
    );
    let window_tracker = WindowTracker::bind(&globals, &qh, config.current_desktop_only);
    let (fractional_scale, viewport) = match (&fractional_scale_manager, &viewporter) {
        (Some(mgr), Some(vp_mgr)) => {
            tracing::info!("HiDPI fraccional (wp_fractional_scale_v1 + wp_viewport) activo");
            (
                Some(mgr.get_fractional_scale(layer_surface.wl_surface(), &qh, ())),
                Some(vp_mgr.get_viewport(layer_surface.wl_surface(), &qh, ())),
            )
        }
        _ => (None, None),
    };

    layer_surface.commit();

    let initial_hide_deadline = if config.effective_hide_mode() == HideMode::AutoHide {
        Some(Instant::now() + Duration::from_millis(config.auto_hide_delay_ms.max(900)))
    } else {
        None
    };

    tracing::info!(hide_mode = ?config.effective_hide_mode(), "Modo de ocultamiento activo");

    let mut app = DockApp {
        renderer: None,
        blur,
        window_tracker,
        pointer: None,
        current_cursor: None,
        divider_resize: None,
        keyboard: None,
        modifiers: Modifiers::default(),
        drag_state: None,
        drag_ghost: None,
        layer_shell,
        shm,
        fan_stack: None,
        window_preview: None,
        preview_hover_idx: None,
        preview_open_deadline: None,
        preview_close_deadline: None,
        peeked_uuid: None,
        data_device_manager: DataDeviceManagerState::bind(&globals, &qh).ok(),
        data_device: None,
        event_tx,
        active_output: None,
        bound_monitor: None,
        edge_triggers: Vec::new(),
        edge_triggers_position: config.position,
        layer_surface,
        conn: conn.clone(),
        qh: qh.clone(),
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        globals,
        compositor_state,
        seat_state,
        config,
        catalog,
        pinned_apps,
        recent_apps: Vec::new(),
        entries: initial_entries,
        trash_full,
        mounted_drives: Vec::new(),
        badges: HashMap::new(),
        physics,
        logical_width: canvas_w,
        logical_height: canvas_h,
        requested_width: canvas_w,
        requested_height: canvas_h,
        scale_factor: 1.0,
        surface_needs_recreate: false,
        fractional_scale_manager,
        viewporter,
        fractional_scale,
        viewport,
        theme: ThemeTransition::default(),
        hide_deadline: initial_hide_deadline,
        menu_leave_deadline: None,
        menu_pressed_item: None,
        last_scroll: None,
        last_input_rects: Vec::new(),
        last_tick: Instant::now(),
        frame_pending: false,
        dirty: false,
        animating: false,
        exit: false,
    };

    let mut event_loop: EventLoop<DockApp> = EventLoop::try_new()?;
    let loop_handle = event_loop.handle();

    WaylandSource::new(conn, event_queue).insert(loop_handle.clone())?;

    loop_handle
        .insert_source(event_rx, |event, _, state| {
            if let ChannelEvent::Msg(msg) = event {
                match msg {
                    SystemEvent::WindowThumbnailReady {
                        window_id,
                        thumbnail,
                    } => {
                        if let Some(ref mut wp) = state.window_preview {
                            if wp.windows.iter().any(|w| w.id == window_id) {
                                wp.thumbnails.insert(window_id, thumbnail);
                                wp.dirty = true;
                                state.request_redraw();
                            }
                        }
                    }
                    SystemEvent::StackThumbnailReady {
                        generation,
                        slot_idx,
                        decoded,
                    } => {
                        if let Some(ref mut fs) = state.fan_stack {
                            if fs.generation == generation {
                                fs.pending_thumbs.push((slot_idx, decoded));
                                state.request_redraw();
                            }
                        }
                    }
                    SystemEvent::SetDark(is_dark) => {
                        tracing::info!(is_dark, "Cambio de esquema de color detectado");
                        state.theme.set_dark(is_dark);
                        state.request_redraw();
                    }
                    SystemEvent::TrashChanged(full) => {
                        if state.trash_full != full {
                            tracing::info!(full, "Estado de la Papelera actualizado");
                            state.trash_full = full;
                            state.sync_dock_state();
                        }
                    }
                    SystemEvent::MountedDrivesChanged(drives) => {
                        if state.mounted_drives != drives {
                            tracing::info!(count = drives.len(), "Unidades montadas actualizadas");
                            state.mounted_drives = drives;
                            state.sync_dock_state();
                        }
                    }
                    SystemEvent::PinFolders(folders) => {
                        let mut changed = false;
                        for folder in folders {
                            if !state.config.pinned_folders.contains(&folder) {
                                tracing::info!(%folder, "Fijando carpeta (Stack) en el dock");
                                state.config.pinned_folders.push(folder);
                                changed = true;
                            }
                        }
                        if changed {
                            state.config.save();
                            state.sync_dock_state();
                        }
                    }
                    SystemEvent::BadgeUpdate { app_id, count } => {
                        let key = normalize_id(&app_id);
                        let changed = if count == 0 {
                            state.badges.remove(&key).is_some()
                        } else {
                            state.badges.insert(key, count) != Some(count)
                        };
                        if changed {
                            state.sync_dock_state();
                        }
                    }
                    SystemEvent::ConfigReloaded(new_config) => {
                        tracing::info!("config.toml recargado en caliente");
                        let monitor_changed = state.config.monitor != new_config.monitor;
                        state.pinned_apps = state.catalog.resolve_pinned(&new_config.pinned_apps);
                        state
                            .window_tracker
                            .set_filter_current_desktop(new_config.current_desktop_only);
                        state.config = new_config;
                        if monitor_changed {
                            state.apply_monitor_config();
                        }
                        let anchor = match state.config.position {
                            dock_core::DockPosition::Bottom => Anchor::BOTTOM,
                            dock_core::DockPosition::Top => Anchor::TOP,
                            dock_core::DockPosition::Left => Anchor::LEFT,
                            dock_core::DockPosition::Right => Anchor::RIGHT,
                        };
                        state.layer_surface.set_anchor(anchor);
                        state.sync_dock_state();
                        state.sync_canvas_size();
                        state.layer_surface.commit();
                        state.sync_edge_triggers();
                        state.request_redraw();
                        let _ = state.conn.flush();
                    }
                    SystemEvent::SystemFontChanged => {
                        tracing::info!("Tipografía del sistema modificada en kdeglobals; recargando fuentes");
                        if let Some(renderer) = state.renderer.as_mut() {
                            renderer.reload_system_font();
                        }
                        state.sync_dock_state();
                        state.request_redraw();
                        let _ = state.conn.flush();
                    }
                    SystemEvent::PinDesktopFiles(uris) => {
                        let mut changed = false;
                        for uri in uris {
                            let cleaned = uri
                                .trim()
                                .trim_start_matches("applications://")
                                .trim_start_matches("applications:");
                            let desktop_id = std::path::Path::new(cleaned)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(cleaned)
                                .trim_end_matches(".desktop")
                                .to_string();
                            if desktop_id.is_empty() {
                                continue;
                            }
                            let resolved = state.catalog.resolve_pinned(std::slice::from_ref(&desktop_id));
                            if let Some(app) = resolved.into_iter().next() {
                                let target = normalize_id(&app.id);
                                if !state
                                    .pinned_apps
                                    .iter()
                                    .any(|p| normalize_id(&p.id) == target)
                                {
                                    tracing::info!(app = %app.name, id = %app.id, "Aplicación fijada mediante Drag & Drop");
                                    state.config.pinned_apps.push(app.id.clone());
                                    state.pinned_apps.push(app);
                                    state.recent_apps.retain(|r| normalize_id(&r.id) != target);
                                    changed = true;
                                }
                            } else {
                                tracing::warn!(uri = %uri, id = %desktop_id, "No se encontró el .desktop en AppCatalog");
                            }
                        }
                        if changed {
                            state.config.save();
                            state.sync_dock_state();
                            state.sync_canvas_size();
                            state.request_redraw();
                        }
                    }
                }
            }
        })
        .map_err(|e| format!("Error registrando canal de eventos del sistema: {e:?}"))?;

    while !app.exit {
        let timeout = app.next_timeout();
        event_loop.dispatch(timeout, &mut app)?;
        app.check_deadlines();
    }

    Ok(())
}
