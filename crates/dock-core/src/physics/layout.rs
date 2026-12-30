use std::collections::HashMap;
use crate::desktop::DockSection;
use crate::menu::{measure_menu, MENU_GAP};
use crate::DockConfig;

use super::*;

impl DockPhysics {
    /// Devuelve el icono bajo el cursor ignorando si hay un menú abierto (útil para clic derecho).
    pub fn icon_at_cursor(&self, config: &DockConfig) -> Option<usize> {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        if self.hidden || self.hide_progress > 0.35 {
            return None;
        }
        let (cx, cy) = self.cursor?;
        let layout = self.compute_frame(config);
        layout.icons.iter().enumerate().find_map(|(i, icon)| {
            let hit = cx >= icon.x
                && cx <= icon.x + icon.width
                && cy >= icon.y
                && cy <= icon.y + icon.height;
            hit.then_some(i)
        })
    }

    /// Devuelve `true` si el cursor está sobre algún separador del dock.
    pub fn divider_at_cursor(&self, config: &DockConfig) -> bool {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        if self.hidden || self.hide_progress > 0.35 {
            return false;
        }
        let Some((cx, cy)) = self.cursor else {
            return false;
        };
        let layout = self.compute_frame(config);
        let main_pad = ((divider_gap(config) - DIVIDER_WIDTH) * 0.5 - 0.5).clamp(2.0, 6.0);
        let (pad_x, pad_y) = if config.position.is_vertical() {
            (4.0, main_pad)
        } else {
            (main_pad, 4.0)
        };
        layout.dividers.iter().any(|d| {
            cx >= d.x - pad_x
                && cx <= d.x + d.width + pad_x
                && cy >= d.y - pad_y
                && cy <= d.y + d.height + pad_y
        })
    }

    /// Devuelve `(ancho, alto)` de la píldora en reposo (sin ampliación) para calcular colisiones con ventanas.
    pub fn resting_pill_size(&self, config: &DockConfig) -> (f32, f32) {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        let length = resting_pill_width(&self.items, config);
        let thickness = config.icon_size + config.pill_padding_y * 2.0;
        if config.position.is_vertical() {
            (thickness, length)
        } else {
            (length, thickness)
        }
    }

    pub fn canvas_size(&self, config: &DockConfig) -> (u32, u32) {
        if let Some(size) = self.pinned_canvas_size {
            return size;
        }
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        let n = self.items.len();
        let rest_w = resting_pill_width(&self.items, config);
        let extra_per_icon = if config.magnification_enabled {
            (config.max_icon_size - config.icon_size).max(0.0)
        } else {
            0.0
        };

        let mut side_pad: f32 = if config.show_tooltips { 96.0 } else { 24.0 };
        let max_icon = if config.magnification_enabled {
            config.max_icon_size.max(config.icon_size)
        } else {
            config.icon_size
        };
        let bounce_headroom = if config.animate_opening {
            BOUNCE_AMPLITUDE
        } else {
            0.0
        };
        let tooltip_headroom = if config.show_tooltips {
            TOOLTIP_HEADROOM
        } else {
            0.0
        };
        let bottom_gap = config.bottom_margin.max(0) as f32;

        if config.position.is_vertical() {
            let icon_inner_edge = max_icon + config.pill_padding_y + 2.0 + bottom_gap;
            let mut canvas_w = (max_icon
                + config.pill_padding_y * 2.0
                + bounce_headroom
                + bottom_gap
                + 10.0)
                .ceil() as u32;
            let base_side_w = (icon_inner_edge + MENU_GAP + 720.0 + 18.0).ceil() as u32;
            canvas_w = canvas_w.max(base_side_w);

            let max_pill_len = rest_w + extra_per_icon * (n.min(4) as f32);
            let fan_v_span = (config.icon_size * 9.5 + 80.0).max(480.0);
            let mut canvas_h = (max_pill_len + 96.0).max(fan_v_span).ceil() as u32;

            if let Some(menu) = &self.menu {
                let (menu_w, _, menu_total_h) = measure_menu(&menu.items);
                let needed_w = (icon_inner_edge + MENU_GAP + menu_w + 18.0).ceil() as u32;
                canvas_w = canvas_w.max(needed_w);
                canvas_h = canvas_h.max((menu_total_h + 32.0).ceil() as u32);
            }

            if let Some(ext) = self.max_axis_extent {
                canvas_h = canvas_h.min(ext.floor().max(120.0) as u32);
            }
            return (canvas_w.max(72), canvas_h.max(120));
        }

        let mut canvas_h = (max_icon
            + config.pill_padding_y * 2.0
            + bounce_headroom
            + tooltip_headroom
            + bottom_gap
            + 10.0)
            .ceil() as u32;

        // Reservar espacio base para el menú contextual y evitar redimensionar
        // la superficie Wayland / swapchain de wgpu al abrir o cerrar (elimina flickering).
        let icon_top_from_bottom = max_icon + config.pill_padding_y + 2.0 + bottom_gap;
        side_pad = side_pad.max(260.0);
        let fan_headroom = (config.icon_size * 9.5 + 80.0).max(480.0);
        let base_menu_h = (icon_top_from_bottom + MENU_GAP + fan_headroom + 18.0).ceil() as u32;
        canvas_h = canvas_h.max(base_menu_h);

        if let Some(menu) = &self.menu {
            let (menu_w, _, menu_total_h) = measure_menu(&menu.items);
            side_pad = side_pad.max(menu_w + 24.0);
            let needed_h = (icon_top_from_bottom + MENU_GAP + menu_total_h + 18.0).ceil() as u32;
            canvas_h = canvas_h.max(needed_h);
        }

        let max_pill_w = rest_w + extra_per_icon * (n.min(4) as f32);
        let canvas_w = (max_pill_w + side_pad).ceil() as u32;

        let mut final_w = canvas_w.max(120);
        if let Some(ext) = self.max_axis_extent {
            final_w = final_w.min(ext.floor().max(120.0) as u32);
        }
        (final_w, canvas_h.max(72))
    }

    pub fn compute_frame(&self, config: &DockConfig) -> FrameLayout {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        let (canvas_width, canvas_height) = self.canvas_size(config);
        let bottom_gap = config.bottom_margin.max(0) as f32;
        let pill_height = config.icon_size + config.pill_padding_y * 2.0;
        let slide_distance = pill_height + bottom_gap + 6.0;
        let hide_offset_y = self.hide_progress * slide_distance;

        if config.position.is_vertical() {
            let is_left = config.position == crate::DockPosition::Left;
            let pill_w = pill_height;
            let pill_h = self.current_pill_width;
            let pill_x = if is_left {
                bottom_gap - hide_offset_y
            } else {
                canvas_width as f32 - bottom_gap - pill_w + hide_offset_y
            };
            let pill_y = (canvas_height as f32 - pill_h) * 0.5;

            let n = self.items.len();
            let content_h = current_content_width(&self.items, config);
            let mut cursor_y = (canvas_height as f32 - content_h) * 0.5;

            let baseline_x = if is_left {
                bottom_gap + config.pill_padding_y + 2.0 - hide_offset_y
            } else {
                canvas_width as f32 - bottom_gap - config.pill_padding_y - 2.0 + hide_offset_y
            };
            let dot_x = if is_left {
                bottom_gap + (config.pill_padding_y * 0.45).max(4.0) - hide_offset_y
            } else {
                canvas_width as f32 - bottom_gap - (config.pill_padding_y * 0.45).max(4.0)
                    + hide_offset_y
            };
            let div_w = (config.icon_size * 0.72).max(20.0);
            let div_x = pill_x + (pill_w - div_w) * 0.5;

            let mut icons = Vec::with_capacity(n);
            let mut dots = Vec::with_capacity(n);
            let mut badges = Vec::new();
            let mut progress_bars = Vec::new();
            let mut dividers = Vec::new();

            for (i, item) in self.items.iter().enumerate() {
                let is_dragged_out = self.dragged_out_key.as_deref() == Some(item.key.as_str());
                let main_size = item.current_size * item.presence;
                let cross_size = if item.is_spacer {
                    config.icon_size
                } else {
                    main_size
                };
                let vis_alpha = if is_dragged_out { 0.0 } else { item.presence };
                let bounce_x = if item.is_spacer {
                    0.0
                } else {
                    item.bounce.offset_y()
                };
                let draw_y = cursor_y + item.slide_offset;

                let icon_x = if is_left {
                    baseline_x + bounce_x
                } else {
                    baseline_x - cross_size - bounce_x
                };
                icons.push(IconSlot {
                    x: icon_x,
                    y: draw_y,
                    width: cross_size,
                    height: main_size,
                    size: main_size,
                    pressed: !item.is_spacer && self.pressed_index == Some(i),
                    opacity: item.icon_opacity * vis_alpha,
                });

                if !item.is_spacer && item.dot_opacity * vis_alpha > 0.005 {
                    dots.push(DotSlot {
                        x: dot_x,
                        y: draw_y + main_size * 0.5,
                        radius: DOT_RADIUS,
                        opacity: item.dot_opacity * vis_alpha,
                    });
                }

                if !item.is_spacer && item.badge_opacity * vis_alpha > 0.005 && item.badge_count > 0 {
                    let badge_scale = (main_size / config.icon_size.max(1.0)).clamp(0.75, 2.0);
                    badges.push(BadgeSlot {
                        x: icon_x + cross_size * 0.84,
                        y: draw_y + main_size * 0.14,
                        scale: badge_scale,
                        count: item.badge_count,
                        opacity: item.badge_opacity * vis_alpha,
                    });
                }

                let prog_opacity = item.progress_opacity * vis_alpha;
                if !item.is_spacer && prog_opacity > 0.005 && main_size >= 8.0 {
                    progress_bars.push(progress_slot_for_icon(
                        icon_x,
                        draw_y,
                        main_size,
                        item.progress_current,
                        prog_opacity,
                    ));
                }

                cursor_y += main_size;

                if i + 1 < n {
                    let next_sec = self.items[i + 1].section;
                    let w = gap_presence_weight(&self.items, i);
                    let gap = gap_between(item.section, next_sec, config) * w;
                    if item.section != next_sec && w > 0.05 {
                        dividers.push(DividerSlot {
                            x: div_x,
                            y: cursor_y + (gap - DIVIDER_WIDTH) * 0.5,
                            width: div_w,
                            height: DIVIDER_WIDTH,
                        });
                    }
                    cursor_y += gap;
                }
            }

            let tooltip = if self.tooltip_opacity > 0.005 {
                self.tooltip_label.as_ref().map(|label| TooltipSlot {
                    label: label.clone(),
                    anchor_x: self.tooltip_anchor_x,
                    anchor_y: self.tooltip_anchor_y,
                    opacity: self.tooltip_opacity,
                    position: config.position,
                })
            } else {
                None
            };

            let menu = self
                .menu
                .as_ref()
                .filter(|m| m.opacity > 0.005)
                .and_then(|m| self.compute_menu_layout(m, config));

            return FrameLayout {
                canvas_width,
                canvas_height,
                pill: PillRect {
                    x: pill_x,
                    y: pill_y,
                    width: pill_w,
                    height: pill_h,
                },
                icons,
                dots,
                badges,
                progress_bars,
                dividers,
                tooltip,
                menu,
                hide_progress: self.hide_progress,
            };
        }

        let is_top = config.position == crate::DockPosition::Top;
        let pill_x = (canvas_width as f32 - self.current_pill_width) * 0.5;
        let pill_y = if is_top {
            bottom_gap - hide_offset_y
        } else {
            canvas_height as f32 - bottom_gap - pill_height + hide_offset_y
        };

        let n = self.items.len();
        let content_w = current_content_width(&self.items, config);
        let mut cursor_x = (canvas_width as f32 - content_w) * 0.5;

        let baseline_y = if is_top {
            bottom_gap + config.pill_padding_y + 2.0 - hide_offset_y
        } else {
            canvas_height as f32 - bottom_gap - config.pill_padding_y - 2.0 + hide_offset_y
        };
        let dot_y = if is_top {
            bottom_gap + (config.pill_padding_y * 0.45).max(4.0) - hide_offset_y
        } else {
            canvas_height as f32 - bottom_gap - (config.pill_padding_y * 0.45).max(4.0)
                + hide_offset_y
        };
        let div_h = (config.icon_size * 0.72).max(20.0);
        let div_y = pill_y + (pill_height - div_h) * 0.5;

        let mut icons = Vec::with_capacity(n);
        let mut dots = Vec::with_capacity(n);
        let mut badges = Vec::new();
        let mut progress_bars = Vec::new();
        let mut dividers = Vec::new();

        for (i, item) in self.items.iter().enumerate() {
            let is_dragged_out = self.dragged_out_key.as_deref() == Some(item.key.as_str());
            let main_size = item.current_size * item.presence;
            let cross_size = if item.is_spacer {
                config.icon_size
            } else {
                main_size
            };
            let vis_alpha = if is_dragged_out { 0.0 } else { item.presence };
            let bounce_y = if item.is_spacer {
                0.0
            } else {
                item.bounce.offset_y()
            };
            let draw_x = cursor_x + item.slide_offset;

            let icon_y = if is_top {
                baseline_y + bounce_y
            } else {
                baseline_y - cross_size - bounce_y
            };
            icons.push(IconSlot {
                x: draw_x,
                y: icon_y,
                width: main_size,
                height: cross_size,
                size: main_size,
                pressed: !item.is_spacer && self.pressed_index == Some(i),
                opacity: item.icon_opacity * vis_alpha,
            });

            if !item.is_spacer && item.dot_opacity * vis_alpha > 0.005 {
                dots.push(DotSlot {
                    x: draw_x + main_size * 0.5,
                    y: dot_y,
                    radius: DOT_RADIUS,
                    opacity: item.dot_opacity * vis_alpha,
                });
            }

            if !item.is_spacer && item.badge_opacity * vis_alpha > 0.005 && item.badge_count > 0 {
                let badge_scale = (main_size / config.icon_size.max(1.0)).clamp(0.75, 2.0);
                badges.push(BadgeSlot {
                    x: draw_x + main_size * 0.84,
                    y: icon_y + cross_size * 0.14,
                    scale: badge_scale,
                    count: item.badge_count,
                    opacity: item.badge_opacity * vis_alpha,
                });
            }

            let prog_opacity = item.progress_opacity * vis_alpha;
            if !item.is_spacer && prog_opacity > 0.005 && main_size >= 8.0 {
                progress_bars.push(progress_slot_for_icon(
                    draw_x,
                    icon_y,
                    main_size,
                    item.progress_current,
                    prog_opacity,
                ));
            }

            cursor_x += main_size;

            if i + 1 < n {
                let next_sec = self.items[i + 1].section;
                let w = gap_presence_weight(&self.items, i);
                let gap = gap_between(item.section, next_sec, config) * w;
                if item.section != next_sec && w > 0.05 {
                    dividers.push(DividerSlot {
                        x: cursor_x + (gap - DIVIDER_WIDTH) * 0.5,
                        y: div_y,
                        width: DIVIDER_WIDTH,
                        height: div_h,
                    });
                }
                cursor_x += gap;
            }
        }

        let tooltip = if self.tooltip_opacity > 0.005 {
            self.tooltip_label.as_ref().map(|label| TooltipSlot {
                label: label.clone(),
                anchor_x: self.tooltip_anchor_x,
                anchor_y: self.tooltip_anchor_y,
                opacity: self.tooltip_opacity,
                position: config.position,
            })
        } else {
            None
        };

        let menu = self
            .menu
            .as_ref()
            .filter(|m| m.opacity > 0.005)
            .and_then(|m| self.compute_menu_layout(m, config));

        FrameLayout {
            canvas_width,
            canvas_height,
            pill: PillRect {
                x: pill_x,
                y: pill_y,
                width: self.current_pill_width,
                height: pill_height,
            },
            icons,
            dots,
            badges,
            progress_bars,
            dividers,
            tooltip,
            menu,
            hide_progress: self.hide_progress,
        }
    }

    pub(super) fn icon_tooltip_anchor(&self, index: usize, config: &DockConfig) -> Option<(f32, f32)> {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        let item = self.items.get(index)?;
        let (canvas_width, canvas_height) = self.canvas_size(config);
        let bottom_gap = config.bottom_margin.max(0) as f32;
        let pill_height = config.icon_size + config.pill_padding_y * 2.0;
        let hide_offset_y = self.hide_progress * (pill_height + bottom_gap + 6.0);

        if config.position.is_vertical() {
            let content_h = current_content_width(&self.items, config);
            let mut y = (canvas_height as f32 - content_h) * 0.5;
            for i in 0..index {
                y += self.items[i].current_size;
                y += gap_between(self.items[i].section, self.items[i + 1].section, config);
            }
            let is_left = config.position == crate::DockPosition::Left;
            let baseline_x = if is_left {
                bottom_gap + config.pill_padding_y + 2.0 - hide_offset_y
            } else {
                canvas_width as f32 - bottom_gap - config.pill_padding_y - 2.0 + hide_offset_y
            };
            let anchor_y = y + item.current_size * 0.5;
            let anchor_x = if is_left {
                baseline_x + item.current_size + item.bounce.offset_y() + TOOLTIP_GAP
            } else {
                baseline_x - item.current_size - item.bounce.offset_y() - TOOLTIP_GAP
            };
            return Some((anchor_x, anchor_y));
        }

        let content_w = current_content_width(&self.items, config);
        let mut x = (canvas_width as f32 - content_w) * 0.5;
        for i in 0..index {
            x += self.items[i].current_size;
            x += gap_between(self.items[i].section, self.items[i + 1].section, config);
        }

        let is_top = config.position == crate::DockPosition::Top;
        let baseline_y = if is_top {
            bottom_gap + config.pill_padding_y + 2.0 - hide_offset_y
        } else {
            canvas_height as f32 - bottom_gap - config.pill_padding_y - 2.0 + hide_offset_y
        };
        let anchor_x = x + item.current_size * 0.5;
        let anchor_y = if is_top {
            baseline_y + item.current_size + item.bounce.offset_y() + TOOLTIP_GAP
        } else {
            baseline_y - item.current_size - item.bounce.offset_y() - TOOLTIP_GAP
        };
        Some((anchor_x, anchor_y))
    }

    pub(super) fn hit_test(&self, config: &DockConfig) -> Option<usize> {
        if self.hidden || self.hide_progress > 0.35 || self.is_menu_open() {
            return None;
        }
        self.icon_at_cursor(config)
    }
}

pub(super) fn item_rest_extent(is_spacer: bool, config: &DockConfig) -> f32 {
    if is_spacer {
        config.icon_size * SPACER_SLOT_RATIO
    } else {
        config.icon_size
    }
}

pub(super) fn divider_gap(config: &DockConfig) -> f32 {
    let preferred = (config.icon_spacing * 2.0 + 6.0).max(18.0);
    let max_gap = (config.icon_size * SPACER_SLOT_RATIO).max(DIVIDER_WIDTH + 4.0);
    preferred.min(max_gap)
}

pub(super) fn gap_between(a: DockSection, b: DockSection, config: &DockConfig) -> f32 {
    if a != b {
        divider_gap(config)
    } else {
        config.icon_spacing
    }
}

pub(super) fn gap_presence_weight(items: &[ItemPhysics], i: usize) -> f32 {
    if i + 1 >= items.len() {
        return 0.0;
    }
    if i + 2 == items.len() {
        items[i].presence.min(items[i + 1].presence)
    } else {
        items[i].presence
    }
}

pub(super) fn current_content_width(items: &[ItemPhysics], config: &DockConfig) -> f32 {
    if items.is_empty() {
        return config.icon_size;
    }
    let mut total = 0.0;
    for (i, item) in items.iter().enumerate() {
        total += item.current_size * item.presence;
        if i + 1 < items.len() {
            let w = gap_presence_weight(items, i);
            total += gap_between(item.section, items[i + 1].section, config) * w;
        }
    }
    total.max(config.icon_size * 0.5)
}

pub(super) fn item_visual_centers(
    items: &[ItemPhysics],
    config: &DockConfig,
    include_slide: bool,
) -> HashMap<String, f32> {
    let mut map = HashMap::with_capacity(items.len());
    let content_w = current_content_width(items, config);
    let mut cursor = -content_w * 0.5;
    for (i, item) in items.iter().enumerate() {
        let size = item.current_size * item.presence;
        let slide = if include_slide { item.slide_offset } else { 0.0 };
        map.insert(item.key.clone(), cursor + size * 0.5 + slide);
        cursor += size;
        if i + 1 < items.len() {
            let w = gap_presence_weight(items, i);
            cursor += gap_between(item.section, items[i + 1].section, config) * w;
        }
    }
    map
}

pub(super) fn resting_pill_width(items: &[ItemPhysics], config: &DockConfig) -> f32 {
    if items.is_empty() {
        return config.pill_padding_x * 2.0 + config.icon_size;
    }
    let mut total: f32 = items
        .iter()
        .map(|it| item_rest_extent(it.is_spacer, config))
        .sum();
    for i in 0..items.len().saturating_sub(1) {
        total += gap_between(items[i].section, items[i + 1].section, config);
    }
    total + config.pill_padding_x * 2.0
}

fn progress_slot_for_icon(
    icon_x: f32,
    icon_y: f32,
    size: f32,
    progress: f32,
    opacity: f32,
) -> ProgressSlot {
    let width = (size * 0.74).clamp(6.0, size);
    let height = (size * 0.095).clamp(3.5, 5.5).min(size * 0.4);
    let bottom_inset = (size * 0.04).max(1.5).min((size - height).max(0.0));
    ProgressSlot {
        x: icon_x + (size - width) * 0.5,
        y: icon_y + size - height - bottom_inset,
        width,
        height,
        progress: progress.clamp(0.0, 1.0),
        opacity: opacity.clamp(0.0, 1.0),
    }
}
