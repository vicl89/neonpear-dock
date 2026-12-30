use crate::menu::{layout_item_rects, measure_menu, ContextMenuAction, ContextMenuItem, MenuLayout, MENU_GAP};
use crate::DockConfig;

use super::*;
use super::layout::{gap_between, current_content_width};

impl DockPhysics {
    /// Abre un menú contextual anclado al icono `index`.
    pub fn open_menu(&mut self, index: usize, items: Vec<ContextMenuItem>) -> bool {
        let Some(entry_key) = self.items.get(index).map(|it| it.key.clone()) else {
            return false;
        };
        if items.is_empty() {
            return self.close_menu();
        }

        self.pressed_index = None;
        self.hovered_index = None;
        self.menu = Some(MenuState {
            anchor: MenuAnchor::Entry(entry_key),
            items,
            hovered_item: None,
            opacity: 0.0,
            closing: false,
        });
        true
    }

    /// Abre el menú rápido del dock anclado a la coordenada X del clic.
    pub fn open_dock_menu(&mut self, anchor_x: f32, items: Vec<ContextMenuItem>) -> bool {
        if items.is_empty() {
            return self.close_menu();
        }
        self.pressed_index = None;
        self.hovered_index = None;
        self.menu = Some(MenuState {
            anchor: MenuAnchor::PointX(anchor_x),
            items,
            hovered_item: None,
            opacity: 0.0,
            closing: false,
        });
        true
    }

    /// Inicia el cierre con fundido del menú contextual.
    pub fn close_menu(&mut self) -> bool {
        let Some(menu) = &mut self.menu else {
            return false;
        };
        if menu.closing {
            return false;
        }
        menu.closing = true;
        menu.hovered_item = None;
        true
    }

    /// Devuelve `true` si el menú está abierto y activo (no en proceso de cierre).
    pub fn is_menu_open(&self) -> bool {
        self.menu.as_ref().is_some_and(|m| !m.closing)
    }

    /// Devuelve `true` mientras el menú exista en pantalla (abierto o desvaneciéndose).
    pub fn has_menu(&self) -> bool {
        self.menu.is_some()
    }

    /// Devuelve el índice del ítem habilitado bajo el cursor dentro del menú abierto.
    pub fn menu_hit_test(&self, config: &DockConfig) -> Option<usize> {
        let menu = self.menu.as_ref().filter(|m| !m.closing)?;
        let (cx, cy) = self.cursor?;
        let layout = self.compute_menu_layout(menu, config)?;
        layout
            .item_rects
            .iter()
            .enumerate()
            .find_map(|(i, rect)| {
                let enabled = menu.items.get(i).is_some_and(|it| it.enabled);
                let inside = enabled
                    && cx >= rect[0]
                    && cx <= rect[0] + rect[2]
                    && cy >= rect[1]
                    && cy <= rect[1] + rect[3];
                inside.then_some(i)
            })
    }

    /// Indica si el cursor está dentro de la tarjeta del menú abierto.
    pub fn is_cursor_in_menu(&self, config: &DockConfig) -> bool {
        let Some(menu) = self.menu.as_ref().filter(|m| !m.closing) else {
            return false;
        };
        let Some((cx, cy)) = self.cursor else {
            return false;
        };
        let Some(layout) = self.compute_menu_layout(menu, config) else {
            return false;
        };
        cx >= layout.x
            && cx <= layout.x + layout.width
            && cy >= layout.y
            && cy <= layout.y + layout.box_height
    }

    /// Extrae la acción del ítem seleccionado y cierra el menú.
    pub fn take_menu_action(&mut self, index: usize) -> Option<ContextMenuAction> {
        let action = self
            .menu
            .as_ref()
            .filter(|m| !m.closing)
            .and_then(|m| m.items.get(index))
            .filter(|it| it.enabled)
            .map(|it| it.action.clone())?;
        self.close_menu();
        Some(action)
    }

    pub(super) fn compute_menu_layout(&self, menu: &MenuState, config: &DockConfig) -> Option<MenuLayout> {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        let (canvas_width, canvas_height) = self.canvas_size(config);
        let bottom_gap = config.bottom_margin.max(0) as f32;
        let pill_height = config.icon_size + config.pill_padding_y * 2.0;
        let hide_offset_y = self.hide_progress * (pill_height + bottom_gap + 6.0);

        if config.position.is_vertical() {
            let is_left = config.position == crate::DockPosition::Left;
            let (anchor_y, icon_edge_x) = match &menu.anchor {
                MenuAnchor::Entry(key) => {
                    let idx = self.items.iter().position(|it| &it.key == key)?;
                    let content_h = current_content_width(&self.items, config);
                    let mut cursor_y = (canvas_height as f32 - content_h) * 0.5;
                    for i in 0..idx {
                        cursor_y += self.items[i].current_size;
                        cursor_y +=
                            gap_between(self.items[i].section, self.items[i + 1].section, config);
                    }
                    let item = &self.items[idx];
                    let cross = if item.is_spacer {
                        config.icon_size
                    } else {
                        item.current_size
                    };
                    let bounce = if item.is_spacer {
                        0.0
                    } else {
                        item.bounce.offset_y()
                    };
                    let edge_x = if is_left {
                        let baseline_x = bottom_gap + config.pill_padding_y + 2.0 - hide_offset_y;
                        baseline_x + cross + bounce
                    } else {
                        let baseline_x = canvas_width as f32
                            - bottom_gap
                            - config.pill_padding_y
                            - 2.0
                            + hide_offset_y;
                        baseline_x - cross - bounce
                    };
                    (cursor_y + item.current_size * 0.5, edge_x)
                }
                MenuAnchor::PointX(py) => {
                    let pill_edge_x = if is_left {
                        bottom_gap + pill_height - hide_offset_y
                    } else {
                        canvas_width as f32 - bottom_gap - pill_height + hide_offset_y
                    };
                    (*py, pill_edge_x)
                }
            };

            let (width, box_height, total_height) = measure_menu(&menu.items);
            let margin = 10.0;
            let max_x = (canvas_width as f32 - width - margin).max(margin);
            let x = if is_left {
                (icon_edge_x + MENU_GAP).clamp(margin, max_x)
            } else {
                (icon_edge_x - MENU_GAP - width).max(margin)
            };
            let max_y = (canvas_height as f32 - total_height - margin).max(margin);
            let y = (anchor_y - box_height * 0.5).clamp(margin, max_y);
            let arrow_x = anchor_y.clamp(y + 16.0, (y + box_height - 16.0).max(y + 16.0));
            let item_rects = layout_item_rects(x, y, width, &menu.items);

            return Some(MenuLayout {
                x,
                y,
                width,
                height: total_height,
                box_height,
                arrow_x,
                position: config.position,
                items: menu.items.clone(),
                item_rects,
                hovered_item: menu.hovered_item,
                opacity: menu.opacity,
                anchor_y: icon_edge_x,
            });
        }

        let is_top = config.position == crate::DockPosition::Top;
        let (anchor_x, icon_edge_y) = match &menu.anchor {
            MenuAnchor::Entry(key) => {
                let idx = self.items.iter().position(|it| &it.key == key)?;
                let content_w = current_content_width(&self.items, config);
                let mut cursor_x = (canvas_width as f32 - content_w) * 0.5;
                for i in 0..idx {
                    cursor_x += self.items[i].current_size;
                    cursor_x +=
                        gap_between(self.items[i].section, self.items[i + 1].section, config);
                }
                let item = &self.items[idx];
                let cross = if item.is_spacer {
                    config.icon_size
                } else {
                    item.current_size
                };
                let bounce = if item.is_spacer {
                    0.0
                } else {
                    item.bounce.offset_y()
                };
                let edge_y = if is_top {
                    let baseline_y = bottom_gap + config.pill_padding_y + 2.0 - hide_offset_y;
                    baseline_y + cross + bounce
                } else {
                    let baseline_y =
                        canvas_height as f32 - bottom_gap - config.pill_padding_y - 2.0 + hide_offset_y;
                    baseline_y - cross - bounce
                };
                (cursor_x + item.current_size * 0.5, edge_y)
            }
            MenuAnchor::PointX(px) => {
                let pill_edge_y = if is_top {
                    bottom_gap + pill_height - hide_offset_y
                } else {
                    canvas_height as f32 - bottom_gap - pill_height + hide_offset_y
                };
                (*px, pill_edge_y)
            }
        };

        let (width, box_height, total_height) = measure_menu(&menu.items);
        let margin = 10.0;
        let max_x = (canvas_width as f32 - width - margin).max(margin);
        let x = (anchor_x - width * 0.5).clamp(margin, max_x);
        let max_y = (canvas_height as f32 - total_height - margin).max(margin);
        let y = if is_top {
            (icon_edge_y + MENU_GAP).clamp(margin, max_y)
        } else {
            (icon_edge_y - MENU_GAP - total_height).max(margin)
        };
        let arrow_x = anchor_x.clamp(x + 16.0, (x + width - 16.0).max(x + 16.0));
        let items_y = if is_top {
            y + crate::menu::MENU_ARROW_HEIGHT
        } else {
            y
        };
        let item_rects = layout_item_rects(x, items_y, width, &menu.items);

        Some(MenuLayout {
            x,
            y,
            width,
            height: total_height,
            box_height,
            arrow_x,
            position: config.position,
            items: menu.items.clone(),
            item_rects,
            hovered_item: menu.hovered_item,
            opacity: menu.opacity,
            anchor_y: icon_edge_y,
        })
    }
}
