use crate::DockPosition;

pub const PREVIEW_CARD_W: f32 = 252.0;
pub const PREVIEW_CARD_H: f32 = 187.0;
pub const PREVIEW_SCALE_MIN: f32 = 1.0;
pub const PREVIEW_SCALE_MAX: f32 = 1.6;
pub const PREVIEW_SCALE_DEFAULT: f32 = 1.0;
pub const PREVIEW_CARD_GAP: f32 = 10.0;
pub const PREVIEW_PAD: f32 = 10.0;
pub const PREVIEW_GAP_FROM_PILL: f32 = 10.0;
pub const PREVIEW_CLOSE_SIZE: f32 = 18.0;
pub const PREVIEW_HEADER_H: f32 = 30.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewWindowItem {
    pub id: u64,
    pub uuid: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}

#[derive(Debug, Clone)]
pub struct PreviewThumbnail {
    pub width: u32,
    pub height: u32,
    /// Píxeles RGBA8888 con alfa premultiplicado.
    pub rgba_premul: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PreviewCardSlot {
    pub window_id: u64,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
    /// `[x, y, w, h]` de la tarjeta en coordenadas lógicas del lienzo.
    pub rect: [f32; 4],
    /// `[x, y, w, h]` del botón cerrar `×`.
    pub close_rect: [f32; 4],
    /// `[x, y, w, h]` del recuadro donde se dibuja la miniatura.
    pub thumb_rect: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct PreviewLayout {
    pub app_name: String,
    /// `[x, y, w, h]` de la caja contenedora en coordenadas lógicas del lienzo.
    pub box_rect: [f32; 4],
    pub cards: Vec<PreviewCardSlot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewHit {
    Card(usize),
    Close(usize),
}

impl PreviewLayout {
    pub fn compute(
        app_name: String,
        windows: &[PreviewWindowItem],
        anchor_axis: f32,
        pill_rect: [f32; 4],
        canvas_size: (u32, u32),
        position: DockPosition,
        preview_scale: f32,
    ) -> Option<Self> {
        if windows.is_empty() {
            return None;
        }
        let cw = canvas_size.0 as f32;
        let ch = canvas_size.1 as f32;
        let visible = windows.len().min(6);
        let vertical_stack = position.is_vertical();
        let ps = if preview_scale.is_finite() {
            preview_scale.clamp(PREVIEW_SCALE_MIN, PREVIEW_SCALE_MAX)
        } else {
            PREVIEW_SCALE_DEFAULT
        };
        let scaled_card_w = (PREVIEW_CARD_W * ps).round();
        let scaled_card_h = (PREVIEW_CARD_H * ps).round();

        let (card_w, card_h, box_w, box_h) = if vertical_stack {
            let max_h = (ch - 24.0).max(scaled_card_h + PREVIEW_PAD * 2.0);
            let ch_card = ((max_h
                - PREVIEW_PAD * 2.0
                - (visible.saturating_sub(1) as f32) * PREVIEW_CARD_GAP)
                / (visible as f32))
                .clamp(112.0, scaled_card_h);
            let w = scaled_card_w + PREVIEW_PAD * 2.0;
            let h = PREVIEW_PAD * 2.0
                + (visible as f32) * ch_card
                + (visible.saturating_sub(1) as f32) * PREVIEW_CARD_GAP;
            (scaled_card_w, ch_card, w, h)
        } else {
            let max_w = (cw - 24.0).max(scaled_card_w + PREVIEW_PAD * 2.0);
            let cw_card = ((max_w
                - PREVIEW_PAD * 2.0
                - (visible.saturating_sub(1) as f32) * PREVIEW_CARD_GAP)
                / (visible as f32))
                .clamp(144.0, scaled_card_w);
            let w = PREVIEW_PAD * 2.0
                + (visible as f32) * cw_card
                + (visible.saturating_sub(1) as f32) * PREVIEW_CARD_GAP;
            let h = scaled_card_h + PREVIEW_PAD * 2.0;
            (cw_card, scaled_card_h, w, h)
        };

        let [px, py, pw, ph] = pill_rect;
        let (bx, by) = match position {
            DockPosition::Bottom => {
                let x = (anchor_axis - box_w * 0.5).clamp(12.0, (cw - box_w - 12.0).max(12.0));
                let y = (py - PREVIEW_GAP_FROM_PILL - box_h).max(8.0);
                (x, y)
            }
            DockPosition::Top => {
                let x = (anchor_axis - box_w * 0.5).clamp(12.0, (cw - box_w - 12.0).max(12.0));
                let y = (py + ph + PREVIEW_GAP_FROM_PILL).min((ch - box_h - 8.0).max(8.0));
                (x, y)
            }
            DockPosition::Left => {
                let x = (px + pw + PREVIEW_GAP_FROM_PILL).min((cw - box_w - 8.0).max(8.0));
                let y = (anchor_axis - box_h * 0.5).clamp(12.0, (ch - box_h - 12.0).max(12.0));
                (x, y)
            }
            DockPosition::Right => {
                let x = (px - PREVIEW_GAP_FROM_PILL - box_w).max(8.0);
                let y = (anchor_axis - box_h * 0.5).clamp(12.0, (ch - box_h - 12.0).max(12.0));
                (x, y)
            }
        };

        let mut cards = Vec::with_capacity(visible);
        for (i, w) in windows.iter().take(visible).enumerate() {
            let (cx, cy) = if vertical_stack {
                (
                    bx + PREVIEW_PAD,
                    by + PREVIEW_PAD + (i as f32) * (card_h + PREVIEW_CARD_GAP),
                )
            } else {
                (
                    bx + PREVIEW_PAD + (i as f32) * (card_w + PREVIEW_CARD_GAP),
                    by + PREVIEW_PAD,
                )
            };
            let close_rect = [
                cx + card_w - PREVIEW_CLOSE_SIZE - 6.0,
                cy + 6.0,
                PREVIEW_CLOSE_SIZE,
                PREVIEW_CLOSE_SIZE,
            ];
            let thumb_rect = [
                cx + 6.0,
                cy + PREVIEW_HEADER_H,
                (card_w - 12.0).max(16.0),
                (card_h - PREVIEW_HEADER_H - 6.0).max(16.0),
            ];
            cards.push(PreviewCardSlot {
                window_id: w.id,
                title: w.title.clone(),
                active: w.active,
                minimized: w.minimized,
                rect: [cx, cy, card_w, card_h],
                close_rect,
                thumb_rect,
            });
        }

        Some(Self {
            app_name,
            box_rect: [bx, by, box_w, box_h],
            cards,
        })
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        let [bx, by, bw, bh] = self.box_rect;
        x >= bx && x <= bx + bw && y >= by && y <= by + bh
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<PreviewHit> {
        for (i, card) in self.cards.iter().enumerate() {
            let [cx, cy, cw, ch] = card.close_rect;
            if x >= cx && x <= cx + cw && y >= cy && y <= cy + ch {
                return Some(PreviewHit::Close(i));
            }
            let [rx, ry, rw, rh] = card.rect;
            if x >= rx && x <= rx + rw && y >= ry && y <= ry + rh {
                return Some(PreviewHit::Card(i));
            }
        }
        None
    }
}

#[cfg(test)]
mod preview_layout_tests {
    use super::*;

    fn sample_windows(count: usize) -> Vec<PreviewWindowItem> {
        (0..count)
            .map(|i| PreviewWindowItem {
                id: (i + 1) as u64,
                uuid: format!("win-{i}"),
                title: format!("Window {i}"),
                active: i == 0,
                minimized: false,
            })
            .collect()
    }

    #[test]
    fn compute_returns_none_when_windows_empty() {
        let layout = PreviewLayout::compute(
            "Firefox".to_string(),
            &[],
            500.0,
            [300.0, 900.0, 400.0, 64.0],
            (1920, 1080),
            DockPosition::Bottom,
            1.0,
        );
        assert!(layout.is_none());
    }

    #[test]
    fn compute_caps_visible_cards_at_six() {
        let windows = sample_windows(9);
        let layout = PreviewLayout::compute(
            "Dolphin".to_string(),
            &windows,
            960.0,
            [600.0, 990.0, 720.0, 64.0],
            (1920, 1080),
            DockPosition::Bottom,
            1.0,
        )
        .expect("debe calcular layout");
        assert_eq!(layout.cards.len(), 6);
    }

    #[test]
    fn compute_places_box_and_stacks_cards_per_dock_position() {
        let windows = sample_windows(2);

        let bottom = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            600.0,
            [400.0, 900.0, 400.0, 64.0],
            (1280, 1000),
            DockPosition::Bottom,
            1.0,
        )
        .unwrap();
        assert!(bottom.box_rect[1] + bottom.box_rect[3] <= 900.0);
        assert!(bottom.cards[1].rect[0] > bottom.cards[0].rect[0]);

        let top = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            600.0,
            [400.0, 12.0, 400.0, 64.0],
            (1280, 1000),
            DockPosition::Top,
            1.0,
        )
        .unwrap();
        assert!(top.box_rect[1] >= 12.0 + 64.0);

        let left = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            500.0,
            [12.0, 300.0, 64.0, 400.0],
            (1280, 1000),
            DockPosition::Left,
            1.0,
        )
        .unwrap();
        assert!(left.box_rect[0] >= 12.0 + 64.0);
        assert!(left.cards[1].rect[1] > left.cards[0].rect[1]);

        let right = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            500.0,
            [1200.0, 300.0, 64.0, 400.0],
            (1280, 1000),
            DockPosition::Right,
            1.0,
        )
        .unwrap();
        assert!(right.box_rect[0] + right.box_rect[2] <= 1200.0);
        assert!(right.cards[1].rect[1] > right.cards[0].rect[1]);
    }

    #[test]
    fn hit_test_prioritizes_close_button_over_card_and_rejects_outside() {
        let windows = sample_windows(2);
        let layout = PreviewLayout::compute(
            "Kitty".to_string(),
            &windows,
            640.0,
            [440.0, 900.0, 400.0, 64.0],
            (1280, 1000),
            DockPosition::Bottom,
            1.0,
        )
        .unwrap();

        let c0 = &layout.cards[0];
        let close_cx = c0.close_rect[0] + c0.close_rect[2] * 0.5;
        let close_cy = c0.close_rect[1] + c0.close_rect[3] * 0.5;
        assert_eq!(layout.hit_test(close_cx, close_cy), Some(PreviewHit::Close(0)));
        assert!(layout.contains(close_cx, close_cy));

        let c1 = &layout.cards[1];
        let thumb_cx = c1.thumb_rect[0] + c1.thumb_rect[2] * 0.5;
        let thumb_cy = c1.thumb_rect[1] + c1.thumb_rect[3] * 0.5;
        assert_eq!(layout.hit_test(thumb_cx, thumb_cy), Some(PreviewHit::Card(1)));

        assert_eq!(layout.hit_test(0.0, 0.0), None);
        assert!(!layout.contains(0.0, 0.0));
    }

    #[test]
    fn compute_clamps_horizontal_box_within_canvas_margins() {
        let windows = sample_windows(2);
        let left_edge = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            0.0,
            [0.0, 900.0, 400.0, 64.0],
            (1280, 1000),
            DockPosition::Bottom,
            1.0,
        )
        .unwrap();
        assert!(left_edge.box_rect[0] >= 12.0);

        let right_edge = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            1280.0,
            [880.0, 900.0, 400.0, 64.0],
            (1280, 1000),
            DockPosition::Bottom,
            1.0,
        )
        .unwrap();
        assert!(right_edge.box_rect[0] + right_edge.box_rect[2] <= 1280.0 - 12.0 + 0.01);
    }

    #[test]
    fn compute_uses_larger_default_base_and_scales_up_to_160_percent() {
        let windows = sample_windows(1);
        let base = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            640.0,
            [440.0, 900.0, 400.0, 64.0],
            (1920, 1080),
            DockPosition::Bottom,
            PREVIEW_SCALE_DEFAULT,
        )
        .unwrap();
        assert_eq!(base.cards[0].rect[2], 252.0);
        assert_eq!(base.cards[0].rect[3], 187.0);

        let big = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            640.0,
            [440.0, 900.0, 400.0, 64.0],
            (1920, 1080),
            DockPosition::Bottom,
            PREVIEW_SCALE_MAX,
        )
        .unwrap();
        assert!(big.cards[0].rect[2] > base.cards[0].rect[2] * 1.55);
        assert!(big.cards[0].rect[3] > base.cards[0].rect[3] * 1.55);
        assert!(big.cards[0].thumb_rect[3] > base.cards[0].thumb_rect[3]);

        // Valores fuera de rango o NaN se acotan con seguridad
        let clamped = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            640.0,
            [440.0, 900.0, 400.0, 64.0],
            (1920, 1080),
            DockPosition::Bottom,
            3.0,
        )
        .unwrap();
        assert_eq!(clamped.cards[0].rect[2], big.cards[0].rect[2]);
        assert_eq!(clamped.cards[0].rect[3], big.cards[0].rect[3]);

        let nan_fallback = PreviewLayout::compute(
            "App".to_string(),
            &windows,
            640.0,
            [440.0, 900.0, 400.0, 64.0],
            (1920, 1080),
            DockPosition::Bottom,
            f32::NAN,
        )
        .unwrap();
        assert_eq!(nan_fallback.cards[0].rect[2], base.cards[0].rect[2]);
        assert_eq!(nan_fallback.cards[0].rect[3], base.cards[0].rect[3]);
    }
}
