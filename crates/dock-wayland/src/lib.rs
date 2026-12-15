use smithay_client_toolkit::data_device_manager::{
    data_device::{DataDevice, DataDeviceHandler},
    data_offer::{DataOfferHandler, DragOffer},
    data_source::DataSourceHandler,
    DataDeviceManagerState, WritePipe,
};
use wayland_client::protocol::{
    wl_data_device, wl_data_device_manager::DndAction, wl_data_source,
};
mod stack_thumbs;
mod blur;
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
    empty_trash, normalize_id, open_trash, AppCatalog, DesktopApp, DockEntry, DockEntryKind,
    DockSection,
};
use dock_core::menu::{build_menu_items_localized, ContextMenuAction};
use dock_core::physics::{DockPhysics, FrameLayout};
use dock_core::{DockConfig, HideMode, ThemeTransition};
use dock_render::DockRenderer;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_data_device, delegate_layer, delegate_output, delegate_keyboard, delegate_pointer, delegate_registry,
    delegate_seat,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT},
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
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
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
        let scale = self.renderer.as_ref().map(|r| r.scale_factor()).unwrap_or(1.0);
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
                .map(|n| n.eq_ignore_ascii_case(target))
                .unwrap_or(false)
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
            .map(str::trim)
            .unwrap_or("")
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

    fn resize_cursor_icon(&self) -> CursorIcon {
        if self.config.position.is_vertical() {
            CursorIcon::EwResize
        } else {
            CursorIcon::NsResize
        }
    }

    fn edge_distance(&self, pos: (f32, f32)) -> f32 {
        match self.config.position {
            dock_core::DockPosition::Bottom => self.logical_height as f32 - pos.1,
            dock_core::DockPosition::Top => pos.1,
            dock_core::DockPosition::Left => pos.0,
            dock_core::DockPosition::Right => self.logical_width as f32 - pos.0,
        }
    }

    fn set_cursor_icon(&mut self, conn: &Connection, icon: CursorIcon) {
        if self.current_cursor == Some(icon) {
            return;
        }
        if let Some(ref pointer) = self.pointer {
            if pointer.set_cursor(conn, icon).is_ok() {
                self.current_cursor = Some(icon);
            }
        }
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
                    .map(|(_, &c)| c)
                    .unwrap_or(0),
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

    fn execute_menu_action(&mut self, action: ContextMenuAction) {
        match action {
            ContextMenuAction::LaunchApp(app) => {
                if !app.exec.is_empty() {
                    let target = normalize_id(&app.id);
                    if let Some(idx) = self.entries.iter().position(|e| {
                        matches!(&e.kind, DockEntryKind::App(a) if normalize_id(&a.id) == target)
                    }) {
                        self.physics.trigger_bounce(idx, &self.config);
                    }
                    app.launch();
                }
            }
            ContextMenuAction::RunDesktopAction {
                app_id,
                label,
                exec,
            } => {
                if !exec.is_empty() {
                    let target = normalize_id(&app_id);
                    if let Some(idx) = self.entries.iter().position(|e| {
                        matches!(&e.kind, DockEntryKind::App(a) if normalize_id(&a.id) == target)
                    }) {
                        self.physics.trigger_bounce(idx, &self.config);
                    }
                    DesktopApp::launch_exec(&label, &exec);
                }
            }
            ContextMenuAction::PinApp(app) => {
                let target = normalize_id(&app.id);
                if !self.pinned_apps.iter().any(|p| normalize_id(&p.id) == target) {
                    self.pinned_apps.push(app.clone());
                }
                if !self
                    .config
                    .pinned_apps
                    .iter()
                    .any(|id| normalize_id(id) == target)
                {
                    self.config.pinned_apps.push(app.id.clone());
                    self.config.save();
                }
                self.recent_apps.retain(|r| normalize_id(&r.id) != target);
                self.sync_dock_state();
            }
            ContextMenuAction::UnpinApp(app_id) => {
                let target = normalize_id(&app_id);
                let removed_app = self
                    .pinned_apps
                    .iter()
                    .find(|p| normalize_id(&p.id) == target)
                    .cloned();
                self.pinned_apps.retain(|p| normalize_id(&p.id) != target);
                self.config.pinned_apps.retain(|cfg_id| {
                    if normalize_id(cfg_id) == target {
                        return false;
                    }
                    if let Some(app) = &removed_app {
                        if app.matches_app_id(cfg_id) {
                            return false;
                        }
                    }
                    true
                });
                self.config.save();
                self.sync_dock_state();
            }
            ContextMenuAction::RemoveRecent(app_id) => {
                let target = normalize_id(&app_id);
                self.recent_apps.retain(|r| normalize_id(&r.id) != target);
                self.sync_dock_state();
            }
            ContextMenuAction::CloseApp(app) => {
                self.window_tracker.close_app(&app);
            }
            ContextMenuAction::ForceQuitApp(app) => {
                self.window_tracker.force_quit_app(&app);
            }
            ContextMenuAction::ActivateWindow(order) => {
                self.window_tracker.activate_window_by_order(order);
            }
            ContextMenuAction::ToggleAutoHide => {
                if self.config.hide_mode == dock_core::HideMode::None {
                    self.config.hide_mode = dock_core::HideMode::AutoHide;
                } else {
                    self.config.hide_mode = dock_core::HideMode::None;
                }
                self.config.save();
                self.sync_dock_state();
                self.sync_canvas_size();
                self.request_redraw();
            }
            ContextMenuAction::ToggleMagnification => {
                self.config.magnification_enabled = !self.config.magnification_enabled;
                self.config.save();
                self.sync_canvas_size();
                self.request_redraw();
            }
            ContextMenuAction::OpenLaunchpad => {
                dock_core::desktop::open_launchpad();
            }
            ContextMenuAction::ToggleLaunchpad => {
                self.config.show_launchpad = !self.config.show_launchpad;
                self.config.save();
                self.sync_dock_state();
                self.sync_canvas_size();
                self.request_redraw();
            }
            ContextMenuAction::ToggleActiveAppsOnly => {
                self.config.active_apps_only = !self.config.active_apps_only;
                self.config.save();
                self.sync_dock_state();
                self.sync_canvas_size();
                self.request_redraw();
            }
            ContextMenuAction::ToggleRecentApps => {
                self.config.show_recent_apps = !self.config.show_recent_apps;
                self.config.save();
                self.sync_dock_state();
                self.sync_canvas_size();
                self.request_redraw();
            }
            ContextMenuAction::AddSpacer => {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                let id = format!("{}{}", dock_core::desktop::SPACER_PREFIX, ts);
                self.pinned_apps.push(dock_core::desktop::make_spacer_app(id.clone()));
                self.config.pinned_apps.push(id);
                self.config.save();
                self.sync_dock_state();
                self.sync_canvas_size();
                self.request_redraw();
            }
            ContextMenuAction::RemoveSpacer(id) => {
                self.pinned_apps.retain(|a| a.id != id);
                self.config.pinned_apps.retain(|p| p != &id);
                self.config.save();
                self.sync_dock_state();
                self.sync_canvas_size();
                self.request_redraw();
            }
            ContextMenuAction::QuitDock => {
                tracing::info!("Cerrando NeonPear Dock por solicitud del usuario");
                std::process::exit(0);
            }
            ContextMenuAction::OpenSettings => {
                self.physics.close_menu();
                self.physics.set_cursor(None);
                self.sync_canvas_size();
                self.request_redraw();
                let _ = self.conn.flush();

                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(60));
                    let sibling = std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(|d| d.join("neonpear-dock-settings")))
                        .filter(|p| p.exists());
                    let cmd = sibling
                        .as_deref()
                        .map(|p| p.as_os_str())
                        .unwrap_or_else(|| std::ffi::OsStr::new("neonpear-dock-settings"));
                    if let Err(err) = std::process::Command::new(cmd)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                    {
                        tracing::error!(?cmd, "No se pudo lanzar neonpear-dock-settings: {err}");
                    }
                });
            }
            ContextMenuAction::OpenTrash => {
                open_trash();
            }
            ContextMenuAction::EmptyTrash => {
                empty_trash();
            }
            ContextMenuAction::OpenDrive(mount_point) => {
                let _ = std::process::Command::new("xdg-open")
                    .arg(&mount_point)
                    .spawn();
            }
            ContextMenuAction::OpenPath(target_path) => {
                let _ = std::process::Command::new("xdg-open")
                    .arg(&target_path)
                    .spawn();
            }
            ContextMenuAction::UnpinFolder(folder_path) => {
                let before = self.config.pinned_folders.len();
                self.config.pinned_folders.retain(|p| p != &folder_path);
                self.config.folder_view_modes.remove(&folder_path);
                self.config.folder_sort_orders.remove(&folder_path);
                if self.config.pinned_folders.len() != before {
                    self.config.save();
                    self.sync_dock_state();
                }
            }
            ContextMenuAction::SetFolderViewMode { path, mode } => {
                if mode == dock_core::FolderViewMode::Auto {
                    self.config.folder_view_modes.remove(&path);
                } else {
                    self.config.folder_view_modes.insert(path, mode);
                }
                self.config.save();
            }
            ContextMenuAction::SetFolderSortOrder { path, sort } => {
                if sort == dock_core::FolderSortOrder::DateModified {
                    self.config.folder_sort_orders.remove(&path);
                } else {
                    self.config.folder_sort_orders.insert(path, sort);
                }
                self.config.save();
            }
            ContextMenuAction::SetMonitor(monitor) => {
                self.config.monitor = monitor;
                self.config.save();
                self.apply_monitor_config();
            }
            ContextMenuAction::EjectDrive {
                block_path,
                drive_path,
            } => {
                std::thread::spawn(move || {
                    let rel_block = block_path
                        .strip_prefix("/org/freedesktop/UDisks2/")
                        .unwrap_or(&block_path);
                    let status = std::process::Command::new("udisksctl")
                        .args(["unmount", "-p", rel_block])
                        .status();
                    if status.map(|s| s.success()).unwrap_or(false) && drive_path != "/" {
                        let rel_drive = drive_path
                            .strip_prefix("/org/freedesktop/UDisks2/")
                            .unwrap_or(&drive_path);
                        let _ = std::process::Command::new("udisksctl")
                            .args(["power-off", "-p", rel_drive])
                            .status();
                    }
                });
            }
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
                .map(|g| g.tick_fade(qh))
                .unwrap_or(false);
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

impl PointerHandler for DockApp {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        let mut needs_redraw = false;

        for event in events {
            if let Some(target_output) = self
                .edge_triggers
                .iter()
                .find(|t| t.layer_surface.wl_surface() == &event.surface)
                .map(|t| t.output.clone())
            {
                if matches!(event.kind, PointerEventKind::Enter { .. })
                    && self.is_follow_cursor_mode()
                    && self.active_output.as_ref() != Some(&target_output)
                {
                    tracing::info!("Cursor detectado en otro monitor; moviendo dock");
                    self.hide_deadline = None;
                    if self.config.hiding_enabled() {
                        self.physics.set_hidden(false);
                    }
                    self.recreate_layer_surface(Some(&target_output), None);
                    self.sync_edge_triggers();
                    needs_redraw = true;
                }
                continue;
            }
            if &event.surface != self.layer_surface.wl_surface() {
                continue;
            }
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.hide_deadline = None;
                    self.menu_leave_deadline = None;
                    if self.config.hiding_enabled() {
                        self.physics.set_hidden(false);
                    }
                    let pos = (event.position.0 as f32, event.position.1 as f32);
                    if matches!(event.kind, PointerEventKind::Enter { .. }) {
                        self.current_cursor = None;
                    }
                    if let Some(ref rs) = self.divider_resize {
                        let cur_dist = self.edge_distance(pos);
                        let delta = cur_dist - rs.start_edge_dist;
                        let new_size = (rs.start_icon_size + delta).clamp(32.0, 96.0);
                        let ratio = if rs.start_icon_size > 0.0 {
                            (rs.start_max_icon_size / rs.start_icon_size).max(1.0)
                        } else {
                            1.0
                        };
                        if (new_size - self.config.icon_size).abs() >= 0.25 {
                            self.config.icon_size = new_size;
                            self.config.max_icon_size = (new_size * ratio).clamp(new_size, 128.0);
                            needs_redraw = true;
                        }
                        self.set_cursor_icon(conn, self.resize_cursor_icon());
                        continue;
                    }
                    self.physics.set_cursor(Some(pos));
                    let over_divider = self.fan_stack.is_none()
                        && !self.physics.is_menu_open()
                        && self.drag_state.is_none()
                        && self.physics.divider_at_cursor(&self.config);
                    let mut over_preview = false;
                    let mut over_preview_interactive = false;
                    let mut target_peek: Option<String> = None;
                    if let Some(ref mut wp) = self.window_preview {
                        if let Some(ref pl) = wp.layout {
                            if pl.contains(pos.0, pos.1) {
                                over_preview = true;
                                self.preview_close_deadline = None;
                                self.preview_open_deadline = None;
                                let (new_card, new_close) = match pl.hit_test(pos.0, pos.1) {
                                    Some(dock_core::preview::PreviewHit::Close(i)) => {
                                        over_preview_interactive = true;
                                        (Some(i), Some(i))
                                    }
                                    Some(dock_core::preview::PreviewHit::Card(i)) => {
                                        over_preview_interactive = true;
                                        (Some(i), None)
                                    }
                                    None => (None, None),
                                };
                                target_peek = new_card
                                    .and_then(|i| wp.windows.get(i))
                                    .map(|w| w.uuid.clone())
                                    .filter(|u| !u.is_empty());
                                if wp.hovered_card != new_card || wp.hovered_close != new_close {
                                    wp.hovered_card = new_card;
                                    wp.hovered_close = new_close;
                                    wp.dirty = true;
                                }
                            } else if wp.hovered_card.is_some() || wp.hovered_close.is_some() {
                                wp.hovered_card = None;
                                wp.hovered_close = None;
                                wp.dirty = true;
                            }
                        }
                    }
                    self.set_window_peek(target_peek);

                    if !over_preview
                        && self.config.show_window_previews
                        && self.fan_stack.is_none()
                        && !self.physics.is_menu_open()
                        && self.drag_state.is_none()
                    {
                        if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                            let has_windows = matches!(
                                self.entries.get(idx).map(|e| &e.kind),
                                Some(DockEntryKind::App(app))
                                    if !self.window_tracker.preview_windows_for_app(app).is_empty()
                            );
                            if has_windows {
                                self.preview_close_deadline = None;
                                if let Some(ref wp) = self.window_preview {
                                    if wp.entry_idx != idx {
                                        let _ = self.open_window_preview_for(idx);
                                    }
                                } else if self.preview_hover_idx != Some(idx)
                                    || self.preview_open_deadline.is_none()
                                {
                                    self.preview_hover_idx = Some(idx);
                                    self.preview_open_deadline = Some(
                                        Instant::now()
                                            + Duration::from_millis(PREVIEW_OPEN_DELAY_MS),
                                    );
                                }
                            } else {
                                self.preview_hover_idx = None;
                                self.preview_open_deadline = None;
                                if self.window_preview.is_some()
                                    && self.preview_close_deadline.is_none()
                                {
                                    self.preview_close_deadline = Some(
                                        Instant::now()
                                            + Duration::from_millis(PREVIEW_CLOSE_GRACE_MS),
                                    );
                                }
                            }
                        } else {
                            self.preview_hover_idx = None;
                            self.preview_open_deadline = None;
                            if self.window_preview.is_some()
                                && self.preview_close_deadline.is_none()
                            {
                                self.preview_close_deadline = Some(
                                    Instant::now()
                                        + Duration::from_millis(PREVIEW_CLOSE_GRACE_MS),
                                );
                            }
                        }
                    }

                    let target_cursor = if over_divider {
                        self.resize_cursor_icon()
                    } else if over_preview_interactive {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    };
                    self.set_cursor_icon(conn, target_cursor);
                    if let Some(ref mut fs) = self.fan_stack {
                        let (slot_hit, more_hit, back_hit) = fs.hit_test(pos.0, pos.1);
                        if slot_hit != fs.hovered_slot
                            || more_hit != fs.hover_more
                            || back_hit != fs.hover_back
                        {
                            fs.hovered_slot = slot_hit;
                            fs.hover_more = more_hit;
                            fs.hover_back = back_hit;
                            fs.dirty = true;
                        }
                    }

                    let mut reorder_pair: Option<(usize, usize)> = None;
                    let mut cancel_press = false;
                    if let Some(drag) = self.drag_state.as_mut() {
                        if !drag.active {
                            let dist = (pos.0 - drag.start_pos.0).hypot(pos.1 - drag.start_pos.1);
                            if dist >= 10.0 {
                                drag.active = true;
                                cancel_press = true;
                            }
                        }
                        let perp_dist = match self.config.position {
                            dock_core::DockPosition::Bottom | dock_core::DockPosition::Top => {
                                (pos.1 - drag.start_pos.1).abs()
                            }
                            dock_core::DockPosition::Left | dock_core::DockPosition::Right => {
                                (pos.0 - drag.start_pos.0).abs()
                            }
                        };
                        let unpin_threshold = (self.config.icon_size * 1.15).max(68.0);
                        drag.outside = drag.active && perp_dist >= unpin_threshold;

                        if drag.active && !drag.outside {
                            if let DragTarget::PinnedApp(ref mut pinned_idx) = drag.target {
                                let pinned_offset = usize::from(self.config.show_launchpad);
                                let current_entry_idx = *pinned_idx + pinned_offset;
                                if let Some(entry_idx) = self
                                    .physics
                                    .reorder_target_at_cursor(current_entry_idx, &self.config)
                                {
                                    if !self.config.active_apps_only
                                        && entry_idx >= pinned_offset
                                        && entry_idx < pinned_offset + self.pinned_apps.len()
                                    {
                                        let target_idx = entry_idx - pinned_offset;
                                        if target_idx != *pinned_idx {
                                            reorder_pair = Some((*pinned_idx, target_idx));
                                            *pinned_idx = target_idx;
                                            drag.reordered = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if cancel_press {
                        self.physics.set_pressed(false, &self.config);
                    }
                    let dragged_out_key = self
                        .drag_state
                        .as_ref()
                        .filter(|d| d.active && d.outside)
                        .map(|d| d.entry_key.clone());
                    self.physics.set_dragged_out_key(dragged_out_key);

                    let ghost_outside = self
                        .drag_state
                        .as_ref()
                        .filter(|d| d.active && d.outside)
                        .map(|d| d.icon_path.clone());
                    if let Some(icon_path) = ghost_outside {
                        let (out_x, out_y) = self.dock_to_output_pos(pos.0, pos.1);
                        if let Some(ref mut ghost) = self.drag_ghost {
                            if !ghost.is_fading() {
                                ghost.move_to(out_x, out_y);
                            } else {
                                self.drag_ghost = drag_ghost::DragGhost::new(
                                    &self.compositor_state,
                                    &self.layer_shell,
                                    &self.shm,
                                    &self.qh,
                                    self.active_output.as_ref(),
                                    icon_path.as_deref(),
                                    self.config.icon_size.round() as u32,
                                    self.scale_factor.ceil().max(1.0) as u32,
                                    out_x,
                                    out_y,
                                );
                            }
                        } else {
                            self.drag_ghost = drag_ghost::DragGhost::new(
                                &self.compositor_state,
                                &self.layer_shell,
                                &self.shm,
                                &self.qh,
                                self.active_output.as_ref(),
                                icon_path.as_deref(),
                                self.config.icon_size.round() as u32,
                                self.scale_factor.ceil().max(1.0) as u32,
                                out_x,
                                out_y,
                            );
                        }
                    } else if self.drag_ghost.as_ref().is_some_and(|g| !g.is_fading()) {
                        self.drag_ghost = None;
                    }
                    if let Some((from, to)) = reorder_pair {
                        let app = self.pinned_apps.remove(from);
                        self.pinned_apps.insert(to, app);
                        self.config.pinned_apps = self
                            .pinned_apps
                            .iter()
                            .map(|a| a.id.clone())
                            .collect();
                        self.sync_dock_state();
                    }
                    needs_redraw = true;
                }
                PointerEventKind::Leave { .. } => {
                    if self.divider_resize.is_some() {
                        continue;
                    }
                    self.current_cursor = None;
                    if let Some(drag) = self.drag_state.as_mut() {
                        if drag.active {
                            drag.outside = true;
                        }
                    }
                    self.physics.set_cursor(None);
                    self.menu_pressed_item = None;
                    if let Some(ref mut fs) = self.fan_stack {
                        fs.closing = true;
                        fs.dirty = true;
                    }
                    self.preview_hover_idx = None;
                    self.preview_open_deadline = None;
                    self.set_window_peek(None);
                    if self.window_preview.is_some() {
                        self.preview_close_deadline = Some(
                            Instant::now() + Duration::from_millis(PREVIEW_CLOSE_GRACE_MS),
                        );
                    }
                    if self.physics.is_menu_open() {
                        self.menu_leave_deadline =
                            Some(Instant::now() + Duration::from_millis(MENU_LEAVE_GRACE_MS));
                    } else if self.window_preview.is_none()
                        && self.config.hiding_enabled()
                        && self.should_hide_now()
                    {
                        self.hide_deadline = Some(
                            Instant::now() + Duration::from_millis(self.config.auto_hide_delay_ms),
                        );
                    }
                    needs_redraw = true;
                }
                PointerEventKind::Press { button, .. } if button == BTN_RIGHT => {
                    if self.fan_stack.is_some() {
                        self.fan_stack = None;
            stack_thumbs::cancel_pending();
                    self.layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
                    self.layer_surface.commit();
                    }
                    self.menu_pressed_item = None;
                    self.menu_leave_deadline = None;
                    if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                        if let Some(entry) = self.entries.get(idx) {
                            let is_running = self.physics.icon_is_running(idx);
                            let open_windows = match &entry.kind {
                                DockEntryKind::App(app) => {
                                    self.window_tracker.open_windows_for_app(app)
                                }
                                DockEntryKind::Trash { .. } | DockEntryKind::Spacer { .. } | DockEntryKind::Launchpad | DockEntryKind::MountedDrive(_) | DockEntryKind::Folder { .. } => Vec::new(),
                            };
                            let (folder_view_mode, folder_sort_order) = match &entry.kind {
                                DockEntryKind::Folder { path } => (
                                    self.config.folder_view_mode(path),
                                    self.config.folder_sort_order(path),
                                ),
                                _ => (
                                    dock_core::FolderViewMode::Auto,
                                    dock_core::FolderSortOrder::DateModified,
                                ),
                            };
                            let items = build_menu_items_localized(
                                entry,
                                is_running,
                                &open_windows,
                                self.config.language,
                                folder_view_mode,
                                folder_sort_order,
                            );
                            if self.physics.open_menu(idx, items) {
                                self.hide_deadline = None;
                                if !self.sync_canvas_size() {
                                    needs_redraw = true;
                                }
                            }
                        }
                    } else {
                        let monitors = self.connected_monitor_names();
                        let items = dock_core::menu::build_dock_quick_menu_with_monitors(&self.config, &monitors);
                        let anchor_pos = if self.config.position.is_vertical() {
                            event.position.1 as f32
                        } else {
                            event.position.0 as f32
                        };
                        if self.physics.open_dock_menu(anchor_pos, items) {
                            self.hide_deadline = None;
                            if !self.sync_canvas_size() {
                                needs_redraw = true;
                            }
                        }
                    }
                }
                PointerEventKind::Press { button, .. } if button == BTN_LEFT => {
                    if let Some(ref mut fs) = self.fan_stack {
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        let (slot_hit, more_hit, back_hit) = fs.hit_test(pos.0, pos.1);
                        let max_items = match fs.view_mode {
                            dock_core::FolderViewMode::Grid => 24,
                            dock_core::FolderViewMode::List => 16,
                            _ => 8,
                        };
                        if back_hit && fs.can_go_back() {
                            fs.nav_stack.pop();
                            if let Some(prev_path) = fs.nav_stack.last().cloned() {
                                fs.data = dock_core::stack::build_folder_stack_data_sorted(&prev_path, max_items, fs.sort_order);
                                let items: Vec<(usize, String)> = fs.data.items.iter().enumerate()
                                    .filter(|(_, it)| it.needs_async_thumb)
                                    .map(|(i, it)| (i, it.path.clone()))
                                    .collect();
                                let base_px = match fs.view_mode {
                                    dock_core::FolderViewMode::List => 28.0_f32,
                                    _ => self.config.icon_size,
                                };
                                let scale = self.renderer.as_ref().map(|r| r.scale_factor()).unwrap_or(1.0);
                                fs.generation = stack_thumbs::request_stack_thumbnails(items, (base_px * scale).round().max(32.0) as u32, self.event_tx.clone());
                                fs.pending_thumbs.clear();
                                fs.hovered_slot = None;
                                fs.hover_more = false;
                                fs.hover_back = false;
                                fs.dirty = true;
                                needs_redraw = true;
                                continue;
                            }
                        } else if let Some(slot_idx) = slot_hit {
                            if let Some(item) = fs.data.items.get(slot_idx).cloned() {
                                if item.is_dir
                                    && matches!(
                                        fs.view_mode,
                                        dock_core::FolderViewMode::Grid | dock_core::FolderViewMode::List
                                    )
                                {
                                    fs.nav_stack.push(item.path.clone());
                                    fs.data = dock_core::stack::build_folder_stack_data_sorted(&item.path, max_items, fs.sort_order);
                                    let items: Vec<(usize, String)> = fs.data.items.iter().enumerate()
                                        .filter(|(_, it)| it.needs_async_thumb)
                                        .map(|(i, it)| (i, it.path.clone()))
                                        .collect();
                                    let base_px = match fs.view_mode {
                                        dock_core::FolderViewMode::List => 28.0_f32,
                                        _ => self.config.icon_size,
                                    };
                                    let scale = self.renderer.as_ref().map(|r| r.scale_factor()).unwrap_or(1.0);
                                    fs.generation = stack_thumbs::request_stack_thumbnails(items, (base_px * scale).round().max(32.0) as u32, self.event_tx.clone());
                                    fs.pending_thumbs.clear();
                                    fs.hovered_slot = None;
                                    fs.hover_more = false;
                                    fs.hover_back = false;
                                    fs.dirty = true;
                                    needs_redraw = true;
                                    continue;
                                }
                                let _ = std::process::Command::new("xdg-open")
                                    .arg(&item.path)
                                    .spawn();
                            }
                        } else if more_hit {
                            let _ = std::process::Command::new("xdg-open")
                                .arg(&fs.data.folder_path)
                                .spawn();
                        }
                        fs.closing = true;
                        fs.dirty = true;
                        needs_redraw = true;
                        continue;
                    }
                    if let Some(hit_action) = self.window_preview.as_ref().and_then(|wp| {
                        let pl = wp.layout.as_ref()?;
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        pl.hit_test(pos.0, pos.1).map(|hit| (wp.entry_idx, hit, pl.cards.clone()))
                    }) {
                        let (entry_idx, hit, cards) = hit_action;
                        match hit {
                            dock_core::preview::PreviewHit::Close(card_idx) => {
                                if let Some(card) = cards.get(card_idx) {
                                    self.window_tracker.close_window_by_order(card.window_id);
                                    self.set_window_peek(None);
                                    if let Some(ref mut wp) = self.window_preview {
                                        wp.windows.retain(|w| w.id != card.window_id);
                                        wp.hovered_card = None;
                                        wp.hovered_close = None;
                                        wp.dirty = true;
                                        if wp.windows.is_empty() {
                                            self.window_preview = None;
                                        }
                                    }
                                    let _ = entry_idx;
                                    needs_redraw = true;
                                }
                                continue;
                            }
                            dock_core::preview::PreviewHit::Card(card_idx) => {
                                if let Some(card) = cards.get(card_idx) {
                                    self.window_tracker.activate_window_by_order(card.window_id);
                                }
                                self.clear_window_preview();
                                needs_redraw = true;
                                continue;
                            }
                        }
                    } else if self.clear_window_preview() {
                        needs_redraw = true;
                    }
                    if self.physics.is_menu_open() {
                        if let Some(item_idx) = self.physics.menu_hit_test(&self.config) {
                            self.menu_pressed_item = Some(item_idx);
                        } else if !self.physics.is_cursor_in_menu(&self.config) {
                            self.menu_pressed_item = None;
                            self.physics.close_menu();
                            needs_redraw = true;
                        }
                    } else if self.physics.divider_at_cursor(&self.config) {
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        let ratio = if self.config.icon_size > 0.0 {
                            (self.config.max_icon_size / self.config.icon_size).max(1.0)
                        } else {
                            1.0
                        };
                        let mut max_cfg = self.config.clone();
                        max_cfg.icon_size = 96.0;
                        max_cfg.max_icon_size = (96.0 * ratio).clamp(96.0, 128.0);
                        let cur_size = self.physics.canvas_size(&self.config);
                        let max_size = self.physics.canvas_size(&max_cfg);
                        let pin_size = (cur_size.0.max(max_size.0), cur_size.1.max(max_size.1));
                        self.divider_resize = Some(DividerResizeState {
                            start_edge_dist: self.edge_distance(pos),
                            start_icon_size: self.config.icon_size,
                            start_max_icon_size: self.config.max_icon_size,
                        });
                        self.physics.set_pinned_canvas_size(Some(pin_size));
                        self.physics.set_cursor(None);
                        self.sync_canvas_size();
                        self.drag_state = None;
                        self.set_cursor_icon(conn, self.resize_cursor_icon());
                        needs_redraw = true;
                    } else {
                        if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                            let pinned_offset = usize::from(self.config.show_launchpad);
                            let target = match self.entries.get(idx).map(|e| &e.kind) {
                                Some(DockEntryKind::Folder { path, .. }) => {
                                    Some(DragTarget::PinnedFolder(path.clone()))
                                }
                                _ if !self.config.active_apps_only
                                    && idx >= pinned_offset
                                    && idx < pinned_offset + self.pinned_apps.len() =>
                                {
                                    Some(DragTarget::PinnedApp(idx - pinned_offset))
                                }
                                _ => None,
                            };
                            let entry_key = self
                                .entries
                                .get(idx)
                                .map(|e| e.key.clone())
                                .unwrap_or_default();
                            let icon_path = self.entries.get(idx).and_then(|e| e.icon_path.clone());
                            self.drag_state = target.map(|target| DragState {
                                target,
                                entry_key,
                                icon_path,
                                start_pos: (event.position.0 as f32, event.position.1 as f32),
                                active: false,
                                outside: false,
                                reordered: false,
                            });
                        } else {
                            self.drag_state = None;
                        }
                        self.physics.set_pressed(true, &self.config);
                        needs_redraw = true;
                    }
                }
                PointerEventKind::Release { button, .. } if button == BTN_LEFT => {
                    if self.divider_resize.take().is_some() {
                        self.config.icon_size = self.config.icon_size.round().clamp(32.0, 96.0);
                        self.config.max_icon_size = self
                            .config
                            .max_icon_size
                            .round()
                            .clamp(self.config.icon_size, 128.0);
                        self.physics.set_pinned_canvas_size(None);
                        self.sync_canvas_size();
                        if !self.config.hiding_enabled() {
                            let resting_pill_h =
                                (self.config.icon_size + self.config.pill_padding_y * 2.0)
                                    .round() as i32;
                            self.layer_surface
                                .set_exclusive_zone(resting_pill_h + self.config.bottom_margin);
                            self.layer_surface.commit();
                        }
                        let icon_px = self.max_icon_phys_px();
                        if let Some(renderer) = &mut self.renderer {
                            renderer.sync_icons(&self.entries, icon_px);
                        }
                        self.config.save();
                        tracing::info!(
                            icon_size = self.config.icon_size,
                            max_icon_size = self.config.max_icon_size,
                            "Tamaño del dock actualizado desde el separador"
                        );
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        self.physics.set_cursor(Some(pos));
                        let icon = if self.physics.divider_at_cursor(&self.config) {
                            self.resize_cursor_icon()
                        } else {
                            CursorIcon::Default
                        };
                        self.set_cursor_icon(conn, icon);
                        needs_redraw = true;
                        continue;
                    }
                    if self.physics.is_menu_open() {
                        let pressed = self.menu_pressed_item.take();
                        let released = self.physics.menu_hit_test(&self.config);
                        if let (Some(a), Some(b)) = (pressed, released) {
                            if a == b {
                                if let Some(action) = self.physics.take_menu_action(a) {
                                    self.execute_menu_action(action);
                                    needs_redraw = true;
                                }
                            }
                        }
                    } else if let Some(drag) = self.drag_state.take().filter(|d| d.active) {
                        self.physics.set_pressed(false, &self.config);
                        self.physics.set_dragged_out_key(None);
                        if drag.outside {
                            if let Some(ref mut ghost) = self.drag_ghost {
                                ghost.start_fade(&self.qh);
                            }
                            match drag.target {
                                DragTarget::PinnedApp(pinned_idx) => {
                                    if pinned_idx < self.pinned_apps.len() {
                                        let removed = self.pinned_apps.remove(pinned_idx);
                                        self.config.pinned_apps = self
                                            .pinned_apps
                                            .iter()
                                            .map(|a| a.id.clone())
                                            .collect();
                                        self.config.save();
                                        tracing::info!(app = %removed.name, "Aplicación desfijada mediante arrastre");
                                        self.sync_dock_state();
                                    }
                                }
                                DragTarget::PinnedFolder(folder_path) => {
                                    let before = self.config.pinned_folders.len();
                                    self.config.pinned_folders.retain(|p| p != &folder_path);
                                    self.config.folder_view_modes.remove(&folder_path);
                self.config.folder_sort_orders.remove(&folder_path);
                                    if self.config.pinned_folders.len() != before {
                                        if self.fan_stack.as_ref().is_some_and(|fs| fs.data.folder_path == folder_path) {
                                            self.fan_stack = None;
            stack_thumbs::cancel_pending();
                    self.layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
                    self.layer_surface.commit();
                                        }
                                        self.config.save();
                                        tracing::info!(folder = %folder_path, "Carpeta desfijada mediante arrastre");
                                        self.sync_dock_state();
                                    }
                                }
                            }
                        } else {
                            if self.drag_ghost.as_ref().is_some_and(|g| !g.is_fading()) {
                                self.drag_ghost = None;
                            }
                            if drag.reordered {
                            self.config.pinned_apps = self
                                .pinned_apps
                                .iter()
                                .map(|a| a.id.clone())
                                .collect();
                            self.config.save();
                            tracing::info!("Nuevo orden de aplicaciones fijadas guardado en config.toml");
                            }
                        }
                        needs_redraw = true;
                    } else {
                        self.drag_state = None;
                        if let Some(idx) = self.physics.set_pressed(false, &self.config) {
                            if let Some(entry) = self.entries.get(idx) {
                                match &entry.kind {
                                    DockEntryKind::App(app) => {
                                        if self.modifiers.shift {
                                            if !app.exec.is_empty() {
                                                self.physics.trigger_bounce(idx, &self.config);
                                                app.launch();
                                            }
                                        } else if !self.window_tracker.toggle_or_activate(app)
                                            && !app.exec.is_empty()
                                        {
                                            self.physics.trigger_bounce(idx, &self.config);
                                            app.launch();
                                        }
                                    }
                                    DockEntryKind::Spacer { .. } => {}
                                    DockEntryKind::Launchpad => dock_core::desktop::open_launchpad(),
                                DockEntryKind::Trash { .. } => {
                                        open_trash();
                                    }
                                DockEntryKind::MountedDrive(drive) => {
                                        let _ = std::process::Command::new("xdg-open")
                                            .arg(&drive.mount_point)
                                            .spawn();
                                    }
                                DockEntryKind::Folder { path } => {
                                        let configured_mode = self.config.folder_view_mode(path);
                                        let sort_order = self.config.folder_sort_order(path);
                                        let max_init = if configured_mode == dock_core::FolderViewMode::Fan {
                                            8
                                        } else {
                                            dock_core::stack::MAX_GRID_ITEMS
                                        };
                                        let mut data = dock_core::stack::build_folder_stack_data_sorted(
                                            path,
                                            max_init,
                                            sort_order,
                                        );
                                        let resolved_mode = dock_core::stack::resolve_folder_view_mode(
                                            configured_mode,
                                            data.total_count,
                                        );
                                        if resolved_mode == dock_core::FolderViewMode::Fan && data.items.len() > 8 {
                                            data.items.truncate(8);
                                            data.remaining_count = data.total_count.saturating_sub(data.items.len());
                                        }
                                        let cw = self.requested_width.max(1) as f32;
                                        let ch = self.requested_height.max(1) as f32;
                                        let layout = match resolved_mode {
                                            dock_core::FolderViewMode::List => {
                                                StackLayout::List(dock_core::stack::compute_list_layout(
                                                    &data,
                                                    event.position.0 as f32,
                                                    event.position.1 as f32,
                                                    cw,
                                                    ch,
                                                    self.config.icon_size,
                                                    self.config.position,
                                                    0.05,
                                                    self.config.language.resolve(),
                                                    false,
                                                ))
                                            }
                                            dock_core::FolderViewMode::Grid => {
                                                StackLayout::Grid(dock_core::stack::compute_grid_layout(
                                                    &data,
                                                    event.position.0 as f32,
                                                    event.position.1 as f32,
                                                    cw,
                                                    ch,
                                                    self.config.icon_size,
                                                    self.config.position,
                                                    0.05,
                                                    self.config.language.resolve(),
                                                    false,
                                                ))
                                            }
                                            _ => StackLayout::Fan(dock_core::stack::compute_fan_layout(
                                                &data,
                                                event.position.0 as f32,
                                                event.position.1 as f32,
                                                cw,
                                                ch,
                                                self.config.icon_size,
                                                self.config.position,
                                                0.05,
                                                self.config.language.resolve(),
                                            )),
                                        };
                                        let root_path = data.folder_path.clone();
                                        self.layer_surface.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
                                        self.layer_surface.commit();
                                        let generation = self.dispatch_stack_thumbnails(&data, resolved_mode);
                                        self.fan_stack = Some(FanStackState {
                                            entry_idx: idx,
                                            view_mode: resolved_mode,
                                            sort_order,
                                            nav_stack: vec![root_path],
                                            data,
                                            layout,
                                            hovered_slot: None,
                                            hover_more: false,
                                            hover_back: false,
                                            progress: 0.05,
                                            closing: false,
                                            dirty: true,
                                            anchor: None,
                                            generation,
                                            pending_thumbs: Vec::new(),
                                        });
                                        self.sync_canvas_size();
                                        self.hide_deadline = None;
                                    }
                                }
                            }
                        }
                        needs_redraw = true;
                    }
                }
                PointerEventKind::Press { button, .. } if button == BTN_MIDDLE => {
                    if self.physics.is_menu_open() {
                        self.physics.close_menu();
                    }
                    if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                        if let Some(entry) = self.entries.get(idx) {
                            match &entry.kind {
                                DockEntryKind::App(app) => {
                                    if !app.exec.is_empty() {
                                        self.physics.trigger_bounce(idx, &self.config);
                                        app.launch();
                                    }
                                }
                                DockEntryKind::Spacer { .. } => {}
                                DockEntryKind::Launchpad => dock_core::desktop::open_launchpad(),
                                DockEntryKind::Trash { .. } => {
                                    open_trash();
                                }
                                DockEntryKind::MountedDrive(drive) => {
                                    let _ = std::process::Command::new("xdg-open")
                                        .arg(&drive.mount_point)
                                        .spawn();
                                }
                                DockEntryKind::Folder { path } => {
                                    let _ = std::process::Command::new("xdg-open")
                                        .arg(path)
                                        .spawn();
                                }
                            }
                        }
                    }
                    needs_redraw = true;
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let delta = if vertical.discrete != 0 {
                        vertical.discrete as f64
                    } else {
                        vertical.absolute
                    };
                    if delta.abs() > 0.0 && !self.physics.is_menu_open() {
                        let ready = self.last_scroll.is_none_or(|t| {
                            t.elapsed() >= Duration::from_millis(SCROLL_CYCLE_COOLDOWN_MS)
                        });
                        if ready {
                            if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                                if let Some(DockEntryKind::App(app)) =
                                    self.entries.get(idx).map(|e| &e.kind)
                                {
                                    if self.window_tracker.cycle_windows(app, delta > 0.0) {
                                        self.last_scroll = Some(Instant::now());
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if needs_redraw {
            self.request_redraw();
        }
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
            let display_ptr = self.conn.backend().display_ptr() as *mut c_void;
            let surface_ptr = layer.wl_surface().id().as_ptr() as *mut c_void;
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
delegate_pointer!(DockApp);

impl KeyboardHandler for DockApp {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        self.modifiers = Modifiers::default();
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        let mut redraw = false;
        if let Some(ref mut fs) = self.fan_stack {
            let max_items = match fs.view_mode {
                dock_core::FolderViewMode::Grid => 24,
                dock_core::FolderViewMode::List => 16,
                _ => 8,
            };
            let is_grid = matches!(fs.layout, StackLayout::Grid(_));
            let is_list = matches!(fs.layout, StackLayout::List(_));
            let count = fs.data.items.len();
            let can_back = fs.can_go_back();
            let cols = if let StackLayout::Grid(ref gl) = fs.layout {
                if let Some(first) = gl.slots.first() {
                    let y0 = first.cell_rect[1];
                    gl.slots
                        .iter()
                        .take_while(|slot| (slot.cell_rect[1] - y0).abs() < 1.0)
                        .count()
                        .max(1)
                } else {
                    1
                }
            } else {
                1
            };

            let mut navigate_to: Option<(String, bool)> = None; // (path, push)

            match event.keysym {
                Keysym::Escape => {
                    fs.closing = true;
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::BackSpace if can_back => {
                    fs.nav_stack.pop();
                    if let Some(prev_path) = fs.nav_stack.last().cloned() {
                        navigate_to = Some((prev_path, false));
                    }
                }
                Keysym::Left if is_list && can_back => {
                    fs.nav_stack.pop();
                    if let Some(prev_path) = fs.nav_stack.last().cloned() {
                        navigate_to = Some((prev_path, false));
                    }
                }
                Keysym::Right if is_list => {
                    if let Some(idx) = fs.hovered_slot {
                        if let Some(item) = fs.data.items.get(idx) {
                            if item.is_dir {
                                navigate_to = Some((item.path.clone(), true));
                            }
                        }
                    }
                }
                Keysym::Down if is_list || is_grid => {
                    if fs.hover_back {
                        fs.hover_back = false;
                        if count > 0 {
                            fs.hovered_slot = Some(0);
                            fs.hover_more = false;
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if let Some(i) = fs.hovered_slot {
                        let step = if is_grid { cols } else { 1 };
                        if i + step < count {
                            fs.hovered_slot = Some(i + step);
                            fs.hover_more = false;
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if fs.hover_more {
                        fs.hover_more = false;
                        if can_back {
                            fs.hover_back = true;
                            fs.hovered_slot = None;
                        } else if count > 0 {
                            fs.hovered_slot = Some(0);
                        } else {
                            fs.hover_more = true;
                        }
                    } else if count > 0 {
                        fs.hovered_slot = Some(0);
                    } else {
                        fs.hover_more = true;
                    }
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::Up if is_list || is_grid => {
                    if fs.hover_more {
                        fs.hover_more = false;
                        if count > 0 {
                            fs.hovered_slot = Some(count - 1);
                        } else if can_back {
                            fs.hover_back = true;
                        } else {
                            fs.hover_more = true;
                        }
                    } else if let Some(i) = fs.hovered_slot {
                        let step = if is_grid { cols } else { 1 };
                        if i >= step {
                            fs.hovered_slot = Some(i - step);
                        } else if can_back {
                            fs.hovered_slot = None;
                            fs.hover_back = true;
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if fs.hover_back {
                        fs.hover_back = false;
                        fs.hover_more = true;
                    } else if count > 0 {
                        fs.hovered_slot = Some(count - 1);
                    } else {
                        fs.hover_more = true;
                    }
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::Right if is_grid => {
                    if fs.hover_back {
                        fs.hover_back = false;
                        if count > 0 {
                            fs.hovered_slot = Some(0);
                        } else {
                            fs.hover_more = true;
                        }
                    } else if let Some(i) = fs.hovered_slot {
                        if i + 1 < count {
                            fs.hovered_slot = Some(i + 1);
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if fs.hover_more {
                        fs.hover_more = false;
                        if count > 0 {
                            fs.hovered_slot = Some(0);
                        } else {
                            fs.hover_more = true;
                        }
                    } else if count > 0 {
                        fs.hovered_slot = Some(0);
                    } else {
                        fs.hover_more = true;
                    }
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::Left if is_grid => {
                    if fs.hover_more {
                        fs.hover_more = false;
                        if count > 0 {
                            fs.hovered_slot = Some(count - 1);
                        } else if can_back {
                            fs.hover_back = true;
                        } else {
                            fs.hover_more = true;
                        }
                    } else if let Some(i) = fs.hovered_slot {
                        if i > 0 {
                            fs.hovered_slot = Some(i - 1);
                        } else if can_back {
                            fs.hovered_slot = None;
                            fs.hover_back = true;
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if fs.hover_back {
                        fs.hover_back = false;
                        fs.hover_more = true;
                    } else if count > 0 {
                        fs.hovered_slot = Some(count - 1);
                    } else {
                        fs.hover_more = true;
                    }
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::Return | Keysym::KP_Enter if is_list || is_grid => {
                    if fs.hover_back && can_back {
                        fs.nav_stack.pop();
                        if let Some(prev_path) = fs.nav_stack.last().cloned() {
                            navigate_to = Some((prev_path, false));
                        }
                    } else if fs.hover_more {
                        let _ = std::process::Command::new("xdg-open")
                            .arg(&fs.data.folder_path)
                            .spawn();
                        fs.closing = true;
                        fs.dirty = true;
                        redraw = true;
                    } else if let Some(slot_idx) = fs.hovered_slot {
                        if let Some(item) = fs.data.items.get(slot_idx).cloned() {
                            if item.is_dir {
                                navigate_to = Some((item.path, true));
                            } else {
                                let _ = std::process::Command::new("xdg-open")
                                    .arg(&item.path)
                                    .spawn();
                                fs.closing = true;
                                fs.dirty = true;
                                redraw = true;
                            }
                        }
                    }
                }
                _ => {}
            }

            if let Some((target_path, push)) = navigate_to {
                if push {
                    fs.nav_stack.push(target_path.clone());
                }
                fs.data = dock_core::stack::build_folder_stack_data_sorted(
                    &target_path,
                    max_items,
                    fs.sort_order,
                );
                let items: Vec<(usize, String)> = fs
                    .data
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| it.needs_async_thumb)
                    .map(|(i, it)| (i, it.path.clone()))
                    .collect();
                let base_px = match fs.view_mode {
                    dock_core::FolderViewMode::List => 28.0_f32,
                    _ => self.config.icon_size,
                };
                let scale = self.renderer.as_ref().map(|r| r.scale_factor()).unwrap_or(1.0);
                fs.generation = stack_thumbs::request_stack_thumbnails(
                    items,
                    (base_px * scale).round().max(32.0) as u32,
                    self.event_tx.clone(),
                );
                fs.pending_thumbs.clear();
                fs.hovered_slot = if fs.data.items.is_empty() {
                    None
                } else {
                    Some(0)
                };
                fs.hover_more = false;
                fs.hover_back = false;
                fs.dirty = true;
                redraw = true;
            }
        }
        if redraw {
            self.request_redraw();
        }
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;
    }
}

delegate_keyboard!(DockApp);

fn parse_uri_list(raw: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("file://") {
            // Quitar posible hostname (file://localhost/...)
            let path_part = if let Some(stripped) = rest.strip_prefix("localhost") {
                stripped
            } else {
                rest
            };
            let bytes = path_part.as_bytes();
            let mut decoded = Vec::with_capacity(bytes.len());
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'%' && i + 2 < bytes.len() {
                    if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                        if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                            decoded.push(val);
                            i += 3;
                            continue;
                        }
                    }
                }
                decoded.push(bytes[i]);
                i += 1;
            }
            if let Ok(s) = String::from_utf8(decoded) {
                paths.push(s);
            }
        } else {
            paths.push(trimmed.to_string());
        }
    }
    paths
}

fn move_files_to_trash(paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let mut args: Vec<&str> = Vec::with_capacity(paths.len() + 2);
    args.push("move");
    for p in paths {
        args.push(p.as_str());
    }
    args.push("trash:/");

    let ok = std::process::Command::new("kioclient")
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok();

    if !ok {
        let _ = std::process::Command::new("gio")
            .arg("trash")
            .args(paths)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

impl DataDeviceHandler for DockApp {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
        x: f64,
        y: f64,
        wl_surface: &wl_surface::WlSurface,
    ) {
        if wl_surface != self.layer_surface.wl_surface() {
            return;
        }
        self.hide_deadline = None;
        if self.config.hiding_enabled() {
            self.physics.set_hidden(false);
        }
        self.physics.set_cursor(Some((x as f32, y as f32)));

        if let Some(offer) = self
            .data_device
            .as_ref()
            .and_then(|d| d.data().drag_offer())
        {
            let has_uris = offer.with_mime_types(|mimes| {
                mimes.iter().any(|m| m == "text/uri-list")
            });
            tracing::info!(has_uris, "DnD enter recibido en el dock");
            if has_uris {
                offer.accept_mime_type(offer.serial, Some("text/uri-list".to_string()));
                offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
            }
        }
        self.request_redraw();
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
    ) {
        self.physics.set_cursor(None);
        if self.config.hiding_enabled() && self.should_hide_now() {
            self.hide_deadline = Some(
                Instant::now() + Duration::from_millis(self.config.auto_hide_delay_ms),
            );
        }
        self.request_redraw();
    }

    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
        x: f64,
        y: f64,
    ) {
        self.physics.set_cursor(Some((x as f32, y as f32)));
        self.request_redraw();
    }

    fn selection(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
    ) {
    }

    fn drop_performed(
        &mut self,
        conn: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
    ) {
        let Some(offer) = self
            .data_device
            .as_ref()
            .and_then(|d| d.data().drag_offer())
        else {
            return;
        };

        let target = self
            .physics
            .icon_at_cursor(&self.config)
            .and_then(|idx| self.entries.get(idx).map(|e| (idx, e.kind.clone())));

        if let Ok(mut pipe) = offer.receive("text/uri-list".to_string()) {
            let _ = conn.flush();
            if let Some((idx, _)) = &target {
                self.physics.trigger_bounce(*idx, &self.config);
            }
            let tx = self.event_tx.clone();
            std::thread::spawn(move || {
                use std::io::Read;
                let mut raw = String::new();
                if pipe.read_to_string(&mut raw).is_ok() {
                    let paths = parse_uri_list(&raw);
                    tracing::info!(?paths, "DnD drop recibido en el dock");
                    if paths.is_empty() {
                        return;
                    }

                    let desktop_items: Vec<String> = paths
                        .iter()
                        .filter(|p| {
                            p.ends_with(".desktop") || p.starts_with("applications:")
                        })
                        .cloned()
                        .collect();

                    if !desktop_items.is_empty() {
                        let _ = tx.send(SystemEvent::PinDesktopFiles(desktop_items));
                    } else {
                        let mut handled = false;
                        if let Some((_, kind)) = target {
                            match kind {
                                DockEntryKind::App(app) => {
                                    app.launch_with_files(&paths);
                                    handled = true;
                                }
                                DockEntryKind::Trash { .. } => {
                                    move_files_to_trash(&paths);
                                    handled = true;
                                }
                                DockEntryKind::MountedDrive(_)
                                | DockEntryKind::Folder { .. }
                                | DockEntryKind::Spacer { .. }
                                | DockEntryKind::Launchpad => {}
                            }
                        }
                        if !handled {
                            let folder_items: Vec<String> = paths
                                .iter()
                                .filter(|p| std::path::Path::new(p).is_dir())
                                .cloned()
                                .collect();
                            if !folder_items.is_empty() {
                                let _ = tx.send(SystemEvent::PinFolders(folder_items));
                            }
                        }
                    }
                }
            });
        }

        offer.finish();
        self.physics.set_cursor(None);
        self.request_redraw();
    }
}

impl DataOfferHandler for DockApp {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}

impl DataSourceHandler for DockApp {
    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_source::WlDataSource,
        _: Option<String>,
    ) {
    }

    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_source::WlDataSource,
        _: String,
        _: WritePipe,
    ) {
    }

    fn cancelled(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_source::WlDataSource,
    ) {
    }

    fn dnd_dropped(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_source::WlDataSource,
    ) {
    }

    fn dnd_finished(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_source::WlDataSource,
    ) {
    }

    fn action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_source::WlDataSource,
        _: DndAction,
    ) {
    }
}

delegate_data_device!(DockApp);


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
