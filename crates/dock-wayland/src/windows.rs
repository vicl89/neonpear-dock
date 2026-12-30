use std::collections::{HashMap, HashSet};

use dock_core::desktop::{normalize_id, DesktopApp, DockEntry};
use wayland_client::{
    backend::ObjectId,
    globals::GlobalList,
    protocol::wl_surface::WlSurface,
    Dispatch, Proxy, QueueHandle,
};
use wayland_protocols_plasma::plasma_virtual_desktop::client::{
    org_kde_plasma_virtual_desktop::{Event as VdEvent, OrgKdePlasmaVirtualDesktop},
    org_kde_plasma_virtual_desktop_management::{
        Event as VdManagerEvent, OrgKdePlasmaVirtualDesktopManagement,
    },
};
use wayland_protocols_plasma::plasma_window_management::client::{
    org_kde_plasma_window::{Event as WindowEvent, OrgKdePlasmaWindow},
    org_kde_plasma_window_management::{Event as ManagerEvent, OrgKdePlasmaWindowManagement},
};

const STATE_ACTIVE: u32 = 0x1;
const STATE_MINIMIZED: u32 = 0x2;
const STATE_MAXIMIZED: u32 = 0x4;
const STATE_FULLSCREEN: u32 = 0x8;
const STATE_ON_ALL_DESKTOPS: u32 = 0x40;
const STATE_DEMANDS_ATTENTION: u32 = 0x80;
const STATE_SKIP_TASKBAR: u32 = 0x1000;

struct TrackedWindow {
    pid: Option<u32>,
    handle: OrgKdePlasmaWindow,
    uuid: String,
    app_id: String,
    title: String,
    state: u32,
    geometry: Option<(i32, i32, i32, i32)>,
    order: u64,
    last_min_geom: Option<(u32, u32, u32, u32)>,
    virtual_desktops: HashSet<String>,
}

impl TrackedWindow {
    fn is_active(&self) -> bool {
        (self.state & STATE_ACTIVE) != 0
    }

    fn is_minimized(&self) -> bool {
        (self.state & STATE_MINIMIZED) != 0
    }

    fn is_maximized(&self) -> bool {
        (self.state & STATE_MAXIMIZED) != 0
    }

    fn is_fullscreen(&self) -> bool {
        (self.state & STATE_FULLSCREEN) != 0
    }

    fn demands_attention(&self) -> bool {
        (self.state & STATE_DEMANDS_ATTENTION) != 0
    }

    fn on_all_desktops(&self) -> bool {
        (self.state & STATE_ON_ALL_DESKTOPS) != 0
    }

    fn skip_taskbar(&self) -> bool {
        (self.state & STATE_SKIP_TASKBAR) != 0
    }
}

pub struct WindowTracker {
    _manager: Option<OrgKdePlasmaWindowManagement>,
    _vd_manager: Option<OrgKdePlasmaVirtualDesktopManagement>,
    desktop_handles: HashMap<String, OrgKdePlasmaVirtualDesktop>,
    desktop_ids: HashMap<ObjectId, String>,
    active_desktops: HashSet<String>,
    filter_current_desktop: bool,
    windows: HashMap<ObjectId, TrackedWindow>,
    next_order: u64,
}

impl WindowTracker {
    pub fn bind<D>(globals: &GlobalList, qh: &QueueHandle<D>, filter_current_desktop: bool) -> Self
    where
        D: Dispatch<OrgKdePlasmaWindowManagement, ()>
            + Dispatch<OrgKdePlasmaVirtualDesktopManagement, ()>
            + 'static,
    {
        let max_ver = OrgKdePlasmaWindowManagement::interface().version;
        let manager = match globals.bind::<OrgKdePlasmaWindowManagement, _, _>(qh, 1..=max_ver, ()) {
            Ok(mgr) => {
                tracing::info!(
                    version = mgr.version(),
                    "Protocolo org_kde_plasma_window_management activo"
                );
                Some(mgr)
            }
            Err(_) => {
                tracing::warn!(
                    "org_kde_plasma_window_management no autorizado o no disponible; los puntos indicadores y el ocultamiento inteligente requieren lanzar neonpear-dock mediante su archivo .desktop autorizado"
                );
                None
            }
        };

        let vd_max_ver = OrgKdePlasmaVirtualDesktopManagement::interface().version;
        let vd_manager = match globals.bind::<OrgKdePlasmaVirtualDesktopManagement, _, _>(
            qh,
            1..=vd_max_ver,
            (),
        ) {
            Ok(mgr) => {
                tracing::info!(
                    version = mgr.version(),
                    "Protocolo org_kde_plasma_virtual_desktop_management activo"
                );
                Some(mgr)
            }
            Err(_) => {
                tracing::debug!(
                    "org_kde_plasma_virtual_desktop_management no disponible; el filtrado por escritorio virtual quedará inactivo"
                );
                None
            }
        };

        Self {
            _manager: manager,
            _vd_manager: vd_manager,
            desktop_handles: HashMap::new(),
            desktop_ids: HashMap::new(),
            active_desktops: HashSet::new(),
            filter_current_desktop,
            windows: HashMap::new(),
            next_order: 0,
        }
    }


    pub fn set_filter_current_desktop(&mut self, enabled: bool) -> bool {
        if self.filter_current_desktop != enabled {
            self.filter_current_desktop = enabled;
            return true;
        }
        false
    }

    pub fn handle_vd_manager_event<D>(
        &mut self,
        manager: &OrgKdePlasmaVirtualDesktopManagement,
        event: VdManagerEvent,
        qh: &QueueHandle<D>,
    ) -> bool
    where
        D: Dispatch<OrgKdePlasmaVirtualDesktop, ()> + 'static,
    {
        match event {
            VdManagerEvent::DesktopCreated { desktop_id, .. } => {
                let handle = manager.get_virtual_desktop(desktop_id.clone(), qh, ());
                self.desktop_ids.insert(handle.id(), desktop_id.clone());
                self.desktop_handles.insert(desktop_id, handle);
                false
            }
            VdManagerEvent::DesktopRemoved { desktop_id } => {
                if let Some(handle) = self.desktop_handles.remove(&desktop_id) {
                    self.desktop_ids.remove(&handle.id());
                }
                self.active_desktops.remove(&desktop_id)
            }
            _ => false,
        }
    }

    pub fn handle_vd_event(
        &mut self,
        desktop: &OrgKdePlasmaVirtualDesktop,
        event: VdEvent,
    ) -> bool {
        let obj_id = desktop.id();
        match event {
            VdEvent::DesktopId { desktop_id } => {
                self.desktop_ids.insert(obj_id, desktop_id);
                false
            }
            VdEvent::Activated => {
                if let Some(id) = self.desktop_ids.get(&obj_id).cloned() {
                    return self.active_desktops.insert(id);
                }
                false
            }
            VdEvent::Deactivated => {
                if let Some(id) = self.desktop_ids.get(&obj_id).cloned() {
                    return self.active_desktops.remove(&id);
                }
                false
            }
            VdEvent::Removed => {
                if let Some(id) = self.desktop_ids.remove(&obj_id) {
                    self.desktop_handles.remove(&id);
                    return self.active_desktops.remove(&id);
                }
                false
            }
            _ => false,
        }
    }

    fn is_on_current_desktop(&self, win: &TrackedWindow) -> bool {
        if self.active_desktops.is_empty() || win.on_all_desktops() || win.virtual_desktops.is_empty() {
            return true;
        }
        win.virtual_desktops
            .iter()
            .any(|d| self.active_desktops.contains(d))
    }

    fn is_window_included(&self, win: &TrackedWindow) -> bool {
        if win.skip_taskbar() {
            return false;
        }
        if self.filter_current_desktop && !self.is_on_current_desktop(win) {
            return false;
        }
        true
    }

    /// Procesa eventos del gestor de ventanas de KWin y solicita el handle de cada ventana nueva.
    pub fn handle_manager_event<D>(
        &mut self,
        manager: &OrgKdePlasmaWindowManagement,
        event: ManagerEvent,
        qh: &QueueHandle<D>,
    ) where
        D: Dispatch<OrgKdePlasmaWindow, ()> + 'static,
    {
        match event {
            ManagerEvent::WindowWithUuid { uuid, .. } => {
                let win = manager.get_window_by_uuid(uuid.clone(), qh, ());
                self.register_window(win, uuid);
            }
            ManagerEvent::Window { id } if manager.version() < 13 => {
                let win = manager.get_window(id, qh, ());
                self.register_window(win, String::new());
            }
            _ => {}
        }
    }

    fn register_window(&mut self, handle: OrgKdePlasmaWindow, uuid: String) {
        let id = handle.id();
        let order = self.next_order;
        self.next_order += 1;

        self.windows.insert(
            id,
            TrackedWindow {
                pid: None,
                handle,
                uuid,
                app_id: String::new(),
                title: String::new(),
                state: 0,
                geometry: None,
                order,
                last_min_geom: None,
                virtual_desktops: HashSet::new(),
            },
        );
    }

    /// Actualiza metadatos y geometría de una ventana; devuelve `true` si cambió algún estado relevante.
    pub fn handle_window_event(
        &mut self,
        window: &OrgKdePlasmaWindow,
        event: WindowEvent,
    ) -> bool {
        let id = window.id();
        match event {
            WindowEvent::AppIdChanged { app_id } => {
                if let Some(entry) = self.windows.get_mut(&id) {
                    if entry.app_id != app_id {
                        entry.app_id = app_id;
                        return true;
                    }
                }
                false
            }
            WindowEvent::PidChanged { pid } => {
                if let Some(entry) = self.windows.get_mut(&id) {
                    entry.pid = (pid > 0).then_some(pid);
                }
                false
            }
            WindowEvent::TitleChanged { title } => {
                if let Some(entry) = self.windows.get_mut(&id) {
                    entry.title = title;
                }
                false
            }
            WindowEvent::StateChanged { flags } => {
                if let Some(entry) = self.windows.get_mut(&id) {
                    if entry.state != flags {
                        entry.state = flags;
                        return true;
                    }
                }
                false
            }
            WindowEvent::Geometry {
                x,
                y,
                width,
                height,
            } => {
                if let Some(entry) = self.windows.get_mut(&id) {
                    let next = Some((x, y, width as i32, height as i32));
                    if entry.geometry != next {
                        entry.geometry = next;
                        return true;
                    }
                }
                false
            }
            WindowEvent::VirtualDesktopEntered { id: desktop_id } => {
                if let Some(entry) = self.windows.get_mut(&id) {
                    if entry.virtual_desktops.insert(desktop_id) {
                        return true;
                    }
                }
                false
            }
            WindowEvent::VirtualDesktopLeft { is: desktop_id } => {
                if let Some(entry) = self.windows.get_mut(&id) {
                    if entry.virtual_desktops.remove(&desktop_id) {
                        return true;
                    }
                }
                false
            }
            WindowEvent::Unmapped => {
                if let Some(removed) = self.windows.remove(&id) {
                    if removed.handle.version() >= 4 {
                        removed.handle.destroy();
                    }
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Determina si alguna ventana visible (o solo la activa si `active_only = true`)
    /// invade el rectángulo `dock_rect` `(x, y, w, h)` en coordenadas globales de pantalla.
    pub fn is_dock_obstructed(
        &self,
        dock_rect: Option<(i32, i32, i32, i32)>,
        active_only: bool,
        own_namespace: &str,
    ) -> bool {
        let own_norm = normalize_id(own_namespace);

        for win in self.windows.values() {
            if win.skip_taskbar() || win.is_minimized() || !self.is_on_current_desktop(win) {
                continue;
            }
            if !own_norm.is_empty() && normalize_id(&win.app_id) == own_norm {
                continue;
            }
            if active_only && !win.is_active() {
                continue;
            }

            if win.is_fullscreen() {
                return true;
            }

            match (dock_rect, win.geometry) {
                (Some((dx, dy, dw, dh)), Some((wx, wy, ww, wh))) if ww > 0 && wh > 0 => {
                    let intersects =
                        wx < dx + dw && wx + ww > dx && wy < dy + dh && wy + wh > dy;
                    if intersects {
                        return true;
                    }
                }
                _ => {
                    // Respaldo si aún no conocemos la geometría exacta del monitor o de la ventana
                    if win.is_maximized() {
                        return true;
                    }
                }
            }
        }

        false
    }

    /// Devuelve `(app_id, title)` de todas las ventanas visibles en el orden en que se abrieron.
    pub fn open_window_descriptors(&self) -> Vec<(String, String)> {
        let mut list: Vec<&TrackedWindow> = self
            .windows
            .values()
            .filter(|w| self.is_window_included(w) && !w.app_id.trim().is_empty())
            .collect();
        list.sort_by_key(|w| w.order);
        list.into_iter()
            .map(|w| (w.app_id.clone(), w.title.clone()))
            .collect()
    }

    /// Devuelve un vector booleano indicando qué entradas del dock tienen ventanas abiertas.
    pub fn running_flags_for(&self, entries: &[DockEntry]) -> Vec<bool> {
        entries
            .iter()
            .map(|entry| {
                self.windows
                    .values()
                    .any(|w| self.is_window_included(w) && entry.matches_window_app_id(&w.app_id))
            })
            .collect()
    }

    /// Devuelve los `app_id` normalizados de todas las ventanas abiertas (en cualquier escritorio).
    pub fn all_open_app_ids(&self) -> HashSet<String> {
        self.windows
            .values()
            .filter(|w| !w.skip_taskbar() && !w.app_id.trim().is_empty())
            .map(|w| normalize_id(&w.app_id))
            .filter(|id| !id.is_empty())
            .collect()
    }

    /// Indica si existe al menos una ventana abierta (en cualquier escritorio) que coincida con `app`.
    pub fn has_any_window_for_app(&self, app: &DesktopApp) -> bool {
        self.windows
            .values()
            .any(|w| !w.skip_taskbar() && !w.app_id.trim().is_empty() && app.matches_app_id(&w.app_id))
    }


    /// Informa a KWin la posición exacta de cada ícono en el dock para que el efecto Genie
    /// minimice las ventanas hacia su ícono incluso desde el botón de la barra de título.
    pub fn sync_minimized_geometries(
        &mut self,
        surface: &WlSurface,
        entries: &[DockEntry],
        rects: &[(u32, u32, u32, u32)],
    ) {
        for win in self.windows.values_mut() {
            if win.skip_taskbar() {
                continue;
            }
            if let Some((_, &(x, y, w, h))) = entries
                .iter()
                .zip(rects.iter())
                .find(|(entry, _)| entry.matches_window_app_id(&win.app_id))
            {
                let geom = (x, y, w.max(1), h.max(1));
                if win.last_min_geom != Some(geom) {
                    win.handle.set_minimized_geometry(surface, geom.0, geom.1, geom.2, geom.3);
                    win.last_min_geom = Some(geom);
                }
            }
        }
    }

    /// Devuelve `true` para las entradas que tienen ventanas abiertas y todas están minimizadas.
    pub fn minimized_flags_for(&self, entries: &[DockEntry]) -> Vec<bool> {
        entries
            .iter()
            .map(|entry| {
                let mut has_any = false;
                for w in self.windows.values() {
                    if self.is_window_included(w) && entry.matches_window_app_id(&w.app_id) {
                        has_any = true;
                        if !w.is_minimized() {
                            return false;
                        }
                    }
                }
                has_any
            })
            .collect()
    }

    /// Devuelve `true` para las entradas con al menos una ventana solicitando atención.
    pub fn attention_flags_for(&self, entries: &[DockEntry]) -> Vec<bool> {
        entries
            .iter()
            .map(|entry| {
                self.windows.values().any(|w| {
                    self.is_window_included(w)
                        && w.demands_attention()
                        && entry.matches_window_app_id(&w.app_id)
                })
            })
            .collect()
    }

    /// Si la app tiene ventanas abiertas, enfoca/restaura una ventana inactiva o minimiza la activa.
    /// Devuelve `true` si manejó una ventana existente, o `false` si debe lanzarse una instancia nueva.
    pub fn toggle_or_activate(&self, app: &DesktopApp) -> bool {
        let matching: Vec<&TrackedWindow> = self
            .windows
            .values()
            .filter(|w| self.is_window_included(w) && app.matches_app_id(&w.app_id))
            .collect();

        if matching.is_empty() {
            return false;
        }

        // Prioridad 1: enfocar alguna ventana visible que no esté activa
        if let Some(win) = matching.iter().find(|w| !w.is_active() && !w.is_minimized()) {
            win.handle.set_state(STATE_ACTIVE | STATE_MINIMIZED, STATE_ACTIVE);
            tracing::debug!(app = %app.name, title = %win.title, "Ventana enfocada");
            return true;
        }

        // Prioridad 2: restaurar y enfocar una ventana minimizada
        if let Some(win) = matching.iter().find(|w| w.is_minimized()) {
            win.handle.set_state(STATE_ACTIVE | STATE_MINIMIZED, STATE_ACTIVE);
            tracing::debug!(app = %app.name, title = %win.title, "Ventana restaurada");
            return true;
        }

        // Prioridad 3: si ya está activa al frente, minimizarla
        if let Some(win) = matching.first() {
            win.handle.set_state(STATE_MINIMIZED, STATE_MINIMIZED);
            tracing::debug!(app = %app.name, title = %win.title, "Ventana minimizada");
            return true;
        }

        false
    }

    /// Cicla entre todas las ventanas abiertas de `app` (adelante o atrás) y enfoca la siguiente.
    pub fn cycle_windows(&self, app: &DesktopApp, forward: bool) -> bool {
        let mut matching: Vec<&TrackedWindow> = self
            .windows
            .values()
            .filter(|w| self.is_window_included(w) && app.matches_app_id(&w.app_id))
            .collect();

        if matching.is_empty() {
            return false;
        }
        matching.sort_by_key(|w| w.order);

        let next_idx = if matching.len() == 1 {
            0
        } else if let Some(cur) = matching.iter().position(|w| w.is_active()) {
            if forward {
                (cur + 1) % matching.len()
            } else {
                (cur + matching.len() - 1) % matching.len()
            }
        } else {
            0
        };

        let target = matching[next_idx];
        target
            .handle
            .set_state(STATE_ACTIVE | STATE_MINIMIZED, STATE_ACTIVE);
        tracing::debug!(app = %app.name, title = %target.title, forward, "Ventana ciclada por scroll");
        true
    }

    /// Solicita a KWin el cierre limpio de todas las ventanas pertenecientes a `app`.
    /// Devuelve las ventanas abiertas visibles de `app`, ordenadas por creación.
    pub fn open_windows_for_app(&self, app: &DesktopApp) -> Vec<dock_core::menu::OpenWindowItem> {
        let mut wins: Vec<&TrackedWindow> = self
            .windows
            .values()
            .filter(|w| self.is_window_included(w) && app.matches_app_id(&w.app_id))
            .collect();
        wins.sort_by_key(|w| w.order);
        wins.into_iter()
            .map(|w| dock_core::menu::OpenWindowItem {
                id: w.order,
                title: w.title.clone(),
                active: w.is_active(),
            })
            .collect()
    }

    /// Devuelve las ventanas abiertas de `app` con estado extendido para el popup de vista previa.
    pub fn preview_windows_for_app(
        &self,
        app: &DesktopApp,
    ) -> Vec<dock_core::preview::PreviewWindowItem> {
        let mut wins: Vec<&TrackedWindow> = self
            .windows
            .values()
            .filter(|w| self.is_window_included(w) && app.matches_app_id(&w.app_id))
            .collect();
        wins.sort_by_key(|w| w.order);
        wins.into_iter()
            .map(|w| dock_core::preview::PreviewWindowItem {
                id: w.order,
                uuid: w.uuid.clone(),
                title: w.title.clone(),
                active: w.is_active(),
                minimized: w.is_minimized(),
            })
            .collect()
    }

    /// Activa (y desminimiza si hace falta) una ventana específica por su `order`.
    pub fn activate_window_by_order(&self, order: u64) {
        if let Some(win) = self.windows.values().find(|w| w.order == order) {
            win.handle
                .set_state(STATE_ACTIVE | STATE_MINIMIZED, STATE_ACTIVE);
        }
    }

    /// Solicita el cierre limpio de una ventana específica por su `order`.
    pub fn close_window_by_order(&self, order: u64) {
        if let Some(win) = self.windows.values().find(|w| w.order == order) {
            win.handle.close();
        }
    }


    /// Envía SIGKILL a todos los procesos asociados a las ventanas abiertas de `app`.
    pub fn force_quit_app(&self, app: &DesktopApp) {
        let mut pids: Vec<u32> = self
            .windows
            .values()
            .filter(|w| self.is_window_included(w) && app.matches_app_id(&w.app_id))
            .filter_map(|w| w.pid)
            .collect();
        pids.sort_unstable();
        pids.dedup();

        if pids.is_empty() {
            tracing::warn!(app = %app.name, "Sin PID registrado para forzar salida; intentando cierre normal");
            self.close_app(app);
            return;
        }

        for pid in pids {
            match std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .status()
            {
                Ok(status) if status.success() => {
                    tracing::info!(app = %app.name, pid, "Proceso terminado con SIGKILL");
                }
                Ok(status) => {
                    tracing::warn!(app = %app.name, pid, ?status, "kill -9 devolvió estado no exitoso");
                }
                Err(err) => {
                    tracing::error!(app = %app.name, pid, "Error ejecutando kill -9: {err}");
                }
            }
        }
    }

    pub fn close_app(&self, app: &DesktopApp) {
        let mut closed = 0usize;
        for win in self.windows.values() {
            if !win.skip_taskbar() && app.matches_app_id(&win.app_id) {
                win.handle.close();
                closed += 1;
            }
        }
        tracing::info!(app = %app.name, count = closed, "Solicitud de cierre enviada");
    }

    /// Cierra la ventana activa de `app` (o la más reciente visible si ninguna tiene el foco).
    /// Devuelve `true` si se envió la solicitud de cierre a una ventana.
    pub fn close_active_window(&self, app: &DesktopApp) -> bool {
        let matching: Vec<&TrackedWindow> = self
            .windows
            .values()
            .filter(|w| self.is_window_included(w) && app.matches_app_id(&w.app_id))
            .collect();

        let candidates: Vec<WindowCandidate> = matching
            .iter()
            .map(|w| WindowCandidate {
                order: w.order,
                active: w.is_active(),
                minimized: w.is_minimized(),
            })
            .collect();

        let Some(target_order) = select_window_to_close(&candidates) else {
            return false;
        };

        if let Some(win) = matching.into_iter().find(|w| w.order == target_order) {
            win.handle.close();
            tracing::debug!(
                app = %app.name,
                title = %win.title,
                active = win.is_active(),
                "Solicitud de cierre enviada por clic central"
            );
            return true;
        }

        false
    }

    /// Minimiza todas las ventanas visibles (no minimizadas) de `app`.
    /// Devuelve cuántas ventanas recibieron la solicitud de minimización.
    pub fn minimize_all_windows(&self, app: &DesktopApp) -> usize {
        let matching: Vec<&TrackedWindow> = self
            .windows
            .values()
            .filter(|w| self.is_window_included(w) && app.matches_app_id(&w.app_id))
            .collect();

        let candidates: Vec<WindowCandidate> = matching
            .iter()
            .map(|w| WindowCandidate {
                order: w.order,
                active: w.is_active(),
                minimized: w.is_minimized(),
            })
            .collect();

        let orders = select_windows_to_minimize(&candidates);
        let mut minimized = 0usize;
        for order in orders {
            if let Some(win) = matching.iter().find(|w| w.order == order) {
                win.handle.set_state(STATE_MINIMIZED, STATE_MINIMIZED);
                minimized += 1;
            }
        }
        if minimized > 0 {
            tracing::debug!(
                app = %app.name,
                count = minimized,
                "Ventanas minimizadas por clic central"
            );
        }
        minimized
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WindowCandidate {
    order: u64,
    active: bool,
    minimized: bool,
}

/// Elige qué ventana cerrar con prioridad:
/// 1) ventana activa (`STATE_ACTIVE`),
/// 2) ventana visible no minimizada más reciente (`order` máximo),
/// 3) ventana minimizada más reciente (`order` máximo).
fn select_window_to_close(candidates: &[WindowCandidate]) -> Option<u64> {
    if let Some(win) = candidates
        .iter()
        .filter(|w| w.active)
        .max_by_key(|w| w.order)
    {
        return Some(win.order);
    }

    if let Some(win) = candidates
        .iter()
        .filter(|w| !w.minimized)
        .max_by_key(|w| w.order)
    {
        return Some(win.order);
    }

    candidates.iter().max_by_key(|w| w.order).map(|w| w.order)
}

/// Devuelve los `order` de las ventanas visibles (no minimizadas) para minimizar.
fn select_windows_to_minimize(candidates: &[WindowCandidate]) -> Vec<u64> {
    candidates
        .iter()
        .filter(|w| !w.minimized)
        .map(|w| w.order)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_window_to_close_prioritizes_active_window() {
        let candidates = [
            WindowCandidate {
                order: 1,
                active: true,
                minimized: false,
            },
            WindowCandidate {
                order: 5,
                active: false,
                minimized: false,
            },
        ];
        assert_eq!(select_window_to_close(&candidates), Some(1));
    }

    #[test]
    fn select_window_to_close_falls_back_to_latest_visible_window() {
        let candidates = [
            WindowCandidate {
                order: 2,
                active: false,
                minimized: false,
            },
            WindowCandidate {
                order: 7,
                active: false,
                minimized: true,
            },
            WindowCandidate {
                order: 4,
                active: false,
                minimized: false,
            },
        ];
        assert_eq!(select_window_to_close(&candidates), Some(4));
    }

    #[test]
    fn select_window_to_close_falls_back_to_latest_minimized_when_all_minimized() {
        let candidates = [
            WindowCandidate {
                order: 3,
                active: false,
                minimized: true,
            },
            WindowCandidate {
                order: 9,
                active: false,
                minimized: true,
            },
        ];
        assert_eq!(select_window_to_close(&candidates), Some(9));
        assert_eq!(select_window_to_close(&[]), None);
    }

    #[test]
    fn select_windows_to_minimize_skips_already_minimized() {
        let candidates = [
            WindowCandidate {
                order: 1,
                active: true,
                minimized: false,
            },
            WindowCandidate {
                order: 2,
                active: false,
                minimized: true,
            },
            WindowCandidate {
                order: 3,
                active: false,
                minimized: false,
            },
        ];
        assert_eq!(select_windows_to_minimize(&candidates), vec![1, 3]);
    }
}
