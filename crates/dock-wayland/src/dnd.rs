use std::time::{Duration, Instant};

use dock_core::desktop::DockEntryKind;
use smithay_client_toolkit::{
    data_device_manager::{
        data_device::DataDeviceHandler,
        data_offer::{DataOfferHandler, DragOffer},
        data_source::DataSourceHandler,
        WritePipe,
    },
    delegate_data_device,
    shell::WaylandSurface,
};
use wayland_client::{
    protocol::{wl_data_device, wl_data_device_manager::DndAction, wl_data_source, wl_surface},
    Connection, QueueHandle,
};

use crate::{DockApp, SystemEvent};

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

#[cfg(test)]
mod tests {
    use super::parse_uri_list;

    #[test]
    fn decodes_percent_encoded_spaces_and_utf8() {
        let raw = "file:///home/user/Mis%20Documentos/ni%C3%B1o%20%C3%A1rbol.txt\r\n";
        assert_eq!(
            parse_uri_list(raw),
            vec!["/home/user/Mis Documentos/niño árbol.txt".to_string()]
        );
    }

    #[test]
    fn strips_localhost_prefix_from_file_uris() {
        let raw = "file://localhost/tmp/archivo%20prueba.pdf\n";
        assert_eq!(parse_uri_list(raw), vec!["/tmp/archivo prueba.pdf".to_string()]);
    }

    #[test]
    fn ignores_comments_and_blank_lines() {
        let raw = "# comentario\n\n   \nfile:///tmp/a.txt\n# otro\nfile:///tmp/b.txt\n";
        assert_eq!(
            parse_uri_list(raw),
            vec!["/tmp/a.txt".to_string(), "/tmp/b.txt".to_string()]
        );
    }

    #[test]
    fn preserves_non_file_schemes_like_applications() {
        let raw = "applications:org.kde.dolphin.desktop\n";
        assert_eq!(
            parse_uri_list(raw),
            vec!["applications:org.kde.dolphin.desktop".to_string()]
        );
    }
}
