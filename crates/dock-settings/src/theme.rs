use eframe::egui;

fn read_kdeglobals() -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let kdeglobals = std::path::PathBuf::from(home)
        .join(".config")
        .join("kdeglobals");
    std::fs::read_to_string(kdeglobals).ok()
}

/// Devuelve `(patrón fontconfig, tamaño en puntos pt)` desde `~/.config/kdeglobals`.
fn detect_kde_font_info() -> (String, f32) {
    if let Some(content) = read_kdeglobals() {
        for line in content.lines() {
            if let Some(val) = line.strip_prefix("font=") {
                let parts: Vec<&str> = val.split(',').collect();
                let family = parts.first().map_or("", |s| s.trim());
                let size_pt = parts
                    .get(1)
                    .and_then(|s| s.trim().parse::<f32>().ok())
                    .filter(|&pt| (7.0..=24.0).contains(&pt))
                    .unwrap_or(10.0);
                if !family.is_empty() {
                    let style = parts.get(16).map_or("", |s| s.trim());
                    let pattern = if style.is_empty() {
                        family.to_string()
                    } else {
                        format!("{family}:style={style}")
                    };
                    return (pattern, size_pt);
                }
            }
        }
    }
    ("sans-serif".to_string(), 10.0)
}

fn resolve_font_path(pattern: &str) -> Option<String> {
    let output = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", pattern])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path.is_empty() { None } else { Some(path) }
}

pub(crate) fn configure_system_font(ctx: &egui::Context, language: dock_core::Language) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded_paths = std::collections::HashSet::new();
    let mut loaded_names = Vec::new();

    let (primary_pattern, size_pt) = detect_kde_font_info();
    let mut candidates = vec![("system_sans", primary_pattern.as_str())];
    match language {
        dock_core::Language::Ru => candidates.push(("fallback_cyrillic", "sans-serif:lang=ru")),
        dock_core::Language::Zh => candidates.push(("fallback_cjk_zh", "sans-serif:lang=zh")),
        dock_core::Language::Ja => candidates.push(("fallback_cjk_ja", "sans-serif:lang=ja")),
        dock_core::Language::Ko => candidates.push(("fallback_cjk_ko", "sans-serif:lang=ko")),
        _ => {}
    }

    for (name, pattern) in candidates {
        if let Some(path) = resolve_font_path(pattern) {
            if loaded_paths.insert(path.clone()) {
                if let Ok(bytes) = std::fs::read(&path) {
                    fonts
                        .font_data
                        .insert(name.to_owned(), egui::FontData::from_owned(bytes));
                    loaded_names.push(name.to_owned());
                }
            }
        }
    }

    if !loaded_names.is_empty() {
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            for (i, name) in loaded_names.into_iter().enumerate() {
                family.insert(i, name);
            }
        }
        ctx.set_fonts(fonts);
    }

    // Escala compacta inspirada en Kirigami (evita controles sobredimensionados)
    let base_px = (size_pt * 1.24).clamp(11.0, 16.0);
    ctx.style_mut(|style| {
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::proportional((base_px * 0.86).max(10.0)),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::proportional(base_px),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::proportional(base_px),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::monospace(base_px * 0.95),
        );
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::proportional(base_px * 1.22),
        );
        style.spacing.item_spacing = egui::vec2(8.0, 5.0);
        style.spacing.button_padding = egui::vec2(9.0, 4.0);
        style.spacing.interact_size.y = (base_px * 1.55).max(21.0);
    });
}

fn parse_rgb_csv(raw: &str) -> Option<egui::Color32> {
    let mut parts = raw.split(',').map(|s| s.trim().parse::<u8>().ok());
    let r = parts.next()??;
    let g = parts.next()??;
    let b = parts.next()??;
    Some(egui::Color32::from_rgb(r, g, b))
}

fn parse_kde_color(content: &str, section: &str, key: &str) -> Option<egui::Color32> {
    let header = format!("[{section}]");
    let mut in_section = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed == header;
            continue;
        }
        if in_section {
            if let Some(val) = trimmed.strip_prefix(&format!("{key}=")) {
                return parse_rgb_csv(val);
            }
        }
    }
    None
}

pub(crate) fn blend_color(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let mix = |x: u8, y: u8| ((x as f32) * (1.0 - t) + (y as f32) * t).round() as u8;
    egui::Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

pub(crate) fn is_color_dark(c: egui::Color32) -> bool {
    let lum = 0.2126 * (c.r() as f32) + 0.7152 * (c.g() as f32) + 0.0722 * (c.b() as f32);
    lum < 128.0
}

pub(crate) fn apply_kde_theme(ctx: &egui::Context) {
    let kde = read_kdeglobals();
    let window_bg = kde
        .as_deref()
        .and_then(|c| parse_kde_color(c, "Colors:Window", "BackgroundNormal"))
        .unwrap_or_else(|| egui::Color32::from_rgb(24, 24, 37));
    let view_bg = kde
        .as_deref()
        .and_then(|c| parse_kde_color(c, "Colors:View", "BackgroundNormal"))
        .unwrap_or_else(|| egui::Color32::from_rgb(30, 30, 46));
    let accent = kde
        .as_deref()
        .and_then(|c| parse_kde_color(c, "Colors:Selection", "BackgroundNormal"))
        .unwrap_or_else(|| egui::Color32::from_rgb(203, 166, 247));
    let dark = is_color_dark(window_bg);

    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    let fg = kde
        .as_deref()
        .and_then(|c| parse_kde_color(c, "Colors:Window", "ForegroundNormal"))
        .unwrap_or_else(|| {
            if dark {
                egui::Color32::from_rgb(205, 214, 244)
            } else {
                egui::Color32::from_rgb(35, 38, 41)
            }
        });
    let accent_fg = kde
        .as_deref()
        .and_then(|c| parse_kde_color(c, "Colors:Selection", "ForegroundNormal"))
        .unwrap_or_else(|| {
            if is_color_dark(accent) {
                egui::Color32::WHITE
            } else {
                egui::Color32::from_rgb(17, 17, 27)
            }
        });

    let control_bg = blend_color(view_bg, fg, if dark { 0.08 } else { 0.06 });
    let control_hover = blend_color(view_bg, fg, if dark { 0.15 } else { 0.12 });
    let border_col = blend_color(window_bg, fg, if dark { 0.16 } else { 0.18 });

    visuals.override_text_color = Some(fg);
    visuals.window_fill = window_bg;
    visuals.panel_fill = window_bg;
    visuals.faint_bg_color = view_bg;
    visuals.extreme_bg_color = blend_color(window_bg, egui::Color32::BLACK, if dark { 0.25 } else { 0.05 });

    visuals.widgets.noninteractive.bg_fill = view_bg;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, border_col);
    visuals.widgets.inactive.bg_fill = control_bg;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border_col);
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.hovered.bg_fill = control_hover;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, accent);
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);
    // .strong() usa active.fg_stroke; garantizar alto contraste independiente del acento
    let strong_fg = if dark {
        blend_color(fg, egui::Color32::WHITE, 0.22)
    } else {
        blend_color(fg, egui::Color32::BLACK, 0.18)
    };
    visuals.widgets.active.bg_fill = blend_color(control_hover, accent, 0.35);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, strong_fg);
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);

    visuals.selection.bg_fill = accent;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, accent_fg);
    visuals.window_rounding = egui::Rounding::same(10.0);

    ctx.set_visuals(visuals);
}

fn fc_weight_to_css(fc_w: i32) -> (u16, &'static str) {
    match fc_w {
        ..=20 => (100, "Thin"),
        21..=45 => (200, "ExtraLight"),
        46..=65 => (300, "Light"),
        66..=90 => (400, "Regular"),
        91..=140 => (500, "Medium"),
        141..=190 => (600, "SemiBold"),
        191..=202 => (700, "Bold"),
        203..=208 => (800, "ExtraBold"),
        _ => (900, "Black"),
    }
}

pub(crate) fn weight_label(weight: u16) -> &'static str {
    match weight {
        0..=150 => "Thin",
        151..=250 => "ExtraLight",
        251..=350 => "Light",
        351..=450 => "Regular",
        451..=550 => "Medium",
        551..=650 => "SemiBold",
        651..=750 => "Bold",
        751..=850 => "ExtraBold",
        _ => "Black",
    }
}

/// Consulta los pesos realmente disponibles en `fc-list` para la fuente activa de Plasma.
pub(crate) fn detect_available_font_weights() -> Vec<(u16, &'static str)> {
    let (pattern, _) = detect_kde_font_info();
    let family = pattern.split(':').next().unwrap_or("sans-serif").trim();
    let mut found = std::collections::BTreeMap::<u16, &'static str>::new();

    if let Ok(output) = std::process::Command::new("fc-list")
        .args(["-f", "%{weight}\n", family])
        .output()
    {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines() {
                let t = line.trim();
                if t.is_empty() {
                    continue;
                }
                if let Some(inner) = t.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
                    let nums: Vec<i32> = inner
                        .split_whitespace()
                        .filter_map(|n| n.parse::<i32>().ok())
                        .collect();
                    if let (Some(&lo), Some(&hi)) = (nums.first(), nums.last()) {
                        for fc_w in [0, 40, 50, 80, 100, 180, 200, 205, 210] {
                            if fc_w >= lo && fc_w <= hi {
                                let (css, name) = fc_weight_to_css(fc_w);
                                found.insert(css, name);
                            }
                        }
                    }
                } else if let Ok(fc_w) = t.parse::<i32>() {
                    let (css, name) = fc_weight_to_css(fc_w);
                    found.insert(css, name);
                }
            }
        }
    }

    if found.is_empty() {
        return vec![
            (300, "Light"),
            (400, "Regular"),
            (500, "Medium"),
            (600, "SemiBold"),
            (700, "Bold"),
        ];
    }
    found.into_iter().collect()
}
