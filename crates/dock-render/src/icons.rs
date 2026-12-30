use std::fs;
use std::path::Path;

use image::imageops::FilterType;

/// Imagen decodificada lista para subirse como textura RGBA8 con alfa premultiplicado.
#[derive(Debug, Clone)]
pub struct DecodedIcon {
    pub width: u32,
    pub height: u32,
    pub rgba_premul: Vec<u8>,
}

/// Carga un icono desde disco (SVG o raster) al tamaño `target_px x target_px`.
/// Si la ruta no existe o falla al decodificarse, genera un icono de respaldo limpio.
pub fn load_icon_rgba(path: Option<&Path>, target_px: u32) -> DecodedIcon {
    let size = target_px.max(32);

    if let Some(p) = path {
        let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map_or_default(str::to_ascii_lowercase);

        let decoded = if ext == "svg" || ext == "svgz" {
            decode_svg(p, size)
        } else {
            decode_raster(p, size)
        };

        if let Some(icon) = decoded {
            return icon;
        }
        tracing::warn!(?p, "No se pudo decodificar el icono; usando respaldo");
    }

    generate_fallback_icon(size)
}

fn decode_svg(path: &Path, target_px: u32) -> Option<DecodedIcon> {
    let bytes = fs::read(path).ok()?;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&bytes, &opt).ok()?;

    let src = tree.size();
    if src.width() <= 0.0 || src.height() <= 0.0 {
        return None;
    }

    let mut pixmap = resvg::tiny_skia::Pixmap::new(target_px, target_px)?;
    let scale = (target_px as f32 / src.width()).min(target_px as f32 / src.height());
    let tx = (target_px as f32 - src.width() * scale) * 0.5;
    let ty = (target_px as f32 - src.height() * scale) * 0.5;

    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // tiny-skia ya genera RGBA con alfa premultiplicado
    Some(DecodedIcon {
        width: target_px,
         height: target_px,
         rgba_premul: pixmap.take(),
    })
}

fn decode_raster(path: &Path, target_px: u32) -> Option<DecodedIcon> {
    let img = image::open(path).ok()?;
    let filter = if img.width().max(img.height()) > target_px.saturating_mul(2) {
        FilterType::Triangle
    } else {
        FilterType::Lanczos3
    };
    let resized = img.resize(target_px, target_px, filter).to_rgba8();

    let mut canvas = vec![0u8; (target_px * target_px * 4) as usize];
    let offset_x = (target_px.saturating_sub(resized.width())) / 2;
    let offset_y = (target_px.saturating_sub(resized.height())) / 2;

    for (x, y, px) in resized.enumerate_pixels() {
        let dst_x = x + offset_x;
        let dst_y = y + offset_y;
        if dst_x >= target_px || dst_y >= target_px {
            continue;
        }

        let a = px[3] as u32;
        let idx = ((dst_y * target_px + dst_x) * 4) as usize;
        canvas[idx] = ((px[0] as u32 * a + 127) / 255) as u8;
        canvas[idx + 1] = ((px[1] as u32 * a + 127) / 255) as u8;
        canvas[idx + 2] = ((px[2] as u32 * a + 127) / 255) as u8;
        canvas[idx + 3] = px[3];
    }

    Some(DecodedIcon {
        width: target_px,
         height: target_px,
         rgba_premul: canvas,
    })
}

/// Carga una imagen de fondo de pantalla desde disco con límites de seguridad y la reduce
/// inmediatamente a un máximo de `max_dim × max_dim` píxeles en RGBA8 sin retener el bitmap completo.
pub fn load_wallpaper_sample_rgba(path: &Path, max_dim: u32) -> Option<(Vec<u8>, u32, u32)> {
    let target = max_dim.clamp(16, 128);
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);

    let img = reader.decode().ok()?;
    let sampled = img.resize(target, target, FilterType::Triangle).to_rgba8();
    drop(img);

    let w = sampled.width();
    let h = sampled.height();
    (w > 0 && h > 0).then(|| (sampled.into_raw(), w, h))
}

/// Decodifica una portada multimedia MPRIS2 desde memoria con límites estrictos de RAM
/// (`<= 2048×2048`, `<= 16 MiB`), recorta a cuadrado centrado y escala a `<= 256×256` RGBA premultiplicado.
pub fn decode_media_art_bytes(
    bytes: &[u8],
    target_px: u32,
) -> Option<dock_core::media::MediaArtwork> {
    let target = target_px.clamp(64, 256);
    let cursor = std::io::Cursor::new(bytes);
    let mut reader = image::ImageReader::new(cursor).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);

    let img = reader.decode().ok()?;
    let (iw, ih) = (img.width(), img.height());
    if iw == 0 || ih == 0 {
        return None;
    }

    let side = iw.min(ih);
    let ox = (iw - side) / 2;
    let oy = (ih - side) / 2;
    let cropped = img.crop_imm(ox, oy, side, side);
    drop(img);

    let out_side = target.min(side).max(1);
    let filter = if side > out_side.saturating_mul(2) {
        FilterType::Triangle
    } else {
        FilterType::Lanczos3
    };
    let resized = cropped.resize_exact(out_side, out_side, filter).to_rgba8();
    drop(cropped);

    let w = resized.width();
    let h = resized.height();
    let mut rgba_premul = resized.into_raw();
    for px in rgba_premul.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a < 255 {
            px[0] = ((u32::from(px[0]) * a + 127) / 255) as u8;
            px[1] = ((u32::from(px[1]) * a + 127) / 255) as u8;
            px[2] = ((u32::from(px[2]) * a + 127) / 255) as u8;
        }
    }

    Some(dock_core::media::MediaArtwork {
        width: w,
        height: h,
        rgba_premul,
    })
}

/// Genera un icono cuadrado redondeado genérico en memoria si falta el archivo.
fn generate_fallback_icon(size: u32) -> DecodedIcon {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let half = size as f32 * 0.5;
    let margin = size as f32 * 0.08;
    let box_half = half - margin;
    let radius = size as f32 * 0.22;

    for y in 0..size {
        for x in 0..size {
            let px = (x as f32 + 0.5) - half;
            let py = (y as f32 + 0.5) - half;

            let qx = px.abs() - box_half + radius;
            let qy = py.abs() - box_half + radius;
            let dist = qx.max(qy).min(0.0) + (qx.max(0.0).hypot(qy.max(0.0))) - radius;

            let alpha = (0.5 - dist).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }

            let t = y as f32 / size as f32;
            let r = (120.0 * (1.0 - t) + 75.0 * t) * alpha;
            let g = (145.0 * (1.0 - t) + 95.0 * t) * alpha;
            let b = (195.0 * (1.0 - t) + 145.0 * t) * alpha;

            let idx = ((y * size + x) * 4) as usize;
            data[idx] = r.round() as u8;
            data[idx + 1] = g.round() as u8;
            data[idx + 2] = b.round() as u8;
            data[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }

    DecodedIcon {
        width: size,
        height: size,
        rgba_premul: data,
    }
}
