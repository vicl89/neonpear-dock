use crate::desktop::{DesktopApp, DockEntry, DockEntryKind, DockSection};

pub const MENU_MIN_WIDTH: f32 = 178.0;
pub const MENU_MAX_WIDTH: f32 = 250.0;
pub const MENU_PAD_X: f32 = 6.0;
pub const MENU_PAD_Y: f32 = 6.0;
pub const MENU_ITEM_HEIGHT: f32 = 30.0;
pub const MENU_SEPARATOR_HEIGHT: f32 = 9.0;
pub const MENU_ARROW_HEIGHT: f32 = 6.0;
pub const MENU_GAP: f32 = 8.0;

#[derive(Debug, Clone)]
pub struct OpenWindowItem {
    pub id: u64,
    pub title: String,
    pub active: bool,
}

fn truncate_title(title: &str, max_chars: usize) -> String {
    let trimmed = title.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

#[derive(Debug, Clone)]
pub enum ContextMenuAction {
    LaunchApp(DesktopApp),
    ActivateWindow(u64),
    OpenSettings,
    RunDesktopAction {
        app_id: String,
        label: String,
        exec: String,
    },
    PinApp(DesktopApp),
    UnpinApp(String),
    RemoveRecent(String),
    CloseApp(DesktopApp),
    ForceQuitApp(DesktopApp),
    OpenTrash,
    EmptyTrash,
    OpenDrive(String),
    EjectDrive { block_path: String, drive_path: String },
    OpenPath(String),
    UnpinFolder(String),
    SetFolderViewMode {
        path: String,
        mode: crate::FolderViewMode,
    },
    SetFolderSortOrder {
        path: String,
        sort: crate::FolderSortOrder,
    },
    SetMonitor(Option<String>),
    ToggleAutoHide,
    ToggleMagnification,
    ToggleRecentApps,
    ToggleActiveAppsOnly,
    ToggleLaunchpad,
    OpenLaunchpad,
    AddSpacer,
    RemoveSpacer(String),
    QuitDock,
}

#[derive(Debug, Clone)]
pub struct ContextMenuItem {
    pub label: String,
    pub enabled: bool,
    pub destructive: bool,
    pub separator_before: bool,
    pub action: ContextMenuAction,
}

#[derive(Debug, Clone)]
pub struct MenuLayout {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// Alto total incluyendo la flecha inferior.
    pub height: f32,
    /// Alto únicamente de la caja redondeada (sin la flecha).
    pub box_height: f32,
    /// Posición X en coordenadas lógicas donde apunta la flecha inferior.
    pub arrow_x: f32,
    pub position: crate::DockPosition,
    pub items: Vec<ContextMenuItem>,
    /// Rectángulo `[x, y, w, h]` de cada ítem en coordenadas lógicas del lienzo.
    pub item_rects: Vec<[f32; 4]>,
    pub hovered_item: Option<usize>,
    pub opacity: f32,
    /// Coordenada Y superior del icono origen para mantener la región de entrada continua.
    pub anchor_y: f32,
}

/// Construye las opciones del menú contextual según el tipo de entrada y si tiene ventanas abiertas.
pub fn build_menu_items(
    entry: &DockEntry,
    is_running: bool,
    open_windows: &[OpenWindowItem],
) -> Vec<ContextMenuItem> {
    build_menu_items_localized(entry, is_running, open_windows, crate::Language::Auto, crate::FolderViewMode::Auto, crate::FolderSortOrder::DateModified)
}

pub fn build_menu_items_localized(
    entry: &DockEntry,
    is_running: bool,
    open_windows: &[OpenWindowItem],
    language: crate::Language,
    folder_view_mode: crate::FolderViewMode,
    folder_sort_order: crate::FolderSortOrder,
) -> Vec<ContextMenuItem> {
    let t = crate::i18n::menu_strings(language);
    let mut items = Vec::new();

    match &entry.kind {
        DockEntryKind::App(app) => {
            if !open_windows.is_empty() {
                for win in open_windows {
                    let base = if win.title.trim().is_empty() {
                        app.name.as_str()
                    } else {
                        win.title.as_str()
                    };
                    let title = truncate_title(base, 32);
                    let label = if win.active {
                        format!("• {title}")
                    } else {
                        title
                    };
                    items.push(ContextMenuItem {
                        label,
                        enabled: true,
                        destructive: false,
                        separator_before: false,
                        action: ContextMenuAction::ActivateWindow(win.id),
                    });
                }
            }

            let can_launch = !app.exec.trim().is_empty();

            if can_launch {
                items.push(ContextMenuItem {
                    label: if is_running {
                        t.new_window.to_string()
                    } else {
                        t.open.to_string()
                    },
                    enabled: true,
                    destructive: false,
                    separator_before: !items.is_empty(),
                    action: ContextMenuAction::LaunchApp(app.clone()),
                });
            }

            if !app.actions.is_empty() {
                for (i, act) in app.actions.iter().enumerate() {
                    items.push(ContextMenuItem {
                        label: act.name.clone(),
                        enabled: true,
                        destructive: false,
                        separator_before: i == 0 && !items.is_empty(),
                        action: ContextMenuAction::RunDesktopAction {
                            app_id: app.id.clone(),
                            label: format!("{} - {}", app.name, act.name),
                            exec: act.exec.clone(),
                        },
                    });
                }
            }

            let sep_before_pin = !app.actions.is_empty();
            match entry.section {
                DockSection::Pinned => {
                    items.push(ContextMenuItem {
                        label: t.unpin.to_string(),
                        enabled: true,
                        destructive: false,
                        separator_before: sep_before_pin,
                        action: ContextMenuAction::UnpinApp(app.id.clone()),
                    });
                }
                DockSection::Dynamic => {
                    if can_launch {
                        items.push(ContextMenuItem {
                            label: t.pin.to_string(),
                            enabled: true,
                            destructive: false,
                            separator_before: sep_before_pin,
                            action: ContextMenuAction::PinApp(app.clone()),
                        });
                    }
                    if !is_running {
                        items.push(ContextMenuItem {
                            label: t.remove_recent.to_string(),
                            enabled: true,
                            destructive: false,
                            separator_before: false,
                            action: ContextMenuAction::RemoveRecent(app.id.clone()),
                        });
                    }
                }
                DockSection::Utility => {}
            }

            if is_running {
                items.push(ContextMenuItem {
                    label: t.close.to_string(),
                    enabled: true,
                    destructive: true,
                    separator_before: !items.is_empty(),
                    action: ContextMenuAction::CloseApp(app.clone()),
                });
                items.push(ContextMenuItem {
                    label: t.force_quit.to_string(),
                    enabled: true,
                    destructive: true,
                    separator_before: false,
                    action: ContextMenuAction::ForceQuitApp(app.clone()),
                });
            }
        }
        DockEntryKind::Spacer { id } => {
            items.push(ContextMenuItem {
                label: t.remove_spacer.to_string(),
                enabled: true,
                destructive: true,
                separator_before: false,
                action: ContextMenuAction::RemoveSpacer(id.clone()),
            });
        }
        DockEntryKind::Launchpad => {
            items.push(ContextMenuItem {
                label: t.open_launcher.to_string(),
                enabled: true,
                destructive: false,
                separator_before: false,
                action: ContextMenuAction::OpenLaunchpad,
            });
            items.push(ContextMenuItem {
                label: t.hide_launchpad.to_string(),
                enabled: true,
                destructive: false,
                separator_before: true,
                action: ContextMenuAction::ToggleLaunchpad,
            });
        }
        DockEntryKind::Trash { full } => {
            items.push(ContextMenuItem {
                label: t.open_trash.to_string(),
                enabled: true,
                destructive: false,
                separator_before: false,
                action: ContextMenuAction::OpenTrash,
            });
            items.push(ContextMenuItem {
                label: t.empty_trash.to_string(),
                enabled: *full,
                destructive: true,
                separator_before: true,
                action: ContextMenuAction::EmptyTrash,
            });
        }
        DockEntryKind::MountedDrive(drive) => {
            items.push(ContextMenuItem {
                label: t.open_drive.to_string(),
                enabled: true,
                destructive: false,
                separator_before: false,
                action: ContextMenuAction::OpenDrive(drive.mount_point.clone()),
            });
            items.push(ContextMenuItem {
                label: t.eject_drive.to_string(),
                enabled: true,
                destructive: true,
                separator_before: true,
                action: ContextMenuAction::EjectDrive {
                    block_path: drive.block_path.clone(),
                    drive_path: drive.drive_path.clone(),
                },
            });
        }
        DockEntryKind::Folder { path } => {
            let modes = [
                (crate::FolderViewMode::Fan, t.view_fan),
                (crate::FolderViewMode::Grid, t.view_grid),
                (crate::FolderViewMode::List, t.view_list),
                (crate::FolderViewMode::Auto, t.view_auto),
            ];
            for (mode, label_text) in modes {
                let label = if folder_view_mode == mode {
                    format!("✓ {label_text}")
                } else {
                    format!("  {label_text}")
                };
                items.push(ContextMenuItem {
                    label,
                    enabled: true,
                    destructive: false,
                    separator_before: false,
                    action: ContextMenuAction::SetFolderViewMode {
                        path: path.clone(),
                        mode,
                    },
                });
            }
            let sorts = [
                (crate::FolderSortOrder::Name, t.sort_name),
                (crate::FolderSortOrder::DateModified, t.sort_date),
                (crate::FolderSortOrder::Type, t.sort_type),
            ];
            for (i, (sort, label_text)) in sorts.into_iter().enumerate() {
                let label = if folder_sort_order == sort {
                    format!("✓ {label_text}")
                } else {
                    format!("  {label_text}")
                };
                items.push(ContextMenuItem {
                    label,
                    enabled: true,
                    destructive: false,
                    separator_before: i == 0,
                    action: ContextMenuAction::SetFolderSortOrder {
                        path: path.clone(),
                        sort,
                    },
                });
            }
            items.push(ContextMenuItem {
                label: t.open_drive.to_string(),
                enabled: true,
                destructive: false,
                separator_before: true,
                action: ContextMenuAction::OpenPath(path.clone()),
            });
            items.push(ContextMenuItem {
                label: t.unpin_folder.to_string(),
                enabled: true,
                destructive: true,
                separator_before: true,
                action: ContextMenuAction::UnpinFolder(path.clone()),
            });
        }
    }

    items.push(ContextMenuItem {
        label: t.dock_settings.to_string(),
        enabled: true,
        destructive: false,
        separator_before: !items.is_empty(),
        action: ContextMenuAction::OpenSettings,
    });

    items.push(ContextMenuItem {
        label: t.quit_dock.to_string(),
        enabled: true,
        destructive: true,
        separator_before: true,
        action: ContextMenuAction::QuitDock,
    });

    items
}

/// Calcula dimensiones `(ancho, alto_caja, alto_total)` del menú en píxeles lógicos.
pub fn measure_menu(items: &[ContextMenuItem]) -> (f32, f32, f32) {
    let max_chars = items
        .iter()
        .map(|it| it.label.chars().count())
        .max()
        .unwrap_or(10) as f32;
    let width = (max_chars * 7.8 + 38.0).clamp(MENU_MIN_WIDTH, MENU_MAX_WIDTH);

    let mut content_h = MENU_PAD_Y * 2.0;
    for (i, item) in items.iter().enumerate() {
        if i > 0 && item.separator_before {
            content_h += MENU_SEPARATOR_HEIGHT;
        }
        content_h += MENU_ITEM_HEIGHT;
    }

    let box_height = content_h.ceil();
    let total_height = box_height + MENU_ARROW_HEIGHT;
    (width.ceil(), box_height, total_height)
}

/// Calcula los rectángulos lógicos de cada ítem dentro de un menú situado en `(x, y)`.
pub fn layout_item_rects(x: f32, y: f32, width: f32, items: &[ContextMenuItem]) -> Vec<[f32; 4]> {
    let mut rects = Vec::with_capacity(items.len());
    let mut cy = y + MENU_PAD_Y;
    let item_w = (width - MENU_PAD_X * 2.0).max(40.0);

    for (i, item) in items.iter().enumerate() {
        if i > 0 && item.separator_before {
            cy += MENU_SEPARATOR_HEIGHT;
        }
        rects.push([x + MENU_PAD_X, cy, item_w, MENU_ITEM_HEIGHT]);
        cy += MENU_ITEM_HEIGHT;
    }

    rects
}


/// Construye el menú rápido del dock al hacer clic derecho sobre un separador o espacio vacío.
pub fn build_dock_quick_menu(config: &crate::DockConfig) -> Vec<ContextMenuItem> {
    build_dock_quick_menu_with_monitors(config, &[])
}

pub fn build_dock_quick_menu_with_monitors(
    config: &crate::DockConfig,
    monitors: &[String],
) -> Vec<ContextMenuItem> {
    let t = crate::i18n::menu_strings(config.language);
    let auto_hide_on = config.hide_mode != crate::HideMode::None;
    let mut items = vec![
        ContextMenuItem {
            label: if auto_hide_on {
                t.disable_autohide.to_string()
            } else {
                t.enable_autohide.to_string()
            },
            enabled: true,
            destructive: false,
            separator_before: false,
            action: ContextMenuAction::ToggleAutoHide,
        },
        ContextMenuItem {
            label: if config.magnification_enabled {
                t.disable_magnification.to_string()
            } else {
                t.enable_magnification.to_string()
            },
            enabled: true,
            destructive: false,
            separator_before: false,
            action: ContextMenuAction::ToggleMagnification,
        },
        ContextMenuItem {
            label: if config.show_recent_apps {
                t.hide_recent_apps.to_string()
            } else {
                t.show_recent_apps.to_string()
            },
            enabled: true,
            destructive: false,
            separator_before: false,
            action: ContextMenuAction::ToggleRecentApps,
        },
        ContextMenuItem {
            label: if config.active_apps_only {
                t.show_all_apps.to_string()
            } else {
                t.active_apps_only.to_string()
            },
            enabled: true,
            destructive: false,
            separator_before: false,
            action: ContextMenuAction::ToggleActiveAppsOnly,
        },
        ContextMenuItem {
            label: if config.show_launchpad {
                t.hide_launchpad.to_string()
            } else {
                t.show_launchpad.to_string()
            },
            enabled: true,
            destructive: false,
            separator_before: false,
            action: ContextMenuAction::ToggleLaunchpad,
        },
        ContextMenuItem {
            label: t.add_spacer.to_string(),
            enabled: true,
            destructive: false,
            separator_before: true,
            action: ContextMenuAction::AddSpacer,
        },
        ContextMenuItem {
            label: t.dock_settings.to_string(),
            enabled: true,
            destructive: false,
            separator_before: true,
            action: ContextMenuAction::OpenSettings,
        },
        ContextMenuItem {
            label: t.quit_dock.to_string(),
            enabled: true,
            destructive: true,
            separator_before: true,
            action: ContextMenuAction::QuitDock,
        },
    ];
    if monitors.len() > 1 {
        let is_follow = config
            .monitor
            .as_deref()
            .map(|m| m.trim().is_empty())
            .unwrap_or(true);
        items.push(ContextMenuItem {
            label: if is_follow {
                format!("✓ {}", t.monitor_follow_cursor)
            } else {
                format!("  {}", t.monitor_follow_cursor)
            },
            enabled: true,
            destructive: false,
            separator_before: true,
            action: ContextMenuAction::SetMonitor(None),
        });
        for mon in monitors {
            let selected = config
                .monitor
                .as_deref()
                .map(|m| m.eq_ignore_ascii_case(mon))
                .unwrap_or(false);
            items.push(ContextMenuItem {
                label: if selected {
                    format!("✓ {mon}")
                } else {
                    format!("  {mon}")
                },
                enabled: true,
                destructive: false,
                separator_before: false,
                action: ContextMenuAction::SetMonitor(Some(mon.clone())),
            });
        }
    }
    items
}


/// Construye el menú desplegable (Stack) con los 12 archivos/carpetas más recientes.
pub fn build_folder_stack_menu(
    folder_path: &str,
    language: crate::Language,
) -> Vec<ContextMenuItem> {
    let t = crate::i18n::menu_strings(language);
    let mut items = Vec::new();
    let mut entries: Vec<(std::time::SystemTime, String, String, bool)> = Vec::new();

    if let Ok(rd) = std::fs::read_dir(folder_path) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let meta = entry.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let modified = meta
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            let full_path = entry.path().to_string_lossy().to_string();
            entries.push((modified, name, full_path, is_dir));
        }
    }

    entries.sort_by_key(|a| std::cmp::Reverse(a.0));
    entries.truncate(12);

    if entries.is_empty() {
        items.push(ContextMenuItem {
            label: t.empty_folder.to_string(),
            enabled: false,
            destructive: false,
            separator_before: false,
            action: ContextMenuAction::OpenPath(folder_path.to_string()),
        });
    } else {
        for (_, name, full_path, is_dir) in entries {
            let display = if is_dir {
                format!("{}/", name)
            } else {
                name
            };
            items.push(ContextMenuItem {
                label: display,
                enabled: true,
                destructive: false,
                separator_before: false,
                action: ContextMenuAction::OpenPath(full_path),
            });
        }
    }

    items.push(ContextMenuItem {
        label: t.open_drive.to_string(),
        enabled: true,
        destructive: false,
        separator_before: true,
        action: ContextMenuAction::OpenPath(folder_path.to_string()),
    });

    items
}
