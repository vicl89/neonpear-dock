use smithay_client_toolkit::data_device_manager::{
    data_device::DataDevice,
    DataDeviceManagerState,
};
mod media_art;
mod stack_thumbs;
mod wallpaper_worker;
pub use wallpaper_worker::sample_wallpaper_file_seed;
mod blur;
mod dnd;
mod keyboard;
mod menu_actions;
mod pointer;
mod render;
mod surface;
mod drag_ghost;

use smithay_client_toolkit::{shm::{slot::{Buffer, SlotPool}, Shm}};
mod screenshot;
mod windows;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use blur::BlurController;
use calloop::channel::{Channel, Event as ChannelEvent};
use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use dock_core::desktop::{
    normalize_id, AppCatalog, DesktopApp, DockEntry, DockEntryKind,
    DockSection,
};
use dock_core::physics::DockPhysics;
use dock_core::{DockConfig, GlassTheme, GlassTintTransition, HideMode, ThemeTransition};
use dock_render::DockRenderer;
use smithay_client_toolkit::{
    compositor::{CompositorState},
    delegate_registry,
    delegate_seat,
    output::{OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::Modifiers,
        pointer::{CursorIcon, ThemeSpec, ThemedPointer},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface,
        },
        WaylandSurface,
    },
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::WpFractionalScaleV1,
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport,
    wp_viewporter::WpViewporter,
};
use wayland_client::{
    delegate_noop,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_seat},
    Connection, Dispatch, QueueHandle,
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

/// Parche parcial recibido desde `com.canonical.Unity.LauncherEntry.Update`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LauncherEntryPatch {
    pub count: Option<u64>,
    pub count_visible: Option<bool>,
    pub progress: Option<f64>,
    pub progress_visible: Option<bool>,
}

impl LauncherEntryPatch {
    pub fn is_empty(&self) -> bool {
        self.count.is_none()
            && self.count_visible.is_none()
            && self.progress.is_none()
            && self.progress_visible.is_none()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct LauncherEntryState {
    count: u64,
    count_visible: bool,
    count_visible_explicit: bool,
    progress: f32,
    progress_visible: bool,
    had_open_window: bool,
}

impl LauncherEntryState {
    fn effective_count(&self) -> u64 {
        if self.count_visible {
            self.count
        } else {
            0
        }
    }

    fn effective_progress(&self) -> Option<f32> {
        self.progress_visible.then_some(self.progress)
    }

    fn is_prunable(&self) -> bool {
        self.effective_count() == 0 && !self.progress_visible && self.progress == 0.0
    }

    /// Aplica un parche parcial sin destruir propiedades no incluidas.
    /// Devuelve `true` si cambió algún valor visible (con deduplicación sub-píxel de progreso).
    fn apply(&mut self, patch: LauncherEntryPatch) -> bool {
        let prev_count = self.effective_count();
        let prev_progress = self.effective_progress();

        if let Some(c) = patch.count {
            self.count = c;
            if !self.count_visible_explicit {
                self.count_visible = true;
            }
        }
        if let Some(vis) = patch.count_visible {
            self.count_visible = vis;
            self.count_visible_explicit = true;
        }
        if let Some(vis) = patch.progress_visible {
            self.progress_visible = vis;
            if !vis {
                self.progress = 0.0;
            }
        }
        if let Some(raw) = patch.progress {
            if raw.is_finite() && patch.progress_visible != Some(false) {
                let clamped = raw.clamp(0.0, 1.0) as f32;
                let meaningful = !self.progress_visible
                    || prev_progress.is_none()
                    || (clamped - self.progress).abs() >= 0.001_95
                    || (clamped == 0.0 && self.progress != 0.0)
                    || (clamped == 1.0 && self.progress != 1.0);
                if meaningful {
                    self.progress = clamped;
                }
            }
        }

        let next_count = self.effective_count();
        let next_progress = self.effective_progress();
        let count_changed = prev_count != next_count;
        let progress_changed = match (prev_progress, next_progress) {
            (None, None) => false,
            (Some(_), None) | (None, Some(_)) => true,
            (Some(a), Some(b)) => (a - b).abs() > f32::EPSILON,
        };
        count_changed || progress_changed
    }

    /// Protege contra barras de progreso huérfanas: si la app pasa de tener ventanas abiertas
    /// a 0 ventanas, oculta `progress_visible` sin impedir que un trabajo en segundo plano lo reactive.
    fn sync_window_presence(&mut self, is_open_now: bool) -> bool {
        if is_open_now {
            self.had_open_window = true;
            false
        } else if self.had_open_window {
            self.had_open_window = false;
            if self.progress_visible {
                self.progress_visible = false;
                self.progress = 0.0;
                return true;
            }
            false
        } else {
            false
        }
    }
}

#[derive(Debug, Clone)]
pub enum SystemEvent {
    SetDark(bool),
    CurrentActivityChanged(Option<String>),
    TrashChanged(bool),
    MountedDrivesChanged(Vec<dock_core::MountedDrive>),
    PinFolders(Vec<String>),
    LauncherEntryUpdate {
        app_id: String,
        patch: LauncherEntryPatch,
    },
    ConfigReloaded(DockConfig),
    PinDesktopFiles(Vec<String>),
    SystemFontChanged,
    IconThemeChanged,
    WallpaperSourceChanged,
    WallpaperColorReady {
        generation: u64,
        seed_rgb: Option<[u8; 3]>,
    },
    WindowThumbnailReady {
        window_id: u64,
        thumbnail: dock_core::preview::PreviewThumbnail,
    },
    StackThumbnailReady {
        generation: u64,
        slot_idx: usize,
        decoded: dock_render::icons::DecodedIcon,
    },
    MprisPlayerUpdated(dock_core::media::MprisPlayerState),
    MprisPlayerRemoved(String),
    MprisPositionSynced {
        bus_name: String,
        position_us: i64,
        captured_at: Instant,
    },
    MediaArtReady {
        generation: u64,
        bus_name: String,
        art_url: String,
        artwork: Option<dock_core::media::MediaArtwork>,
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
const MEDIA_PROGRESS_TICK_MS: u64 = 250;

struct MediaPreviewState {
    entry_idx: usize,
    entry_key: String,
    app_name: String,
    bus_name: String,
    player: dock_core::media::MprisPlayerState,
    artwork_url: Option<String>,
    artwork_generation: u64,
    artwork: Option<dock_core::media::MediaArtwork>,
    layout: Option<dock_core::media::MediaPreviewLayout>,
    hovered: Option<dock_core::media::MediaPreviewHit>,
    last_rendered_elapsed_sec: Option<i64>,
    last_rendered_remaining_sec: Option<i64>,
    last_rendered_bar_px: Option<u32>,
    dirty: bool,
}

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
    media_preview: Option<MediaPreviewState>,
    mpris_players: HashMap<String, dock_core::media::MprisPlayerState>,
    mpris_cmd_tx: std::sync::mpsc::Sender<dock_core::media::MprisCommand>,
    preview_hover_idx: Option<usize>,
    preview_open_deadline: Option<Instant>,
    preview_close_deadline: Option<Instant>,
    media_progress_deadline: Option<Instant>,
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
    launcher_entries: HashMap<String, LauncherEntryState>,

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
    tint_transition: GlassTintTransition,
    wallpaper_seed: Option<[u8; 3]>,
    wallpaper_generation: u64,
    current_activity_id: Option<String>,
    last_stack_tint_key: Option<[u8; 3]>,
    last_preview_style_key: Option<(bool, [u8; 4])>,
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
    fn target_is_dark(&self) -> bool {
        self.theme.target >= 0.5
    }

    fn compute_target_tint(&self) -> [f32; 4] {
        match self.config.glass_theme {
            GlassTheme::Custom => [
                f32::from(self.config.custom_tint[0]) / 255.0,
                f32::from(self.config.custom_tint[1]) / 255.0,
                f32::from(self.config.custom_tint[2]) / 255.0,
                1.0,
            ],
            GlassTheme::Wallpaper => {
                if let Some(seed) = self.wallpaper_seed {
                    let [r, g, b] =
                        dock_core::wallpaper::adapt_color_for_glass(seed, self.target_is_dark());
                    [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 0.0]
                }
            }
            GlassTheme::Auto | GlassTheme::Dark | GlassTheme::Light => [0.0, 0.0, 0.0, 0.0],
        }
    }

    fn update_tint_target(&mut self) {
        let next = self.compute_target_tint();
        self.tint_transition.set_target(next);
    }

    fn refresh_wallpaper_color(&mut self) {
        if self.config.glass_theme != GlassTheme::Wallpaper {
            return;
        }
        self.wallpaper_generation = wallpaper_worker::request_wallpaper_color(
            self.current_activity_id.clone(),
            self.target_is_dark(),
            self.event_tx.clone(),
        );
    }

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
        let open_app_ids = self.window_tracker.all_open_app_ids();
        let mut orphaned_progress_cleared = false;
        for (key, entry_state) in &mut self.launcher_entries {
            let is_open_now = open_app_ids.contains(key)
                || self.entries.iter().any(|entry| {
                    matches!(
                        &entry.kind,
                        DockEntryKind::App(app)
                            if app.matches_app_id(key)
                                && self.window_tracker.has_any_window_for_app(app)
                    )
                });
            if entry_state.sync_window_presence(is_open_now) {
                orphaned_progress_cleared = true;
            }
        }
        self.launcher_entries.retain(|_, st| !st.is_prunable());

        let badge_counts: Vec<u64> = self
            .entries
            .iter()
            .map(|entry| match &entry.kind {
                DockEntryKind::App(app) => self
                    .launcher_entries
                    .iter()
                    .filter(|(k, _)| app.matches_app_id(k))
                    .map(|(_, st)| st.effective_count())
                    .find(|&c| c > 0)
                    .unwrap_or(0),
                DockEntryKind::Trash { .. }
                | DockEntryKind::Spacer { .. }
                | DockEntryKind::Launchpad
                | DockEntryKind::MountedDrive(_)
                | DockEntryKind::Folder { .. } => 0,
            })
            .collect();
        let badges_changed = self.physics.set_badge_counts(&badge_counts);

        let progress_states: Vec<Option<f32>> = self
            .entries
            .iter()
            .map(|entry| match &entry.kind {
                DockEntryKind::App(app) => self
                    .launcher_entries
                    .iter()
                    .filter(|(k, _)| app.matches_app_id(k))
                    .find_map(|(_, st)| st.effective_progress()),
                DockEntryKind::Trash { .. }
                | DockEntryKind::Spacer { .. }
                | DockEntryKind::Launchpad
                | DockEntryKind::MountedDrive(_)
                | DockEntryKind::Folder { .. } => None,
            })
            .collect();
        let progress_changed = self.physics.set_progress_states(&progress_states);
        let hide_changed = self.evaluate_hide_state(DODGE_HIDE_DELAY_MS);

        let icon_px = self.max_icon_phys_px();
        if let Some(renderer) = &mut self.renderer {
            renderer.sync_icons(&self.entries, icon_px);
        }

        if self.sync_canvas_size() {
            return;
        }

        if entries_changed
            || phys_changed
            || running_changed
            || min_changed
            || attn_changed
            || badges_changed
            || progress_changed
            || orphaned_progress_cleared
            || hide_changed
        {
            self.request_redraw();
        }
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
            state.clear_media_preview();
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

delegate_seat!(DockApp);

delegate_registry!(DockApp);
delegate_noop!(DockApp: ignore ExtBackgroundEffectManagerV1);
delegate_noop!(DockApp: ignore ExtBackgroundEffectSurfaceV1);
delegate_noop!(DockApp: ignore OrgKdeKwinBlurManager);
delegate_noop!(DockApp: ignore OrgKdeKwinBlur);
delegate_noop!(DockApp: ignore WpFractionalScaleManagerV1);
delegate_noop!(DockApp: ignore WpViewporter);
delegate_noop!(DockApp: ignore WpViewport);

pub fn run_wayland_loop(
    config: DockConfig,
    catalog: AppCatalog,
    pinned_apps: Vec<DesktopApp>,
    trash_full: bool,
    event_tx: calloop::channel::Sender<SystemEvent>,
    event_rx: Channel<SystemEvent>,
    mpris_cmd_tx: std::sync::mpsc::Sender<dock_core::media::MprisCommand>,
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
    let window_tracker = WindowTracker::bind(
        &globals,
        &qh,
        config.current_desktop_only,
        config.current_activity_only,
    );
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
        media_preview: None,
        mpris_players: HashMap::new(),
        mpris_cmd_tx,
        preview_hover_idx: None,
        preview_open_deadline: None,
        preview_close_deadline: None,
        media_progress_deadline: None,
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
        launcher_entries: HashMap::new(),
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
        tint_transition: GlassTintTransition::default(),
        wallpaper_seed: None,
        wallpaper_generation: 0,
        current_activity_id: None,
        last_stack_tint_key: None,
        last_preview_style_key: None,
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

    if app.config.glass_theme == GlassTheme::Custom {
        let initial_tint = app.compute_target_tint();
        app.tint_transition.current = initial_tint;
        app.tint_transition.target = initial_tint;
    } else if app.config.glass_theme == GlassTheme::Wallpaper {
        app.refresh_wallpaper_color();
    }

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
                    SystemEvent::MprisPlayerUpdated(player) => {
                        state.handle_mpris_update(player);
                    }
                    SystemEvent::MprisPlayerRemoved(bus_name) => {
                        state.handle_mpris_removed(&bus_name);
                    }
                    SystemEvent::MprisPositionSynced {
                        bus_name,
                        position_us,
                        captured_at,
                    } => {
                        state.handle_mpris_position_synced(&bus_name, position_us, captured_at);
                    }
                    SystemEvent::MediaArtReady {
                        generation,
                        bus_name,
                        art_url,
                        artwork,
                    } => {
                        if let Some(ref mut mp) = state.media_preview {
                            if mp.artwork_generation == generation
                                && mp.bus_name == bus_name
                                && mp.artwork_url.as_deref() == Some(art_url.as_str())
                            {
                                mp.artwork = artwork;
                                mp.dirty = true;
                                state.request_redraw();
                            }
                        }
                    }
                    SystemEvent::SetDark(is_dark) => {
                        tracing::info!(is_dark, "Cambio de esquema de color detectado");
                        state.theme.set_dark(is_dark);
                        state.update_tint_target();
                        if state.config.glass_theme == GlassTheme::Wallpaper {
                            state.refresh_wallpaper_color();
                        }
                        state.request_redraw();
                    }
                    SystemEvent::CurrentActivityChanged(activity_id) => {
                        let activity_changed = state.current_activity_id != activity_id;
                        state.current_activity_id = activity_id.clone();
                        if activity_changed && state.config.glass_theme == GlassTheme::Wallpaper {
                            state.refresh_wallpaper_color();
                        }
                        if state.window_tracker.set_current_activity(activity_id) {
                            state.window_preview = None;
                            state.clear_media_preview();
                            state.set_window_peek(None);
                            state.sync_dock_state();
                        }
                    }
                    SystemEvent::WallpaperSourceChanged => {
                        if state.config.glass_theme == GlassTheme::Wallpaper {
                            state.refresh_wallpaper_color();
                        }
                    }
                    SystemEvent::WallpaperColorReady {
                        generation,
                        seed_rgb,
                    } => {
                        if generation == state.wallpaper_generation
                            && state.config.glass_theme == GlassTheme::Wallpaper
                        {
                            if state.wallpaper_seed != seed_rgb {
                                tracing::info!(?seed_rgb, "Color adaptativo del fondo actualizado");
                            }
                            state.wallpaper_seed = seed_rgb;
                            state.update_tint_target();
                            state.request_redraw();
                        }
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
                    SystemEvent::LauncherEntryUpdate { app_id, patch } => {
                        let key = normalize_id(&app_id);
                        if key.is_empty() || patch.is_empty() {
                            return;
                        }
                        let entry = state.launcher_entries.entry(key.clone()).or_default();
                        let changed = entry.apply(patch);
                        if entry.is_prunable() {
                            state.launcher_entries.remove(&key);
                        }
                        if changed {
                            state.sync_dock_state();
                        }
                    }
                    SystemEvent::ConfigReloaded(new_config) => {
                        tracing::info!("config.toml recargado en caliente");
                        let monitor_changed = state.config.monitor != new_config.monitor;
                        let was_wallpaper = state.config.glass_theme == GlassTheme::Wallpaper;
                        state.pinned_apps = state.catalog.resolve_pinned(&new_config.pinned_apps);
                        state
                            .window_tracker
                            .set_filter_current_desktop(new_config.current_desktop_only);
                        state
                            .window_tracker
                            .set_filter_current_activity(new_config.current_activity_only);
                        state.config = new_config;
                        if state.config.glass_theme == GlassTheme::Wallpaper {
                            if !was_wallpaper {
                                state.refresh_wallpaper_color();
                            }
                        } else if was_wallpaper {
                            wallpaper_worker::cancel_pending();
                            state.wallpaper_seed = None;
                        }
                        state.update_tint_target();
                        if let Some(ref mut fs) = state.fan_stack {
                            fs.dirty = true;
                        }
                        if let Some(ref mut wp) = state.window_preview {
                            wp.dirty = true;
                        }
                        if !state.config.show_media_previews {
                            state.clear_media_preview();
                        } else if let Some(ref mut mp) = state.media_preview {
                            mp.dirty = true;
                        }
                        if let Some(renderer) = state.renderer.as_mut() {
                            renderer.set_text_styles(state.config.tooltip_text, state.config.stack_text);
                        }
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
                    SystemEvent::IconThemeChanged => {
                        tracing::info!("Tema de iconos modificado en kdeglobals; recargando catálogo y texturas");
                        state.catalog.reload();
                        state.pinned_apps = state.catalog.resolve_pinned(&state.config.pinned_apps);
                        if let Some(renderer) = state.renderer.as_mut() {
                            renderer.clear_icon_cache();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_entry_partial_updates_preserve_badges_and_progress() {
        let mut st = LauncherEntryState::default();

        // Badge numérico clásico sin count-visible explícito
        assert!(st.apply(LauncherEntryPatch {
            count: Some(5),
            ..Default::default()
        }));
        assert_eq!(st.effective_count(), 5);
        assert_eq!(st.effective_progress(), None);

        // Parche solo de progreso no debe borrar el badge numérico
        assert!(st.apply(LauncherEntryPatch {
            progress: Some(0.42),
            progress_visible: Some(true),
            ..Default::default()
        }));
        assert_eq!(st.effective_count(), 5);
        assert_eq!(st.effective_progress(), Some(0.42));

        // Actualización sucesiva solo de progress mantiene progress-visible activo
        assert!(st.apply(LauncherEntryPatch {
            progress: Some(0.75),
            ..Default::default()
        }));
        assert_eq!(st.effective_count(), 5);
        assert_eq!(st.effective_progress(), Some(0.75));

        // Ocultar barra de progreso preserva el badge
        assert!(st.apply(LauncherEntryPatch {
            progress_visible: Some(false),
            ..Default::default()
        }));
        assert_eq!(st.effective_count(), 5);
        assert_eq!(st.effective_progress(), None);
        assert!(!st.is_prunable());

        // Limpiar badge deja la entrada lista para poda
        assert!(st.apply(LauncherEntryPatch {
            count_visible: Some(false),
            ..Default::default()
        }));
        assert_eq!(st.effective_count(), 0);
        assert!(st.is_prunable());
    }

    #[test]
    fn launcher_entry_deduplicates_subpixel_progress_without_drift() {
        let mut st = LauncherEntryState::default();
        assert!(st.apply(LauncherEntryPatch {
            progress: Some(0.100),
            progress_visible: Some(true),
            ..Default::default()
        }));
        // Incremento sub-píxel (< 0.002) se ignora sin disparar redibujo
        assert!(!st.apply(LauncherEntryPatch {
            progress: Some(0.101),
            ..Default::default()
        }));
        assert_eq!(st.effective_progress(), Some(0.100));

        // Al acumular >= 0.002 respecto al último valor confirmado, sí actualiza
        assert!(st.apply(LauncherEntryPatch {
            progress: Some(0.102),
            ..Default::default()
        }));
        assert_eq!(st.effective_progress(), Some(0.102));

        // Los extremos exactos 0.0 y 1.0 siempre se confirman
        assert!(st.apply(LauncherEntryPatch {
            progress: Some(0.999),
            ..Default::default()
        }));
        assert!(st.apply(LauncherEntryPatch {
            progress: Some(1.0),
            ..Default::default()
        }));
        assert_eq!(st.effective_progress(), Some(1.0));
    }

    #[test]
    fn launcher_entry_clears_orphaned_progress_on_window_close_and_allows_background_resume() {
        let mut st = LauncherEntryState::default();
        st.apply(LauncherEntryPatch {
            count: Some(2),
            progress: Some(0.55),
            progress_visible: Some(true),
            ..Default::default()
        });

        // Mientras la app tiene ventanas abiertas, se registra presencia y la barra sigue visible
        assert!(!st.sync_window_presence(true));
        assert_eq!(st.effective_progress(), Some(0.55));

        // Al cerrar todas las ventanas (>0 -> 0), se limpia progress_visible pero se preserva el badge
        assert!(st.sync_window_presence(false));
        assert_eq!(st.effective_progress(), None);
        assert_eq!(st.effective_count(), 2);

        // Si un trabajo en segundo plano vuelve a emitir progress-visible: true sin ventanas, reaparece
        assert!(st.apply(LauncherEntryPatch {
            progress: Some(0.80),
            progress_visible: Some(true),
            ..Default::default()
        }));
        assert!(!st.sync_window_presence(false));
        assert_eq!(st.effective_progress(), Some(0.80));
    }

    #[test]
    fn launcher_entry_preserves_two_step_progress_initialization() {
        let mut st = LauncherEntryState::default();
        // Paso 1: llega progress sin progress-visible (no se muestra ni se poda)
        assert!(!st.apply(LauncherEntryPatch {
            progress: Some(0.35),
            ..Default::default()
        }));
        assert_eq!(st.effective_progress(), None);
        assert!(!st.is_prunable());

        // Paso 2: llega progress-visible: true y muestra el valor pre-cargado
        assert!(st.apply(LauncherEntryPatch {
            progress_visible: Some(true),
            ..Default::default()
        }));
        assert_eq!(st.effective_progress(), Some(0.35));
    }
}
