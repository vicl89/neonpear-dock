use crate::icons::load_icon_rgba;
use std::path::Path;
use cosmic_text::{Color, FontSystem};
use dock_core::stack::{FanLayout, FanStackData, GridLayout, ListLayout};

use super::*;
use super::paint::{draw_pill, draw_more_circle, draw_text_centered, truncate_single_line, draw_grid_panel, draw_list_folder_arrow, draw_back_arrow, is_thumbnail_item, stylize_thumbnail, draw_pill_shadow, draw_circle_shadow, alloc_pixmap};

fn effective_stack_dark(is_dark: bool, custom_tint: Option<[u8; 3]>) -> bool {
    match custom_tint {
        Some([tr, tg, tb]) => {
            let lum = 0.2126 * f32::from(tr) + 0.7152 * f32::from(tg) + 0.0722 * f32::from(tb);
            lum < 140.0
        }
        None => is_dark,
    }
}

impl FanStackPipeline {
    /// Hornea las texturas solo si cambió la carpeta, el tamaño de ícono o el tema.
    /// En animación y hover solo actualiza uniforms (0 CPU, 60+ fps).
    #[allow(clippy::too_many_arguments)]
    pub fn update_fan(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        font_system: &mut FontSystem,
        data: &FanStackData,
        layout: &FanLayout,
        canvas_w: u32,
        canvas_h: u32,
        scale: f32,
        hovered_slot: Option<usize>,
        hover_more: bool,
        is_dark: bool,
        custom_tint: Option<[u8; 3]>,
        opacity: f32,
    ) {
        let icon_px = layout
            .slots
            .first()
            .map_or(48, |s| (s.icon_size * scale).round().max(32.0) as u32);
        self.grid_bg = None;
        let key = (data.folder_path.clone(), icon_px, is_dark, 0u8, custom_tint, 0u8);

        if self.baked_key.as_ref() != Some(&key) || self.baked_slots.len() != data.items.len() {
            self.baked_slots.clear();
            let eff_dark = effective_stack_dark(is_dark, custom_tint);
            let text_color = if eff_dark {
                Color::rgba(242, 242, 248, 245)
            } else {
                Color::rgba(28, 30, 38, 245)
            };

            let fan_pad_u = (5.0 * scale).ceil() as u32;
            let fan_pad = fan_pad_u as f32;
            for (item, slot) in data.items.iter().zip(layout.slots.iter()) {
                let raw = load_icon_rgba(item.icon_path.as_deref().map(Path::new), icon_px);
                let decoded = if is_thumbnail_item(item.is_dir, item.icon_path.as_deref(), &item.path) {
                    stylize_thumbnail(&raw)
                } else {
                    raw
                };
                let icon_sprite =
                    self.upload_sprite(device, queue, decoded.width, decoded.height, &decoded.rgba_premul);

                let pw = (slot.label_w * scale).ceil().max(16.0) as u32;
                let ph = (slot.label_h * scale).ceil().max(12.0) as u32;
                let tw = pw + fan_pad_u * 2;
                let th = ph + fan_pad_u * 2;
                let Some(mut pm) = alloc_pixmap(tw, th) else { return; };
                draw_pill_shadow(&mut pm, fan_pad, fan_pad, pw as f32, ph as f32, scale);
                draw_pill(&mut pm, fan_pad, fan_pad, pw as f32, ph as f32, eff_dark, custom_tint);
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut pm,
                    &truncate_single_line(&item.name, 34),
                    fan_pad + 10.0 * scale,
                    fan_pad,
                    (pw as f32 - 16.0 * scale).max(12.0),
                    ph as f32,
                    15.4 * scale,
                    text_color,
                    self.text_style,
                );
                let label_sprite = self.upload_sprite(device, queue, tw, th, pm.data());
                self.baked_slots.push(BakedSlot {
                    icon: icon_sprite,
                    label: label_sprite,
                });
            }

            if let (Some([_, _]), Some([_, _, lw, lh]), Some(label)) = (
                layout.more_button_center,
                layout.more_label_rect,
                layout.more_label_text.as_deref(),
            ) {
                let d = (layout.more_button_radius * 2.0 * scale).ceil().max(24.0) as u32;
                let cd = d + fan_pad_u * 2;
                let Some(mut cpm) = alloc_pixmap(cd, cd) else { return; };
                draw_circle_shadow(&mut cpm, cd as f32 * 0.5, cd as f32 * 0.5, d as f32 * 0.48, scale);
                draw_more_circle(&mut cpm, cd as f32 * 0.5, cd as f32 * 0.5, d as f32 * 0.48, is_dark, custom_tint);
                self.more_circle = Some(self.upload_sprite(device, queue, cd, cd, cpm.data()));

                let pw = (lw * scale).ceil().max(24.0) as u32;
                let ph = (lh * scale).ceil().max(12.0) as u32;
                let tw = pw + fan_pad_u * 2;
                let th = ph + fan_pad_u * 2;
                let Some(mut lpm) = alloc_pixmap(tw, th) else { return; };
                draw_pill_shadow(&mut lpm, fan_pad, fan_pad, pw as f32, ph as f32, scale);
                draw_pill(&mut lpm, fan_pad, fan_pad, pw as f32, ph as f32, eff_dark, custom_tint);
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut lpm,
                    label,
                    fan_pad + 8.0 * scale,
                    fan_pad,
                    (pw as f32 - 16.0 * scale).max(12.0),
                    ph as f32,
                    12.0 * scale,
                    text_color,
                    self.text_style,
                );
                self.more_label = Some(self.upload_sprite(device, queue, tw, th, lpm.data()));
            } else {
                self.more_circle = None;
                self.more_label = None;
            }
            self.baked_key = Some(key);
        }

        let res = [canvas_w.max(1) as f32, canvas_h.max(1) as f32];
        let hover_tint = [0.25, 0.52, 0.96, 0.65];
        let no_tint = [0.0; 4];

        for (i, (baked, slot)) in self.baked_slots.iter().zip(layout.slots.iter()).enumerate() {
            let is_hov = hovered_slot == Some(i);
            let zoom = if is_hov { 1.12 } else { 1.0 };

            let icon_u = QuadUniform {
                center: [
                    (slot.icon_x + slot.icon_size * 0.5) * scale,
                    (slot.icon_y + slot.icon_size * 0.5) * scale,
                ],
                size: [slot.icon_size * scale * zoom, slot.icon_size * scale * zoom],
                resolution: res,
                angle_rad: slot.angle_rad,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&baked.icon.uniform_buffer, 0, bytemuck::bytes_of(&icon_u));

            let fan_pad_px = (5.0 * scale).ceil();
            let label_u = QuadUniform {
                center: [
                    (slot.label_x + slot.label_w * 0.5) * scale,
                    (slot.label_y + slot.label_h * 0.5) * scale,
                ],
                size: [
                    slot.label_w * scale + fan_pad_px * 2.0,
                    slot.label_h * scale + fan_pad_px * 2.0,
                ],
                resolution: res,
                angle_rad: slot.angle_rad,
                opacity,
                tint: if is_hov { hover_tint } else { no_tint },
            };
            queue.write_buffer(&baked.label.uniform_buffer, 0, bytemuck::bytes_of(&label_u));
        }

        let fan_pad_px = (5.0 * scale).ceil();
        if let (Some([cx, cy]), Some(ref circle)) = (layout.more_button_center, &self.more_circle) {
            let zoom = if hover_more { 1.1 } else { 1.0 };
            let d = (layout.more_button_radius * 2.0 * scale + fan_pad_px * 2.0) * zoom;
            let u = QuadUniform {
                center: [cx * scale, cy * scale],
                size: [d, d],
                resolution: res,
                angle_rad: layout.more_angle_rad,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&circle.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let (Some([lx, ly, lw, lh]), Some(ref label)) = (layout.more_label_rect, &self.more_label) {
            let u = QuadUniform {
                center: [(lx + lw * 0.5) * scale, (ly + lh * 0.5) * scale],
                size: [lw * scale + fan_pad_px * 2.0, lh * scale + fan_pad_px * 2.0],
                resolution: res,
                angle_rad: layout.more_angle_rad,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&label.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        self.visible = opacity > 0.001;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_grid(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        font_system: &mut FontSystem,
        data: &FanStackData,
        layout: &GridLayout,
        canvas_w: u32,
        canvas_h: u32,
        scale: f32,
        hovered_slot: Option<usize>,
        hover_more: bool,
        hover_back: bool,
        is_dark: bool,
        custom_tint: Option<[u8; 3]>,
        glass_opacity: f32,
        opacity: f32,
    ) {
        let icon_px = layout
            .slots
            .first()
            .map_or((54.0 * scale).round() as u32, |s| (s.icon_rect[2] * scale).round().max(32.0) as u32);
        let alpha_u8 = (glass_opacity.clamp(0.35, 0.92) * 255.0).round() as u8;
        let mode_tag = 1u8 + u8::from(layout.back_button_rect.is_some()) * 10;
        let key = (data.folder_path.clone(), icon_px, is_dark, mode_tag, custom_tint, alpha_u8);

        if self.baked_key.as_ref() != Some(&key) || self.baked_slots.len() != data.items.len() {
            self.baked_slots.clear();
            let eff_dark = effective_stack_dark(is_dark, custom_tint);
            let text_color = if eff_dark {
                Color::rgba(242, 242, 248, 245)
            } else {
                Color::rgba(28, 30, 38, 245)
            };
            let title_color = if eff_dark {
                Color::rgba(225, 228, 238, 235)
            } else {
                Color::rgba(45, 48, 58, 235)
            };

            // 1. Fondo del popover + título centrado
            let [bx, by, bw, bh] = layout.box_rect;
            let pad = 10.0_f32;
            let bg_w = ((bw + pad * 2.0) * scale).ceil().max(32.0) as u32;
            let bg_h = ((bh + pad * 2.0) * scale).ceil().max(32.0) as u32;
            let Some(mut bg_pm) = alloc_pixmap(bg_w, bg_h) else { return; };
            draw_grid_panel(
                &mut bg_pm,
                pad * scale,
                pad * scale,
                bw * scale,
                bh * scale,
                (layout.arrow_tip[0] - bx + pad) * scale,
                (layout.arrow_tip[1] - by + pad) * scale,
                layout.position,
                14.0 * scale,
                eff_dark,
                custom_tint,
                alpha_u8,
            );
            let title_x_offset = if let Some([_, _, brw, _]) = layout.back_button_rect {
                12.0 + brw + 10.0
            } else {
                16.0
            };
            draw_text_centered(
                font_system,
                &mut self.swash_cache,
                &mut bg_pm,
                &truncate_single_line(&data.folder_name, 30),
                (pad + title_x_offset) * scale,
                (pad + 4.0) * scale,
                (bw - title_x_offset - 16.0).max(20.0) * scale,
                (layout.header_rect[3]).max(16.0) * scale,
                17.0 * scale,
                title_color,
                self.text_style,
            );
            self.grid_bg = Some(self.upload_sprite(device, queue, bg_w, bg_h, bg_pm.data()));

            // Botón "Atrás" con flecha SVG espejada en cabecera si estamos en subcarpeta
            if let Some([_, _, brw, brh]) = layout.back_button_rect {
                let bpw = (brw * scale).ceil().max(24.0) as u32;
                let bph = (brh * scale).ceil().max(16.0) as u32;
                let Some(mut bpm) = alloc_pixmap(bpw, bph) else { return; };
                draw_back_arrow(&mut bpm, scale, text_color, 5.0);
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut bpm,
                    &layout.back_button_label,
                    21.0 * scale,
                    0.0,
                    (bpw as f32 - 24.0 * scale).max(10.0),
                    bph as f32,
                    14.5 * scale,
                    text_color,
                    self.text_style,
                );
                self.back_button = Some(self.upload_sprite(device, queue, bpw, bph, bpm.data()));
            } else {
                self.back_button = None;
            }

            // 2. Íconos y etiquetas de cada celda
            for (item, slot) in data.items.iter().zip(layout.slots.iter()) {
                let raw = load_icon_rgba(item.icon_path.as_deref().map(Path::new), icon_px);
                let decoded = if is_thumbnail_item(item.is_dir, item.icon_path.as_deref(), &item.path) {
                    stylize_thumbnail(&raw)
                } else {
                    raw
                };
                let icon_sprite = self.upload_sprite(
                    device,
                    queue,
                    decoded.width,
                    decoded.height,
                    &decoded.rgba_premul,
                );

                let pw = (slot.label_rect[2] * scale).ceil().max(16.0) as u32;
                let ph = (slot.label_rect[3] * scale).ceil().max(12.0) as u32;
                let Some(mut pm) = alloc_pixmap(pw, ph) else { return; };
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut pm,
                    &truncate_single_line(&item.name, 16),
                    2.0 * scale,
                    0.0,
                    (pw as f32 - 4.0 * scale).max(10.0),
                    ph as f32,
                    14.2 * scale,
                    text_color,
                    self.text_style,
                );
                let label_sprite = self.upload_sprite(device, queue, pw, ph, pm.data());
                self.baked_slots.push(BakedSlot {
                    icon: icon_sprite,
                    label: label_sprite,
                });
            }

            // 3. Botón final "Abrir en gestor de archivos"
            let d = (layout.open_button_slot.icon_rect[2] * scale).ceil().max(24.0) as u32;
            let Some(mut cpm) = alloc_pixmap(d, d) else { return; };
            draw_more_circle(&mut cpm, d as f32 * 0.5, d as f32 * 0.5, d as f32 * 0.46, is_dark, custom_tint);
            self.more_circle = Some(self.upload_sprite(device, queue, d, d, cpm.data()));

            let pw = (layout.open_button_slot.label_rect[2] * scale).ceil().max(24.0) as u32;
            let ph = (layout.open_button_slot.label_rect[3] * scale).ceil().max(12.0) as u32;
            let Some(mut lpm) = alloc_pixmap(pw, ph) else { return; };
            draw_text_centered(
                font_system,
                &mut self.swash_cache,
                &mut lpm,
                &truncate_single_line(&layout.open_button_label, 16),
                2.0 * scale,
                0.0,
                (pw as f32 - 4.0 * scale).max(10.0),
                ph as f32,
                14.2 * scale,
                text_color,
                self.text_style,
            );
            self.more_label = Some(self.upload_sprite(device, queue, pw, ph, lpm.data()));
            self.baked_key = Some(key);
        }

        let res = [canvas_w.max(1) as f32, canvas_h.max(1) as f32];
        let hover_tint = [0.25, 0.52, 0.96, 0.55];
        let no_tint = [0.0; 4];

        if let Some(ref bg) = self.grid_bg {
            let [bx, by, bw, bh] = layout.box_rect;
            let pad = 10.0_f32;
            let u = QuadUniform {
                center: [(bx + bw * 0.5) * scale, (by + bh * 0.5) * scale],
                size: [(bw + pad * 2.0) * scale, (bh + pad * 2.0) * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&bg.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        for (i, (baked, slot)) in self.baked_slots.iter().zip(layout.slots.iter()).enumerate() {
            let is_hov = hovered_slot == Some(i);
            let zoom = if is_hov { 1.08 } else { 1.0 };

            let [ix, iy, iw, ih] = slot.icon_rect;
            let icon_u = QuadUniform {
                center: [(ix + iw * 0.5) * scale, (iy + ih * 0.5) * scale],
                size: [iw * scale * zoom, ih * scale * zoom],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&baked.icon.uniform_buffer, 0, bytemuck::bytes_of(&icon_u));

            let [lx, ly, lw, lh] = slot.label_rect;
            let label_u = QuadUniform {
                center: [(lx + lw * 0.5) * scale, (ly + lh * 0.5) * scale],
                size: [lw * scale, lh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if is_hov { hover_tint } else { no_tint },
            };
            queue.write_buffer(&baked.label.uniform_buffer, 0, bytemuck::bytes_of(&label_u));
        }

        if let Some(ref circle) = self.more_circle {
            let zoom = if hover_more { 1.08 } else { 1.0 };
            let [ix, iy, iw, ih] = layout.open_button_slot.icon_rect;
            let u = QuadUniform {
                center: [(ix + iw * 0.5) * scale, (iy + ih * 0.5) * scale],
                size: [iw * scale * zoom, ih * scale * zoom],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&circle.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let Some(ref label) = self.more_label {
            let [lx, ly, lw, lh] = layout.open_button_slot.label_rect;
            let u = QuadUniform {
                center: [(lx + lw * 0.5) * scale, (ly + lh * 0.5) * scale],
                size: [lw * scale, lh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&label.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let (Some(ref back), Some([bx, by, bw, bh])) = (&self.back_button, layout.back_button_rect) {
            let u = QuadUniform {
                center: [(bx + bw * 0.5) * scale, (by + bh * 0.5) * scale],
                size: [bw * scale, bh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_back { hover_tint } else { no_tint },
            };
            queue.write_buffer(&back.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        self.visible = opacity > 0.001;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_list(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        font_system: &mut FontSystem,
        data: &FanStackData,
        layout: &ListLayout,
        canvas_w: u32,
        canvas_h: u32,
        scale: f32,
        hovered_slot: Option<usize>,
        hover_more: bool,
        hover_back: bool,
        is_dark: bool,
        custom_tint: Option<[u8; 3]>,
        glass_opacity: f32,
        opacity: f32,
    ) {
        let icon_px = (22.0 * scale).round().max(18.0) as u32;
        let alpha_u8 = (glass_opacity.clamp(0.35, 0.92) * 255.0).round() as u8;
        let mode_tag = 2u8 + u8::from(layout.back_row_rect.is_some()) * 10;
        let key = (data.folder_path.clone(), icon_px, is_dark, mode_tag, custom_tint, alpha_u8);

        if self.baked_key.as_ref() != Some(&key) || self.baked_slots.len() != data.items.len() {
            self.baked_slots.clear();
            let eff_dark = effective_stack_dark(is_dark, custom_tint);
            let text_color = if eff_dark {
                Color::rgba(242, 242, 248, 245)
            } else {
                Color::rgba(28, 30, 38, 245)
            };

            // 1. Fondo del popover + línea separadora inferior
            let [bx, by, bw, bh] = layout.box_rect;
            let pad = 10.0_f32;
            let bg_w = ((bw + pad * 2.0) * scale).ceil().max(32.0) as u32;
            let bg_h = ((bh + pad * 2.0) * scale).ceil().max(32.0) as u32;
            let Some(mut bg_pm) = alloc_pixmap(bg_w, bg_h) else { return; };
            draw_grid_panel(
                &mut bg_pm,
                pad * scale,
                pad * scale,
                bw * scale,
                bh * scale,
                (layout.arrow_tip[0] - bx + pad) * scale,
                (layout.arrow_tip[1] - by + pad) * scale,
                layout.position,
                12.0 * scale,
                eff_dark,
                custom_tint,
                alpha_u8,
            );

            // Separador horizontal sobre el botón inferior
            let sep_y = (layout.separator_y - by + pad) * scale;
            let mut sep_pb = resvg::tiny_skia::PathBuilder::new();
            sep_pb.move_to((pad + 10.0) * scale, sep_y);
            sep_pb.line_to((pad + bw - 10.0) * scale, sep_y);
            if let Some(sep_path) = sep_pb.finish() {
                let mut sep_paint = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
                sep_paint.set_color(if eff_dark {
                    resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 34)
                } else {
                    resvg::tiny_skia::Color::from_rgba8(0, 0, 0, 28)
                });
                let stroke = resvg::tiny_skia::Stroke {
                    width: (1.0 * scale).max(1.0),
                    ..Default::default()
                };
                bg_pm.stroke_path(
                    &sep_path,
                    &sep_paint,
                    &stroke,
                    resvg::tiny_skia::Transform::identity(),
                    None,
                );
            }
            // Separador horizontal debajo del botón "‹ Atrás" si aplica
            if let Some(top_sep) = layout.top_separator_y {
                let tsep_y = (top_sep - by + pad) * scale;
                let mut tsep_pb = resvg::tiny_skia::PathBuilder::new();
                tsep_pb.move_to((pad + 10.0) * scale, tsep_y);
                tsep_pb.line_to((pad + bw - 10.0) * scale, tsep_y);
                if let Some(tsep_path) = tsep_pb.finish() {
                    let mut tsep_paint = resvg::tiny_skia::Paint { anti_alias: true, ..Default::default() };
                    tsep_paint.set_color(if is_dark {
                        resvg::tiny_skia::Color::from_rgba8(255, 255, 255, 34)
                    } else {
                        resvg::tiny_skia::Color::from_rgba8(0, 0, 0, 28)
                    });
                    let stroke = resvg::tiny_skia::Stroke {
                        width: (1.0 * scale).max(1.0),
                        ..Default::default()
                    };
                    bg_pm.stroke_path(
                        &tsep_path,
                        &tsep_paint,
                        &stroke,
                        resvg::tiny_skia::Transform::identity(),
                        None,
                    );
                }
            }

            self.grid_bg = Some(self.upload_sprite(device, queue, bg_w, bg_h, bg_pm.data()));

            // Botón "Atrás" superior con flecha SVG espejada si estamos en subcarpeta
            if let Some([_, _, brw, brh]) = layout.back_row_rect {
                let bpw = (brw * scale).ceil().max(24.0) as u32;
                let bph = (brh * scale).ceil().max(16.0) as u32;
                let Some(mut bpm) = alloc_pixmap(bpw, bph) else { return; };
                draw_back_arrow(&mut bpm, scale, text_color, 8.0);
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut bpm,
                    &layout.back_button_label,
                    25.0 * scale,
                    0.0,
                    (bpw as f32 - 30.0 * scale).max(10.0),
                    bph as f32,
                    14.2 * scale,
                    text_color,
                    self.text_style,
                );
                self.back_button = Some(self.upload_sprite(device, queue, bpw, bph, bpm.data()));
            } else {
                self.back_button = None;
            }

            // 2. Filas (ícono pequeño + etiqueta)
            for (item, slot) in data.items.iter().zip(layout.slots.iter()) {
                let raw = load_icon_rgba(item.icon_path.as_deref().map(Path::new), icon_px);
                let decoded = if is_thumbnail_item(item.is_dir, item.icon_path.as_deref(), &item.path) {
                    stylize_thumbnail(&raw)
                } else {
                    raw
                };
                let icon_sprite = self.upload_sprite(
                    device,
                    queue,
                    decoded.width,
                    decoded.height,
                    &decoded.rgba_premul,
                );

                let pw = (slot.label_rect[2] * scale).ceil().max(16.0) as u32;
                let ph = (slot.label_rect[3] * scale).ceil().max(12.0) as u32;
                let Some(mut pm) = alloc_pixmap(pw, ph) else { return; };
                let display_name = truncate_single_line(&item.name, if item.is_dir { 26 } else { 32 });
                let right_reserve = if item.is_dir { 22.0 * scale } else { 8.0 * scale };
                draw_text_centered(
                    font_system,
                    &mut self.swash_cache,
                    &mut pm,
                    &display_name,
                    4.0 * scale,
                    0.0,
                    (pw as f32 - right_reserve).max(10.0),
                    ph as f32,
                    14.2 * scale,
                    text_color,
                    self.text_style,
                );
                if item.is_dir {
                    draw_list_folder_arrow(&mut pm, scale, text_color);
                }
                let label_sprite = self.upload_sprite(device, queue, pw, ph, pm.data());
                self.baked_slots.push(BakedSlot {
                    icon: icon_sprite,
                    label: label_sprite,
                });
            }

            // 3. Fila inferior "Abrir en gestor de archivos"
            self.more_circle = None;
            let pw = (layout.open_row_rect[2] * scale).ceil().max(24.0) as u32;
            let ph = (layout.open_row_rect[3] * scale).ceil().max(12.0) as u32;
            let Some(mut lpm) = alloc_pixmap(pw, ph) else { return; };
            draw_text_centered(
                font_system,
                &mut self.swash_cache,
                &mut lpm,
                &truncate_single_line(&layout.open_button_label, 32),
                6.0 * scale,
                0.0,
                (pw as f32 - 12.0 * scale).max(10.0),
                ph as f32,
                15.4 * scale,
                text_color,
                self.text_style,
            );
            self.more_label = Some(self.upload_sprite(device, queue, pw, ph, lpm.data()));
            self.baked_key = Some(key);
        }

        let res = [canvas_w.max(1) as f32, canvas_h.max(1) as f32];
        let hover_tint = [0.25, 0.52, 0.96, 0.55];
        let no_tint = [0.0; 4];

        if let Some(ref bg) = self.grid_bg {
            let [bx, by, bw, bh] = layout.box_rect;
            let pad = 10.0_f32;
            let u = QuadUniform {
                center: [(bx + bw * 0.5) * scale, (by + bh * 0.5) * scale],
                size: [(bw + pad * 2.0) * scale, (bh + pad * 2.0) * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&bg.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        for (i, (baked, slot)) in self.baked_slots.iter().zip(layout.slots.iter()).enumerate() {
            let is_hov = hovered_slot == Some(i);

            let [ix, iy, iw, ih] = slot.icon_rect;
            let icon_u = QuadUniform {
                center: [(ix + iw * 0.5) * scale, (iy + ih * 0.5) * scale],
                size: [iw * scale, ih * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: no_tint,
            };
            queue.write_buffer(&baked.icon.uniform_buffer, 0, bytemuck::bytes_of(&icon_u));

            let [lx, ly, lw, lh] = slot.label_rect;
            let label_u = QuadUniform {
                center: [(lx + lw * 0.5) * scale, (ly + lh * 0.5) * scale],
                size: [lw * scale, lh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if is_hov { hover_tint } else { no_tint },
            };
            queue.write_buffer(&baked.label.uniform_buffer, 0, bytemuck::bytes_of(&label_u));
        }

        if let Some(ref label) = self.more_label {
            let [rx, ry, rw, rh] = layout.open_row_rect;
            let u = QuadUniform {
                center: [(rx + rw * 0.5) * scale, (ry + rh * 0.5) * scale],
                size: [rw * scale, rh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_more { hover_tint } else { no_tint },
            };
            queue.write_buffer(&label.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }
        if let (Some(ref back), Some([bx, by, bw, bh])) = (&self.back_button, layout.back_row_rect) {
            let u = QuadUniform {
                center: [(bx + bw * 0.5) * scale, (by + bh * 0.5) * scale],
                size: [bw * scale, bh * scale],
                resolution: res,
                angle_rad: 0.0,
                opacity,
                tint: if hover_back { hover_tint } else { no_tint },
            };
            queue.write_buffer(&back.uniform_buffer, 0, bytemuck::bytes_of(&u));
        }

        self.visible = opacity > 0.001;
    }
}
