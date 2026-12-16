use std::time::Duration;

use dock_core::desktop::{empty_trash, normalize_id, open_trash, DesktopApp, DockEntryKind};
use dock_core::menu::ContextMenuAction;

use crate::DockApp;

impl DockApp {
    pub(super) fn execute_menu_action(&mut self, action: ContextMenuAction) {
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
                        .as_deref().map_or_else(|| std::ffi::OsStr::new("neonpear-dock-settings"), std::path::Path::as_os_str);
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
                    if status.is_ok_and(|s| s.success()) && drive_path != "/" {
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
}
