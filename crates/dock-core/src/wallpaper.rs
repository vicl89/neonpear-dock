use std::collections::HashMap;
use std::f32::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};

/// Origen resuelto para el color adaptativo del fondo de pantalla en KDE Plasma 6.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WallpaperSource {
    /// Imagen raster estática existente en disco (directa o resuelta desde un paquete KPackage).
    Image(PathBuf),
    /// Color sólido declarado por el plugin `org.kde.color`.
    SolidColor([u8; 3]),
    /// Plugin sin imagen estática (Slideshow, vídeo/shader, etc.) o archivo no disponible.
    Fallback,
}

/// Resultado bruto del parser de `plasma-org.kde.plasma.desktop-appletsrc` sin acceso a disco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedWallpaperEntry {
    ImagePath(PathBuf),
    SolidColor([u8; 3]),
    UnsupportedPlugin,
}

#[derive(Debug, Default)]
struct ContainmentRecord {
    plugin: Option<String>,
    formfactor: Option<i32>,
    last_screen: Option<i32>,
    activity_id: Option<String>,
    wallpaper_plugin: Option<String>,
    wallpaper_general: HashMap<String, HashMap<String, String>>,
}

/// Decodifica una ruta o URI `file://` de KConfig (incluyendo *percent-encoding* UTF-8 y `~/`).
pub fn decode_file_uri(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let decoded = if let Some(rest) = trimmed.strip_prefix("file://") {
        // Soporta tanto `file:///ruta` como `file://localhost/ruta`
        let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
        percent_decode_utf8(path_part)
    } else if trimmed.contains("://") {
        // Esquema remoto o virtual no legible localmente
        return None;
    } else {
        trimmed.to_string()
    };

    if decoded.is_empty() {
        return None;
    }

    if let Some(sub) = decoded.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return Some(home.join(sub));
        }
    }

    Some(PathBuf::from(decoded))
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parsea colores de configuración KDE (`r,g,b`, `r,g,b,a`, `#rrggbb` o `#aarrggbb`).
pub fn parse_kde_rgb(raw: &str) -> Option<[u8; 3]> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        let bytes = hex.as_bytes();
        let offset = match bytes.len() {
            6 => 0,
            8 => 2, // Formato Qt `#AARRGGBB`
            _ => return None,
        };
        let r = (hex_val(bytes[offset])? << 4) | hex_val(bytes[offset + 1])?;
        let g = (hex_val(bytes[offset + 2])? << 4) | hex_val(bytes[offset + 3])?;
        let b = (hex_val(bytes[offset + 4])? << 4) | hex_val(bytes[offset + 5])?;
        return Some([r, g, b]);
    }

    let mut parts = trimmed.split(',').map(|s| s.trim().parse::<u8>().ok());
    let r = parts.next()??;
    let g = parts.next()??;
    let b = parts.next()??;
    Some([r, g, b])
}

/// Extrae la entrada de wallpaper del *containment* de escritorio activo en
/// `plasma-org.kde.plasma.desktop-appletsrc`, ignorando paneles y priorizando la
/// Actividad actual de KDE y la pantalla principal (`lastScreen=0`).
pub fn parse_plasma_appletsrc_entry(
    content: &str,
    active_activity: Option<&str>,
) -> ParsedWallpaperEntry {
    let mut containments: HashMap<u32, ContainmentRecord> = HashMap::new();
    let mut current_containment: Option<u32> = None;
    let mut current_wallpaper_plugin: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            current_containment = None;
            current_wallpaper_plugin = None;

            let segments: Vec<&str> = line
                .split("][")
                .map(|s| s.trim_start_matches('[').trim_end_matches(']'))
                .collect();

            if segments.first() == Some(&"Containments") {
                if let Some(id) = segments.get(1).and_then(|s| s.parse::<u32>().ok()) {
                    if segments.len() == 2 {
                        current_containment = Some(id);
                    } else if segments.len() == 5
                        && segments.get(2) == Some(&"Wallpaper")
                        && segments.get(4) == Some(&"General")
                    {
                        if let Some(&wp_plugin) = segments.get(3) {
                            current_containment = Some(id);
                            current_wallpaper_plugin = Some(wp_plugin.to_string());
                        }
                    }
                }
            }
            continue;
        }

        let Some(cid) = current_containment else {
            continue;
        };
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        let entry = containments.entry(cid).or_default();

        if let Some(ref wp_plugin) = current_wallpaper_plugin {
            entry
                .wallpaper_general
                .entry(wp_plugin.clone())
                .or_default()
                .insert(key.to_string(), val.to_string());
        } else {
            match key {
                "plugin" => entry.plugin = Some(val.to_string()),
                "formfactor" => entry.formfactor = val.parse::<i32>().ok(),
                "lastScreen" => entry.last_screen = val.parse::<i32>().ok(),
                "activityId" if !val.is_empty() => entry.activity_id = Some(val.to_string()),
                "wallpaperplugin" if !val.is_empty() => {
                    entry.wallpaper_plugin = Some(val.to_string());
                }
                _ => {}
            }
        }
    }

    let mut candidates: Vec<(u32, &ContainmentRecord)> = containments
        .iter()
        .filter(|(_, rec)| is_desktop_containment(rec))
        .map(|(&id, rec)| (id, rec))
        .collect();

    if candidates.is_empty() {
        return ParsedWallpaperEntry::UnsupportedPlugin;
    }

    let active_act = active_activity.map(str::trim).filter(|s| !s.is_empty());

    candidates.sort_by_key(|(id, rec)| {
        let activity_rank: u8 = match (active_act, rec.activity_id.as_deref()) {
            (Some(want), Some(have)) if want == have => 0,
            (Some(_), _) => 1,
            (None, _) => 0,
        };
        let has_config_rank: u8 = u8::from(rec.wallpaper_general.is_empty());
        let (screen_valid_rank, screen_num): (u8, i32) = match rec.last_screen {
            Some(s) if s >= 0 => (0, s),
            Some(s) => (1, s.saturating_abs()),
            None => (1, i32::MAX),
        };
        (activity_rank, has_config_rank, screen_valid_rank, screen_num, *id)
    });

    if let Some((_, rec)) = candidates.into_iter().next() {
        let wp_plugin = rec
            .wallpaper_plugin
            .as_deref()
            .unwrap_or("org.kde.image");

        match wp_plugin {
            "org.kde.image" => {
                if let Some(raw_img) = rec
                    .wallpaper_general
                    .get("org.kde.image")
                    .and_then(|m| m.get("Image"))
                {
                    if let Some(path) = decode_file_uri(raw_img) {
                        return ParsedWallpaperEntry::ImagePath(path);
                    }
                }
                // Si el containment ganador es org.kde.image sin clave Image explícita,
                // se intenta fallback limpio en vez de mezclar otra actividad.
                return ParsedWallpaperEntry::UnsupportedPlugin;
            }
            "org.kde.color" => {
                if let Some(raw_color) = rec
                    .wallpaper_general
                    .get("org.kde.color")
                    .and_then(|m| m.get("Color"))
                {
                    if let Some(rgb) = parse_kde_rgb(raw_color) {
                        return ParsedWallpaperEntry::SolidColor(rgb);
                    }
                }
                return ParsedWallpaperEntry::UnsupportedPlugin;
            }
            _ => return ParsedWallpaperEntry::UnsupportedPlugin,
        }
    }

    ParsedWallpaperEntry::UnsupportedPlugin
}

fn is_desktop_containment(rec: &ContainmentRecord) -> bool {
    if rec.plugin.as_deref() == Some("org.kde.panel") {
        return false;
    }
    if matches!(rec.formfactor, Some(2 | 3)) {
        return false;
    }
    matches!(
        rec.plugin.as_deref(),
        Some("org.kde.plasma.folder" | "org.kde.desktopcontainment")
    ) || rec.formfactor == Some(0)
        || rec.wallpaper_plugin.is_some()
        || !rec.wallpaper_general.is_empty()
}

/// Resuelve la fuente final de wallpaper comprobando paquetes KPackage (`contents/images/`
/// y `contents/images_dark/`) y verificando la existencia del archivo en disco.
pub fn resolve_wallpaper_source(
    content: &str,
    active_activity: Option<&str>,
    prefer_dark: bool,
) -> WallpaperSource {
    match parse_plasma_appletsrc_entry(content, active_activity) {
        ParsedWallpaperEntry::ImagePath(path) => {
            if path.is_dir() {
                resolve_wallpaper_package_image(&path, prefer_dark)
                    .map_or(WallpaperSource::Fallback, WallpaperSource::Image)
            } else if path.is_file() && is_supported_raster(&path) {
                WallpaperSource::Image(path)
            } else {
                WallpaperSource::Fallback
            }
        }
        ParsedWallpaperEntry::SolidColor(rgb) => WallpaperSource::SolidColor(rgb),
        ParsedWallpaperEntry::UnsupportedPlugin => WallpaperSource::Fallback,
    }
}

/// Resuelve la mejor imagen ligera dentro de un paquete KPackage de Plasma
/// (`contents/images_dark/` en modo oscuro si existe, o `contents/images/`).
pub fn resolve_wallpaper_package_image(dir: &Path, prefer_dark: bool) -> Option<PathBuf> {
    let mut candidate_dirs = Vec::with_capacity(3);
    if prefer_dark {
        candidate_dirs.push(dir.join("contents").join("images_dark"));
    }
    candidate_dirs.push(dir.join("contents").join("images"));
    candidate_dirs.push(dir.to_path_buf());

    for sub in candidate_dirs {
        if let Some(best) = pick_lightweight_image_in_dir(&sub) {
            return Some(best);
        }
    }
    None
}

fn is_supported_raster(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp"
    )
}

fn parse_dimensions_from_stem(path: &Path) -> Option<(u32, u32)> {
    let stem = path.file_stem()?.to_str()?;
    let (w_str, h_str) = stem.split_once('x').or_else(|| stem.split_once('X'))?;
    let w = w_str.parse::<u32>().ok()?;
    let h = h_str.parse::<u32>().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

fn pick_lightweight_image_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_supported_raster(p))
        .collect();

    if files.is_empty() {
        return None;
    }

    // Orden determinista por nombre
    files.sort();

    // Prioriza la resolución más pequeña que tenga al menos 320 px de lado menor para
    // evitar decodificar archivos 4K/5K innecesariamente al muestrear a 64x64.
    let mut sized: Vec<(u64, u32, PathBuf)> = files
        .iter()
        .filter_map(|p| {
            let (w, h) = parse_dimensions_from_stem(p)?;
            Some((u64::from(w) * u64::from(h), w.min(h), p.clone()))
        })
        .collect();

    if !sized.is_empty() {
        sized.sort_by_key(|(area, _, path)| (*area, path.clone()));
        if let Some((_, _, best)) = sized.iter().find(|(_, min_side, _)| *min_side >= 320) {
            return Some(best.clone());
        }
        return sized.last().map(|(_, _, p)| p.clone());
    }

    files.into_iter().next()
}

/// Parsea el color de respaldo desde `~/.config/kdeglobals`:
/// 1) `[General] AccentColor`
/// 2) `[Colors:Selection] BackgroundNormal`
pub fn parse_kdeglobals_fallback_color(content: &str) -> Option<[u8; 3]> {
    parse_ini_section_key(content, "General", "AccentColor")
        .and_then(|v| parse_kde_rgb(&v))
        .or_else(|| {
            parse_ini_section_key(content, "Colors:Selection", "BackgroundNormal")
                .and_then(|v| parse_kde_rgb(&v))
        })
}

fn parse_ini_section_key(content: &str, section: &str, key: &str) -> Option<String> {
    let header = format!("[{section}]");
    let mut in_section = false;
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed == header;
            continue;
        }
        if in_section {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == key {
                    let val = v.trim();
                    if !val.is_empty() {
                        return Some(val.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Lee el color de respaldo configurado en `~/.config/kdeglobals` (`AccentColor` → `Colors:Selection`).
pub fn read_kdeglobals_fallback_color() -> Option<[u8; 3]> {
    let path = dirs::config_dir()?.join("kdeglobals");
    let content = fs::read_to_string(path).ok()?;
    parse_kdeglobals_fallback_color(&content)
}

/// Resuelve el origen actual de fondo de pantalla leyendo `~/.config/plasma-org.kde.plasma.desktop-appletsrc`.
pub fn detect_current_wallpaper_source(
    active_activity: Option<&str>,
    prefer_dark: bool,
) -> WallpaperSource {
    let Some(path) = dirs::config_dir()
        .map(|d| d.join("plasma-org.kde.plasma.desktop-appletsrc"))
    else {
        return WallpaperSource::Fallback;
    };
    let Ok(content) = fs::read_to_string(path) else {
        return WallpaperSource::Fallback;
    };
    resolve_wallpaper_source(&content, active_activity, prefer_dark)
}

// ============================================================================
// Extracción de color dominante y adaptación perceptual en OKLCH
// ============================================================================

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let clamped = c.clamp(0.0, 1.0);
    if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

/// Convierte un color sRGB `[u8; 3]` a coordenadas perceptuales OKLCH `(L, C, h_rad)`.
pub fn srgb_u8_to_oklch(rgb: [u8; 3]) -> (f32, f32, f32) {
    let r = srgb_to_linear(f32::from(rgb[0]) / 255.0);
    let g = srgb_to_linear(f32::from(rgb[1]) / 255.0);
    let b = srgb_to_linear(f32::from(rgb[2]) / 255.0);

    let l = 0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    let ok_l = 0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_;
    let ok_a = 1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_;
    let ok_b = 0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_;

    let c = ok_a.hypot(ok_b);
    let h = ok_b.atan2(ok_a);
    (ok_l, c, h)
}

fn oklch_to_linear_srgb(ok_l: f32, c: f32, h: f32) -> [f32; 3] {
    let ok_a = c * h.cos();
    let ok_b = c * h.sin();

    let l_ = ok_l + 0.396_337_78 * ok_a + 0.215_803_76 * ok_b;
    let m_ = ok_l - 0.105_561_346 * ok_a - 0.063_854_17 * ok_b;
    let s_ = ok_l - 0.089_484_18 * ok_a - 1.291_485_5 * ok_b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let r = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s;
    let g = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s;
    let b = -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s;
    [r, g, b]
}

fn in_linear_srgb_gamut(rgb: [f32; 3]) -> bool {
    rgb.iter().all(|&v| (-0.0005..=1.0005).contains(&v))
}

/// Convierte OKLCH a sRGB `[u8; 3]` reduciendo croma a `(L, h)` constante si sale del gamut sRGB.
pub fn oklch_to_srgb_gamut_mapped(ok_l: f32, c: f32, h: f32) -> [u8; 3] {
    let target_l = ok_l.clamp(0.0, 1.0);
    let target_c = c.max(0.0);

    let direct = oklch_to_linear_srgb(target_l, target_c, h);
    let linear = if in_linear_srgb_gamut(direct) {
        direct
    } else {
        let mut lo = 0.0_f32;
        let mut hi = target_c;
        for _ in 0..16 {
            let mid = f32::midpoint(lo, hi);
            if in_linear_srgb_gamut(oklch_to_linear_srgb(target_l, mid, h)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        oklch_to_linear_srgb(target_l, lo, h)
    };

    [
        (linear_to_srgb(linear[0]) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb(linear[1]) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb(linear[2]) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn lightness_weight(l: f32) -> f32 {
    if l < 0.25 {
        let t = ((l - 0.08) / 0.17).clamp(0.0, 1.0);
        0.20 + 0.80 * t
    } else if l <= 0.80 {
        1.0
    } else {
        let t = ((0.94 - l) / 0.14).clamp(0.0, 1.0);
        0.25 + 0.75 * t
    }
}

#[derive(Default, Clone, Copy)]
struct HueBin {
    weight: f32,
    l_sum: f32,
    c_sum: f32,
    cos_sum: f32,
    sin_sum: f32,
}

const HUE_BINS: usize = 24;
const CHROMA_MIN_PIXEL: f32 = 0.035;
const MONOCHROME_CHROMA_THRESHOLD: f32 = 0.025;

/// Extrae un color semilla representativo desde un buffer RGBA8 reducido (ej. ≤ 64×64).
///
/// - Pondera por croma y tonos medios en OKLCH para evitar grises sucios en fondos
///   predominantemente negros, blancos o con ruido.
/// - Para fondos monocromáticos o en escala de grises devuelve un neutro limpio `[128, 128, 128]`.
pub fn extract_dominant_color_from_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Option<[u8; 3]> {
    let pixel_count = (width as usize).checked_mul(height as usize)?;
    let byte_len = pixel_count.checked_mul(4)?;
    if pixel_count == 0 || rgba.len() < byte_len {
        return None;
    }

    let mut bins = [HueBin::default(); HUE_BINS];
    let mut opaque_count = 0usize;
    let mut chromatic_count = 0usize;
    let mut total_chromatic_weight = 0.0_f32;

    for chunk in rgba[..byte_len].as_chunks::<4>().0 {
        if chunk[3] < 128 {
            continue;
        }
        opaque_count += 1;

        let (l, c, h) = srgb_u8_to_oklch([chunk[0], chunk[1], chunk[2]]);
        if c < CHROMA_MIN_PIXEL || !(0.08..=0.94).contains(&l) {
            continue;
        }

        chromatic_count += 1;
        let w = c.powf(1.25) * lightness_weight(l);
        if w <= 0.0 {
            continue;
        }

        let h_norm = h.rem_euclid(TAU) / TAU;
        let bin_idx = ((h_norm * HUE_BINS as f32).floor() as usize).min(HUE_BINS - 1);
        let bin = &mut bins[bin_idx];
        bin.weight += w;
        bin.l_sum += l * w;
        bin.c_sum += c * w;
        bin.cos_sum += h.cos() * w;
        bin.sin_sum += h.sin() * w;
        total_chromatic_weight += w;
    }

    if opaque_count == 0 {
        return None;
    }

    // Fondo monocromático / escala de grises: evitar tintes falsos por ruido o compresión
    let chromatic_ratio = chromatic_count as f32 / opaque_count as f32;
    if chromatic_count == 0 || chromatic_ratio < 0.05 || total_chromatic_weight < 0.05 {
        return Some([128, 128, 128]);
    }

    // Ventana circular de 3 contenedores (±15°) para estabilidad frente a límites de bin
    let mut best_center = 0usize;
    let mut best_window_weight = -1.0_f32;
    for center in 0..HUE_BINS {
        let prev = (center + HUE_BINS - 1) % HUE_BINS;
        let next = (center + 1) % HUE_BINS;
        let w = bins[prev].weight + bins[center].weight + bins[next].weight;
        if w > best_window_weight {
            best_window_weight = w;
            best_center = center;
        }
    }

    if best_window_weight <= 0.0 {
        return Some([128, 128, 128]);
    }

    let prev = (best_center + HUE_BINS - 1) % HUE_BINS;
    let next = (best_center + 1) % HUE_BINS;
    let mut w_sum = 0.0_f32;
    let mut l_sum = 0.0_f32;
    let mut c_sum = 0.0_f32;
    let mut cos_sum = 0.0_f32;
    let mut sin_sum = 0.0_f32;
    for idx in [prev, best_center, next] {
        w_sum += bins[idx].weight;
        l_sum += bins[idx].l_sum;
        c_sum += bins[idx].c_sum;
        cos_sum += bins[idx].cos_sum;
        sin_sum += bins[idx].sin_sum;
    }

    if w_sum <= 0.0 {
        return Some([128, 128, 128]);
    }

    let dom_l = (l_sum / w_sum).clamp(0.15, 0.85);
    let dom_c = (c_sum / w_sum).max(0.0);
    let dom_h = sin_sum.atan2(cos_sum);
    Some(oklch_to_srgb_gamut_mapped(dom_l, dom_c, dom_h))
}

/// Adapta un color semilla en espacio OKLCH a la polaridad global de KDE Plasma:
/// - Modo oscuro: superficie profunda y refinada (`L = 0.21`) con contraste legible para texto claro.
/// - Modo claro: superficie cristalina luminosa (`L = 0.93`) con contraste legible para texto oscuro.
/// - Fondos monocromáticos (`C < 0.025`): cristal neutro puro sin matices artificiales.
pub fn adapt_color_for_glass(seed_rgb: [u8; 3], is_dark: bool) -> [u8; 3] {
    let (_, c_seed, h_seed) = srgb_u8_to_oklch(seed_rgb);

    if c_seed < MONOCHROME_CHROMA_THRESHOLD {
        let neutral_l = if is_dark { 0.21 } else { 0.93 };
        return oklch_to_srgb_gamut_mapped(neutral_l, 0.0, 0.0);
    }

    if is_dark {
        let target_l = 0.21;
        let target_c = (c_seed * 0.42).clamp(0.028, 0.068);
        oklch_to_srgb_gamut_mapped(target_l, target_c, h_seed)
    } else {
        let target_l = 0.93;
        let target_c = (c_seed * 0.28).clamp(0.018, 0.048);
        oklch_to_srgb_gamut_mapped(target_l, target_c, h_seed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_solid_rgba(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut buf = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..(width * height) {
            buf.extend_from_slice(&rgba);
        }
        buf
    }

    fn relative_luminance(rgb: [u8; 3]) -> f32 {
        let r = srgb_to_linear(f32::from(rgb[0]) / 255.0);
        let g = srgb_to_linear(f32::from(rgb[1]) / 255.0);
        let b = srgb_to_linear(f32::from(rgb[2]) / 255.0);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn temp_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "neonpear-wallpaper-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("crear directorio temporal de prueba");
        dir
    }

    #[test]
    fn decode_file_uri_handles_percent_encoding_and_plain_paths() {
        assert_eq!(
            decode_file_uri("file:///home/user/My%20Pictures/Fondo%20Azul%20%231.png"),
            Some(PathBuf::from("/home/user/My Pictures/Fondo Azul #1.png"))
        );
        assert_eq!(
            decode_file_uri("file://localhost/usr/share/wallpapers/Next/"),
            Some(PathBuf::from("/usr/share/wallpapers/Next/"))
        );
        assert_eq!(
            decode_file_uri("/var/wallpapers/simple.jpg"),
            Some(PathBuf::from("/var/wallpapers/simple.jpg"))
        );
        assert_eq!(decode_file_uri("https://example.com/bg.png"), None);
        assert_eq!(decode_file_uri("   "), None);
    }

    #[test]
    fn parse_plasma_appletsrc_ignores_panels_and_prioritizes_activity_and_primary_screen() {
        let appletsrc = r#"
[Containments][1]
formfactor=2
location=4
plugin=org.kde.panel

[Containments][2]
activityId=act-work
formfactor=0
lastScreen=1
plugin=org.kde.plasma.folder
wallpaperplugin=org.kde.image

[Containments][2][Wallpaper][org.kde.image][General]
Image=file:///wallpapers/work_secondary.png

[Containments][3]
activityId=act-work
formfactor=0
lastScreen=0
plugin=org.kde.plasma.folder
wallpaperplugin=org.kde.image

[Containments][3][Wallpaper][org.kde.image][General]
Image=file:///wallpapers/work%20primary.jpg

[Containments][4]
activityId=act-home
formfactor=0
lastScreen=0
plugin=org.kde.desktopcontainment
wallpaperplugin=org.kde.image

[Containments][4][Wallpaper][org.kde.image][General]
Image=file:///wallpapers/home_primary.webp
"#;

        assert_eq!(
            parse_plasma_appletsrc_entry(appletsrc, Some("act-work")),
            ParsedWallpaperEntry::ImagePath(PathBuf::from("/wallpapers/work primary.jpg"))
        );
        assert_eq!(
            parse_plasma_appletsrc_entry(appletsrc, Some("act-home")),
            ParsedWallpaperEntry::ImagePath(PathBuf::from("/wallpapers/home_primary.webp"))
        );
    }

    #[test]
    fn parse_plasma_appletsrc_supports_solid_color_and_fallbacks_for_slideshow() {
        let solid_cfg = r#"
[Containments][1]
formfactor=0
lastScreen=0
plugin=org.kde.plasma.folder
wallpaperplugin=org.kde.color

[Containments][1][Wallpaper][org.kde.color][General]
Color=30, 102, 245
"#;
        assert_eq!(
            parse_plasma_appletsrc_entry(solid_cfg, None),
            ParsedWallpaperEntry::SolidColor([30, 102, 245])
        );

        let slideshow_cfg = r#"
[Containments][1]
formfactor=0
lastScreen=0
plugin=org.kde.plasma.folder
wallpaperplugin=org.kde.slideshow

[Containments][1][Wallpaper][org.kde.slideshow][General]
SlidePaths=/home/user/Wallpapers
"#;
        assert_eq!(
            parse_plasma_appletsrc_entry(slideshow_cfg, None),
            ParsedWallpaperEntry::UnsupportedPlugin
        );
        assert_eq!(
            resolve_wallpaper_source(slideshow_cfg, None, true),
            WallpaperSource::Fallback
        );
    }

    #[test]
    fn resolve_wallpaper_package_prefers_dark_variant_and_lightweight_resolution() {
        let root = temp_test_dir("kpackage");
        let light_dir = root.join("contents").join("images");
        let dark_dir = root.join("contents").join("images_dark");
        fs::create_dir_all(&light_dir).expect("crear contents/images");
        fs::create_dir_all(&dark_dir).expect("crear contents/images_dark");

        fs::write(light_dir.join("160x90.png"), b"tiny").expect("escribir");
        fs::write(light_dir.join("1024x768.png"), b"mid").expect("escribir");
        fs::write(light_dir.join("5120x2880.png"), b"huge").expect("escribir");

        fs::write(dark_dir.join("1280x720.jpg"), b"dark-mid").expect("escribir");
        fs::write(dark_dir.join("3840x2160.jpg"), b"dark-4k").expect("escribir");

        let appletsrc = format!(
            "[Containments][1]\nformfactor=0\nlastScreen=0\nplugin=org.kde.plasma.folder\nwallpaperplugin=org.kde.image\n\n[Containments][1][Wallpaper][org.kde.image][General]\nImage=file://{}\n",
            root.display()
        );

        assert_eq!(
            resolve_wallpaper_source(&appletsrc, None, false),
            WallpaperSource::Image(light_dir.join("1024x768.png"))
        );
        assert_eq!(
            resolve_wallpaper_source(&appletsrc, None, true),
            WallpaperSource::Image(dark_dir.join("1280x720.jpg"))
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_wallpaper_source_falls_back_when_file_missing() {
        let appletsrc = r#"
[Containments][1]
formfactor=0
lastScreen=0
plugin=org.kde.plasma.folder
wallpaperplugin=org.kde.image

[Containments][1][Wallpaper][org.kde.image][General]
Image=file:///nonexistent/neonpear-missing-wallpaper-9999.png
"#;
        assert_eq!(
            resolve_wallpaper_source(appletsrc, None, false),
            WallpaperSource::Fallback
        );
    }

    #[test]
    fn kdeglobals_fallback_prefers_accent_color_then_selection_bg() {
        let with_accent = r#"
[Colors:Selection]
BackgroundNormal=61,174,233

[General]
AccentColor=180,100,220
"#;
        assert_eq!(
            parse_kdeglobals_fallback_color(with_accent),
            Some([180, 100, 220])
        );

        let selection_only = r#"
[Colors:Selection]
BackgroundNormal=61,174,233
"#;
        assert_eq!(
            parse_kdeglobals_fallback_color(selection_only),
            Some([61, 174, 233])
        );

        assert_eq!(parse_kdeglobals_fallback_color("[Icons]\nTheme=breeze\n"), None);
    }

    #[test]
    fn dominant_extraction_ignores_mostly_black_background_to_pick_characteristic_hue() {
        // 80% negro puro + 20% cian/azul vibrante (típico fondo espacial/oscuro)
        let mut rgba = make_solid_rgba(10, 10, [8, 8, 10, 255]);
        for i in 0..20 {
            let off = i * 4;
            rgba[off] = 35;
            rgba[off + 1] = 175;
            rgba[off + 2] = 225;
            rgba[off + 3] = 255;
        }
        let seed = extract_dominant_color_from_rgba(&rgba, 10, 10)
            .expect("debe extraer color dominante");
        assert!(
            seed[2] > seed[0].saturating_add(40),
            "debe conservar el matiz azul/cian, obtenido: {seed:?}"
        );
    }

    #[test]
    fn dominant_extraction_handles_monochrome_wallpaper_cleanly() {
        // Gradiente en escala de grises sin color real
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        for y in 0..16u8 {
            for x in 0..16u8 {
                let g = x.saturating_mul(8).saturating_add(y.saturating_mul(8));
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        let seed = extract_dominant_color_from_rgba(&rgba, 16, 16)
            .expect("debe devolver semilla neutra");
        let dark = adapt_color_for_glass(seed, true);
        let light = adapt_color_for_glass(seed, false);

        assert_eq!(dark[0], dark[1]);
        assert_eq!(dark[1], dark[2]);
        assert_eq!(light[0], light[1]);
        assert_eq!(light[1], light[2]);
        assert!(relative_luminance(dark) < 0.05);
        assert!(relative_luminance(light) > 0.70);
    }

    #[test]
    fn adapt_color_for_glass_guarantees_legible_contrast_across_hues() {
        let seeds = [
            [230, 50, 60],   // Rojo
            [240, 210, 40],  // Amarillo (problemático en HSL)
            [45, 190, 95],   // Verde
            [45, 120, 240],  // Azul
            [185, 75, 225],  // Púrpura
        ];

        for seed in seeds {
            let dark = adapt_color_for_glass(seed, true);
            let light = adapt_color_for_glass(seed, false);

            let lum_dark = relative_luminance(dark);
            let lum_light = relative_luminance(light);

            // Modo oscuro profundo (contraste alto con texto claro)
            assert!(
                lum_dark < 0.05,
                "modo oscuro demasiado claro para {seed:?}: {dark:?} (lum={lum_dark:.4})"
            );
            // Modo claro luminoso (contraste alto con texto oscuro)
            assert!(
                lum_light > 0.70,
                "modo claro demasiado oscuro para {seed:?}: {light:?} (lum={lum_light:.4})"
            );
            // Debe conservar un matiz sutil perceptible (no colapsar a gris)
            let (_, c_dark, _) = srgb_u8_to_oklch(dark);
            let (_, c_light, _) = srgb_u8_to_oklch(light);
            assert!(c_dark >= 0.02, "croma oscuro demasiado bajo para {seed:?}: {c_dark}");
            assert!(c_light >= 0.015, "croma claro demasiado bajo para {seed:?}: {c_light}");
        }
    }
}
