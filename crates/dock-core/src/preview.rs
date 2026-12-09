use crate::DockPosition;

pub const PREVIEW_CARD_W: f32 = 210.0;
pub const PREVIEW_CARD_H: f32 = 156.0;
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
    ) -> Option<Self> {
        if windows.is_empty() {
            return None;
        }
        let cw = canvas_size.0 as f32;
        let ch = canvas_size.1 as f32;
        let visible = windows.len().min(6);
        let vertical_stack = position.is_vertical();

        let (box_w, box_h) = if vertical_stack {
            let w = PREVIEW_CARD_W + PREVIEW_PAD * 2.0;
            let h = PREVIEW_PAD * 2.0
                + (visible as f32) * PREVIEW_CARD_H
                + (visible.saturating_sub(1) as f32) * PREVIEW_CARD_GAP;
            (w, h)
        } else {
            let max_w = (cw - 24.0).max(PREVIEW_CARD_W + PREVIEW_PAD * 2.0);
            let card_w = ((max_w
                - PREVIEW_PAD * 2.0
                - (visible.saturating_sub(1) as f32) * PREVIEW_CARD_GAP)
                / (visible as f32))
                .clamp(144.0, PREVIEW_CARD_W);
            let w = PREVIEW_PAD * 2.0
                + (visible as f32) * card_w
                + (visible.saturating_sub(1) as f32) * PREVIEW_CARD_GAP;
            let h = PREVIEW_CARD_H + PREVIEW_PAD * 2.0;
            (w, h)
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

        let card_w = if vertical_stack {
            PREVIEW_CARD_W
        } else {
            (box_w - PREVIEW_PAD * 2.0 - (visible.saturating_sub(1) as f32) * PREVIEW_CARD_GAP)
                / (visible as f32)
        };

        let mut cards = Vec::with_capacity(visible);
        for (i, w) in windows.iter().take(visible).enumerate() {
            let (cx, cy) = if vertical_stack {
                (
                    bx + PREVIEW_PAD,
                    by + PREVIEW_PAD + (i as f32) * (PREVIEW_CARD_H + PREVIEW_CARD_GAP),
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
                (PREVIEW_CARD_H - PREVIEW_HEADER_H - 6.0).max(16.0),
            ];
            cards.push(PreviewCardSlot {
                window_id: w.id,
                title: w.title.clone(),
                active: w.active,
                minimized: w.minimized,
                rect: [cx, cy, card_w, PREVIEW_CARD_H],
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
