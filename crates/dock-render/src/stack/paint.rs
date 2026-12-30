use std::path::Path;
use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight};

pub(super) const ARROW_LIST_FOLDER_SVG: &[u8] = include_bytes!("../../assets/arrow_list_folder.svg");
use resvg::tiny_skia::{BlendMode, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Transform};

pub(super) const CURVED_ARROW_SVG: &[u8] = include_bytes!("../../assets/curved_arrow.svg");


pub(super) fn draw_pill(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    is_dark: bool,
    custom_tint: Option<[u8; 3]>,
) {
    let r = (h * 0.5).min(w * 0.5);
    let Some(path) = rounded_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    if let Some([tr, tg, tb]) = custom_tint {
        let alpha = if is_dark { 222 } else { 228 };
        paint.set_color_rgba8(tr, tg, tb, alpha);
    } else if is_dark {
        paint.set_color_rgba8(38, 40, 50, 210);
    } else {
        paint.set_color_rgba8(240, 242, 248, 220);
    }
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub(super) fn draw_more_circle(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    is_dark: bool,
    custom_tint: Option<[u8; 3]>,
) {
    let Some(circle) = PathBuilder::from_circle(cx, cy, r) else {
        return;
    };

    let effective_dark = match custom_tint {
        Some([tr, tg, tb]) => {
            let lum = 0.2126 * (tr as f32) + 0.7152 * (tg as f32) + 0.0722 * (tb as f32);
            lum < 140.0
        }
        None => is_dark,
    };

    let mut bg = Paint { anti_alias: true, ..Default::default() };
    if let Some([tr, tg, tb]) = custom_tint {
        let shift = |c: u8| -> u8 {
            if effective_dark {
                c.saturating_add(24)
            } else {
                c.saturating_sub(20)
            }
        };
        bg.set_color_rgba8(shift(tr), shift(tg), shift(tb), 225);
    } else if effective_dark {
        bg.set_color_rgba8(50, 54, 66, 225);
    } else {
        bg.set_color_rgba8(235, 238, 245, 230);
    }
    pixmap.fill_path(&circle, &bg, FillRule::Winding, Transform::identity(), None);

    // Rasterizar curved_arrow.svg y aplicar tinte adaptativo según luminancia
    let icon_d = (r * 1.18).round().max(12.0) as u32;
    let opt = resvg::usvg::Options::default();
    if let Ok(tree) = resvg::usvg::Tree::from_data(CURVED_ARROW_SVG, &opt) {
        if let Some(mut arrow_pm) = Pixmap::new(icon_d, icon_d) {
            let svg_size = tree.size();
            let sw = svg_size.width().max(1.0);
            let sh = svg_size.height().max(1.0);
            let fit = (icon_d as f32 / sw).min(icon_d as f32 / sh);
            let tx = (icon_d as f32 - sw * fit) * 0.5;
            let ty = (icon_d as f32 - sh * fit) * 0.5;
            let transform = Transform::from_scale(fit, fit).post_translate(tx, ty);
            resvg::render(&tree, transform, &mut arrow_pm.as_mut());

            let (fr, fg, fb): (u16, u16, u16) = if effective_dark {
                (245, 245, 250)
            } else {
                (32, 34, 42)
            };
            for px in arrow_pm.pixels_mut() {
                let a = px.alpha();
                if a == 0 {
                    continue;
                }
                let a16 = a as u16;
                let pr = ((fr * a16 + 127) / 255) as u8;
                let pg = ((fg * a16 + 127) / 255) as u8;
                let pb = ((fb * a16 + 127) / 255) as u8;
                if let Some(tinted) =
                    resvg::tiny_skia::PremultipliedColorU8::from_rgba(pr, pg, pb, a)
                {
                    *px = tinted;
                }
            }

            let dx = (cx - icon_d as f32 * 0.5).round() as i32;
            let dy = (cy - icon_d as f32 * 0.5).round() as i32;
            pixmap.draw_pixmap(
                dx,
                dy,
                arrow_pm.as_ref(),
                &resvg::tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
}

pub(super) fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<resvg::tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    let x1 = x + w;
    let y1 = y + h;
    pb.move_to(x + r, y);
    pb.line_to(x1 - r, y);
    pb.quad_to(x1, y, x1, y + r);
    pb.line_to(x1, y1 - r);
    pb.quad_to(x1, y1, x1 - r, y1);
    pb.line_to(x + r, y1);
    pb.quad_to(x, y1, x, y1 - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_text_centered(
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    pixmap: &mut Pixmap,
    text: &str,
    x: f32,
    y: f32,
    max_w: f32,
    box_h: f32,
    font_size: f32,
    color: Color,
    text_style: dock_core::TextStyleConfig,
) {
    let ratio = text_style.size_px.clamp(9.0, 26.0) / 14.2;
    let effective_size = (font_size * ratio).clamp(8.0, box_h.max(10.0) * 0.92);
    let metrics = Metrics::new(effective_size, effective_size * 1.25);
    let mut buffer = Buffer::new(font_system, metrics);
    let _ = max_w;
    buffer.set_size(font_system, None, Some(box_h));
    let weight = Weight(text_style.weight.clamp(100, 900));
    let slant = if text_style.italic { Style::Italic } else { Style::Normal };
    let attrs = Attrs::new()
        .family(Family::SansSerif)
        .weight(weight)
        .style(slant);
    buffer.set_text(font_system, text, attrs, Shaping::Advanced);
    buffer.shape_until_scroll(font_system, false);

    let y_offset = (box_h - effective_size * 1.2) * 0.5;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();

    buffer.draw(font_system, swash_cache, color, |gx, gy, w, h, c| {
        if c.a() == 0 || w == 0 || h == 0 {
            return;
        }
        let px = gx + x.round() as i32;
        let py = gy + (y + y_offset).round() as i32;
        if px < 0 || py < 0 || px >= pw || py >= ph {
            return;
        }
        let idx = ((py * pw + px) * 4) as usize;
        let sa = c.a() as f32 / 255.0;
        let inv = 1.0 - sa;
        let sr = (c.r() as f32) * sa;
        let sg = (c.g() as f32) * sa;
        let sb = (c.b() as f32) * sa;

        data[idx] = (sr + data[idx] as f32 * inv).min(255.0) as u8;
        data[idx + 1] = (sg + data[idx + 1] as f32 * inv).min(255.0) as u8;
        data[idx + 2] = (sb + data[idx + 2] as f32 * inv).min(255.0) as u8;
        data[idx + 3] = ((sa * 255.0) + data[idx + 3] as f32 * inv).min(255.0) as u8;
    });

    if text_style.underline {
        let u_thick = (effective_size * 0.075).round().max(1.0) as i32;
        let sa = color.a() as f32 / 255.0;
        let inv = 1.0 - sa;
        let sr = (color.r() as f32) * sa;
        let sg = (color.g() as f32) * sa;
        let sb = (color.b() as f32) * sa;
        let ox = x.round() as i32;
        let oy = (y + y_offset).round() as i32;
        for run in buffer.layout_runs() {
            let line_w = run.line_w.min(max_w).ceil() as i32;
            let uy = oy + (run.line_y + (effective_size * 0.14).max(1.5)).round() as i32;
            for dy in 0..u_thick {
                let py = uy + dy;
                if py < 0 || py >= ph {
                    continue;
                }
                for dx in 0..line_w {
                    let px = ox + dx;
                    if px < 0 || px >= pw {
                        continue;
                    }
                    let idx = ((py * pw + px) * 4) as usize;
                    data[idx] = (sr + data[idx] as f32 * inv).min(255.0) as u8;
                    data[idx + 1] = (sg + data[idx + 1] as f32 * inv).min(255.0) as u8;
                    data[idx + 2] = (sb + data[idx + 2] as f32 * inv).min(255.0) as u8;
                    data[idx + 3] = ((sa * 255.0) + data[idx + 3] as f32 * inv).min(255.0) as u8;
                }
            }
        }
    }
}

pub(super) fn truncate_single_line(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}


#[allow(clippy::too_many_arguments)]
pub(super) fn draw_grid_panel(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tip_x: f32,
    tip_y: f32,
    position: dock_core::DockPosition,
    r: f32,
    is_dark: bool,
    custom_tint: Option<[u8; 3]>,
    alpha_u8: u8,
) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let mut pb = resvg::tiny_skia::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();

    let mut fill = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
    let bg_alpha = alpha_u8.saturating_add(64).clamp(165, 242);
    fill.set_color(if let Some([tr, tg, tb]) = custom_tint {
        resvg::tiny_skia::Color::from_rgba8(tr, tg, tb, bg_alpha)
    } else if is_dark {
        resvg::tiny_skia::Color::from_rgba8(24, 26, 38, bg_alpha)
    } else {
        resvg::tiny_skia::Color::from_rgba8(245, 246, 250, bg_alpha)
    });

    if let Some(path) = pb.finish() {
        pm.fill_path(&path, &fill, resvg::tiny_skia::FillRule::Winding, resvg::tiny_skia::Transform::identity(), None);

        let mut stroke_paint = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
        stroke_paint.set_color(if is_dark {
            resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 36)
        } else {
            resvg::tiny_skia::Color::from_rgba8(0, 0, 0, 28)
        });
        let stroke = resvg::tiny_skia::Stroke {
            width: 1.25,
            ..Default::default()
        };
        pm.stroke_path(&path, &stroke_paint, &stroke, resvg::tiny_skia::Transform::identity(), None);
    }

    // Flecha apuntando al ícono del dock
    let half = 8.0_f32;
    let mut apb = resvg::tiny_skia::PathBuilder::new();
    match position {
        dock_core::DockPosition::Bottom => {
            apb.move_to(tip_x - half, y + h - 1.0);
            apb.line_to(tip_x + half, y + h - 1.0);
            apb.line_to(tip_x, tip_y);
        }
        dock_core::DockPosition::Top => {
            apb.move_to(tip_x - half, y + 1.0);
            apb.line_to(tip_x + half, y + 1.0);
            apb.line_to(tip_x, tip_y);
        }
        dock_core::DockPosition::Left => {
            apb.move_to(x + 1.0, tip_y - half);
            apb.line_to(x + 1.0, tip_y + half);
            apb.line_to(tip_x, tip_y);
        }
        dock_core::DockPosition::Right => {
            apb.move_to(x + w - 1.0, tip_y - half);
            apb.line_to(x + w - 1.0, tip_y + half);
            apb.line_to(tip_x, tip_y);
        }
    }
    apb.close();
    if let Some(apath) = apb.finish() {
        pm.fill_path(&apath, &fill, resvg::tiny_skia::FillRule::Winding, resvg::tiny_skia::Transform::identity(), None);
    }
}


pub(super) fn draw_list_folder_arrow(pixmap: &mut Pixmap, scale: f32, color: Color) {
    let opt = resvg::usvg::Options::default();
    let Ok(tree) = resvg::usvg::Tree::from_data(ARROW_LIST_FOLDER_SVG, &opt) else {
        return;
    };
    let arrow_sz = (11.0 * scale).round().max(8.0) as u32;
    let Some(mut apm) = Pixmap::new(arrow_sz, arrow_sz) else {
        return;
    };
    let svg_sz = tree.size();
    let sx = arrow_sz as f32 / svg_sz.width().max(1.0);
    let sy = arrow_sz as f32 / svg_sz.height().max(1.0);
    resvg::render(&tree, Transform::from_scale(sx, sy), &mut apm.as_mut());

    let tr = color.r() as u32;
    let tg = color.g() as u32;
    let tb = color.b() as u32;
    let ta = ((color.a() as u32) * 190) / 255;

    let ox = (pixmap.width() as i32 - arrow_sz as i32 - (6.0 * scale).round() as i32).max(0);
    let oy = (pixmap.height() as i32 - arrow_sz as i32) / 2;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let dst = pixmap.data_mut();
    let src = apm.data();

    for y in 0..arrow_sz as i32 {
        let dy = oy + y;
        if dy < 0 || dy >= ph {
            continue;
        }
        for x in 0..arrow_sz as i32 {
            let dx = ox + x;
            if dx < 0 || dx >= pw {
                continue;
            }
            let si = ((y as u32 * arrow_sz + x as u32) * 4) as usize;
            let sa = (src[si + 3] as u32 * ta) / 255;
            if sa == 0 {
                continue;
            }
            let di = ((dy as u32 * pw as u32 + dx as u32) * 4) as usize;
            let sr = (tr * sa) / 255;
            let sg = (tg * sa) / 255;
            let sb = (tb * sa) / 255;
            let inv = 255 - sa;
            dst[di] = (sr + (dst[di] as u32 * inv) / 255).min(255) as u8;
            dst[di + 1] = (sg + (dst[di + 1] as u32 * inv) / 255).min(255) as u8;
            dst[di + 2] = (sb + (dst[di + 2] as u32 * inv) / 255).min(255) as u8;
            dst[di + 3] = (sa + (dst[di + 3] as u32 * inv) / 255).min(255) as u8;
        }
    }
}


pub(super) fn draw_back_arrow(pixmap: &mut Pixmap, scale: f32, color: Color, left_pad: f32) {
    let opt = resvg::usvg::Options::default();
    let Ok(tree) = resvg::usvg::Tree::from_data(ARROW_LIST_FOLDER_SVG, &opt) else {
        return;
    };
    let arrow_sz = (11.0 * scale).round().max(8.0) as u32;
    let Some(mut apm) = Pixmap::new(arrow_sz, arrow_sz) else {
        return;
    };
    let svg_sz = tree.size();
    let sx = arrow_sz as f32 / svg_sz.width().max(1.0);
    let sy = arrow_sz as f32 / svg_sz.height().max(1.0);
    resvg::render(&tree, Transform::from_scale(sx, sy), &mut apm.as_mut());

    let tr = color.r() as u32;
    let tg = color.g() as u32;
    let tb = color.b() as u32;
    let ta = ((color.a() as u32) * 210) / 255;

    let ox = (left_pad * scale).round() as i32;
    let oy = (pixmap.height() as i32 - arrow_sz as i32) / 2;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let dst = pixmap.data_mut();
    let src = apm.data();

    for y in 0..arrow_sz as i32 {
        let dy = oy + y;
        if dy < 0 || dy >= ph {
            continue;
        }
        for x in 0..arrow_sz as i32 {
            let dx = ox + x;
            if dx < 0 || dx >= pw {
                continue;
            }
            // Espejado horizontal: leer de derecha a izquierda
            let src_x = arrow_sz - 1 - x as u32;
            let si = ((y as u32 * arrow_sz + src_x) * 4) as usize;
            let sa = (src[si + 3] as u32 * ta) / 255;
            if sa == 0 {
                continue;
            }
            let di = ((dy as u32 * pw as u32 + dx as u32) * 4) as usize;
            let sr = (tr * sa) / 255;
            let sg = (tg * sa) / 255;
            let sb = (tb * sa) / 255;
            let inv = 255 - sa;
            dst[di] = (sr + (dst[di] as u32 * inv) / 255).min(255) as u8;
            dst[di + 1] = (sg + (dst[di + 1] as u32 * inv) / 255).min(255) as u8;
            dst[di + 2] = (sb + (dst[di + 2] as u32 * inv) / 255).min(255) as u8;
            dst[di + 3] = (sa + (dst[di + 3] as u32 * inv) / 255).min(255) as u8;
        }
    }
}

pub(super) fn is_thumbnail_item(is_dir: bool, icon_path: Option<&str>, item_path: &str) -> bool {
    if is_dir {
        return false;
    }
    let Some(icon_p) = icon_path else {
        return false;
    };
    let lower_icon = icon_p.to_ascii_lowercase();
    if lower_icon.ends_with(".svg") || lower_icon.ends_with(".svgz") {
        return false;
    }
    if lower_icon.contains("/.cache/thumbnails/") {
        return true;
    }
    let lower_item = item_path.to_ascii_lowercase();
    matches!(
        Path::new(&lower_item).extension().and_then(|e| e.to_str()),
        Some(
            "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "gif"
                | "bmp"
                | "avif"
                | "tif"
                | "tiff"
                | "jxl"
                | "heic"
                | "heif"
                | "qoi"
        )
    )
}

pub(super) fn stylize_thumbnail(decoded: &crate::icons::DecodedIcon) -> crate::icons::DecodedIcon {
    let w = decoded.width;
    let h = decoded.height;
    if w < 12 || h < 12 || decoded.rgba_premul.len() != (w as usize) * (h as usize) * 4 {
        return decoded.clone();
    }

    // Detectar el rectángulo real de la foto (respetando fotos panorámicas o verticales)
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    for y in 0..h {
        let row = (y * w) as usize * 4;
        for x in 0..w {
            let a = decoded.rgba_premul[row + (x as usize) * 4 + 3];
            if a > 8 {
                if x < min_x { min_x = x; }
                if y < min_y { min_y = y; }
                if x > max_x { max_x = x; }
                if y > max_y { max_y = y; }
            }
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return decoded.clone();
    }
    let src_w = (max_x - min_x + 1) as f32;
    let src_h = (max_y - min_y + 1) as f32;
    if src_w < 8.0 || src_h < 8.0 {
        return decoded.clone();
    }

    let min_dim = w.min(h) as f32;
    let pad = (min_dim * 0.075).clamp(2.5, 6.0);
    let avail_w = (w as f32 - pad * 2.0).max(4.0);
    let avail_h = (h as f32 - pad * 2.0).max(4.0);
    let fit = (avail_w / src_w).min(avail_h / src_h).min(1.0);
    let dst_w = (src_w * fit).max(4.0);
    let dst_h = (src_h * fit).max(4.0);
    let dst_x = (w as f32 - dst_w) * 0.5;
    let dst_y = (h as f32 - dst_h) * 0.5;
    let radius = (dst_w.min(dst_h) * 0.14).clamp(2.5, 7.5);

    let Some(src_ref) = PixmapRef::from_bytes(&decoded.rgba_premul, w, h) else {
        return decoded.clone();
    };
    let Some(mut img_pm) = Pixmap::new(w, h) else {
        return decoded.clone();
    };
    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    let transform = Transform::from_translate(-(min_x as f32), -(min_y as f32))
        .post_scale(fit, fit)
        .post_translate(dst_x, dst_y);
    img_pm.draw_pixmap(0, 0, src_ref, &paint, transform, None);

    // Máscara SDF con esquinas redondeadas y antialiasing subpíxel en los 4 bordes
    let cx = dst_x + dst_w * 0.5;
    let cy = dst_y + dst_h * 0.5;
    let hx = dst_w * 0.5;
    let hy = dst_h * 0.5;
    let data = img_pm.data_mut();
    for y in 0..h {
        let py = y as f32 + 0.5;
        let qy = (py - cy).abs() - (hy - radius);
        let row = (y * w) as usize * 4;
        for x in 0..w {
            let px = x as f32 + 0.5;
            let qx = (px - cx).abs() - (hx - radius);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let inside = qx.max(qy).min(0.0);
            let dist = outside + inside - radius;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov < 0.999 {
                let idx = row + (x as usize) * 4;
                if cov <= 0.001 {
                    data[idx] = 0;
                    data[idx + 1] = 0;
                    data[idx + 2] = 0;
                    data[idx + 3] = 0;
                } else {
                    data[idx] = (data[idx] as f32 * cov).round() as u8;
                    data[idx + 1] = (data[idx + 1] as f32 * cov).round() as u8;
                    data[idx + 2] = (data[idx + 2] as f32 * cov).round() as u8;
                    data[idx + 3] = (data[idx + 3] as f32 * cov).round() as u8;
                }
            }
        }
    }

    // Sombra suave multicapa estilo macOS debajo de la miniatura redondeada
    let Some(mut out_pm) = Pixmap::new(w, h) else {
        return decoded.clone();
    };
    let s_factor = (min_dim / 64.0).clamp(0.45, 1.5);
    for &(expand, dy, alpha) in &[(2.4_f32, 1.8_f32, 14_u8), (1.3, 1.1, 22), (0.4, 0.6, 28)] {
        let e = expand * s_factor;
        let oy = dy * s_factor;
        if let Some(path) = rounded_rect_path(
            dst_x - e,
            dst_y + oy - e * 0.45,
            dst_w + e * 2.0,
            dst_h + e * 2.0,
            radius + e,
        ) {
            let mut sp = Paint { anti_alias: true, ..Default::default() };
            sp.set_color_rgba8(0, 0, 0, alpha);
            out_pm.fill_path(&path, &sp, FillRule::Winding, Transform::identity(), None);
        }
    }

    out_pm.draw_pixmap(0, 0, img_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);

    crate::icons::DecodedIcon {
        width: w,
        height: h,
        rgba_premul: out_pm.take(),
    }
}

pub(super) fn draw_pill_shadow(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, scale: f32) {
    let base_r = (h * 0.5).min(w * 0.5);
    for &(expand, dy, alpha) in &[(2.4_f32, 1.8_f32, 14_u8), (1.3, 1.1, 22), (0.4, 0.6, 26)] {
        let e = expand * scale;
        let oy = dy * scale;
        if let Some(path) = rounded_rect_path(
            x - e,
            y + oy - e * 0.45,
            w + e * 2.0,
            h + e * 2.0,
            base_r + e,
        ) {
            let mut sp = Paint { anti_alias: true, ..Default::default() };
            sp.set_color_rgba8(0, 0, 0, alpha);
            pixmap.fill_path(&path, &sp, FillRule::Winding, Transform::identity(), None);
        }
    }
}

pub(super) fn draw_circle_shadow(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, scale: f32) {
    for &(expand, dy, alpha) in &[(2.4_f32, 1.8_f32, 14_u8), (1.3, 1.1, 22), (0.4, 0.6, 26)] {
        if let Some(circle) = PathBuilder::from_circle(cx, cy + dy * scale, r + expand * scale) {
            let mut sp = Paint { anti_alias: true, ..Default::default() };
            sp.set_color_rgba8(0, 0, 0, alpha);
            pixmap.fill_path(&circle, &sp, FillRule::Winding, Transform::identity(), None);
        }
    }
}

pub(super) fn alloc_pixmap(w: u32, h: u32) -> Option<Pixmap> {
    let w = w.clamp(1, 8192);
    let h = h.clamp(1, 8192);
    let pm = Pixmap::new(w, h);
    if pm.is_none() {
        tracing::warn!(w, h, "No se pudo asignar Pixmap para stack");
    }
    pm
}
