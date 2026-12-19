fn autostart_desktop_path() -> Option<std::path::PathBuf> {
    let home = std::env::var("HOME").ok()?;
    if home.is_empty() {
        return None;
    }
    Some(
        std::path::PathBuf::from(home)
            .join(".config")
            .join("autostart")
            .join("neonpear-dock.desktop"),
    )
}

pub(crate) fn is_autostart_enabled() -> bool {
    autostart_desktop_path()
        .is_some_and(|path| path.exists())
}

fn resolve_dock_binary_path() -> String {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("neonpear-dock");
            if sibling.exists() {
                return sibling.to_string_lossy().into_owned();
            }
        }
    }
    for candidate in ["/usr/local/bin/neonpear-dock", "/usr/bin/neonpear-dock"] {
        if std::path::Path::new(candidate).exists() {
            return candidate.to_string();
        }
    }
    std::env::current_exe().map_or_else(|_| "neonpear-dock".to_string(), |e| e.to_string_lossy().into_owned())
}

pub(crate) fn sync_autostart_file(enabled: bool) {
    let Some(path) = autostart_desktop_path() else {
        return;
    };
    if enabled {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let exec_path = resolve_dock_binary_path();
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=NeonPear Dock\nComment=Wayland Dock for KDE Plasma\nExec={}\nIcon=neonpear-dock\nTerminal=false\nX-KDE-autostart-after=panel\n",
            exec_path
        );
        let _ = std::fs::write(&path, entry);
    } else if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
}

pub(crate) fn detect_connected_monitors() -> &'static [String] {
    static MONITORS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    MONITORS.get_or_init(|| {
    let mut monitors = Vec::new();
    // 1) Intentar vía kscreen-doctor (KDE Plasma Wayland)
    if let Ok(out) = std::process::Command::new("kscreen-doctor").arg("-o").output() {
        if out.status.success() {
            let raw = String::from_utf8_lossy(&out.stdout);
            // Quitar códigos ANSI
            let mut clean = String::with_capacity(raw.len());
            let mut chars = raw.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\x1b' && chars.peek() == Some(&'[') {
                    chars.next();
                    for nc in chars.by_ref() {
                        if nc.is_ascii_alphabetic() {
                            break;
                        }
                    }
                } else {
                    clean.push(c);
                }
            }
            for line in clean.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("Output:") {
                    let parts: Vec<&str> = rest.split_whitespace().collect();
                    if parts.len() >= 2 {
                        let name = parts[1].to_string();
                        if !monitors.contains(&name) {
                            monitors.push(name);
                        }
                    }
                }
            }
        }
    }
    // 2) Respaldo genérico vía /sys/class/drm
    if monitors.is_empty() {
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                let Some(rest) = fname.split_once('-').map(|(_, r)| r) else {
                    continue;
                };
                if let Ok(status) = std::fs::read_to_string(entry.path().join("status")) {
                    if status.trim() == "connected" {
                        let name = rest.to_string();
                        if !monitors.contains(&name) {
                            monitors.push(name);
                        }
                    }
                }
            }
        }
    }
    monitors.sort();
    monitors
    })
}
