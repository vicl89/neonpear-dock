mod layout;
mod menu;
mod types;

pub use types::{
    BadgeSlot, DividerSlot, DotSlot, FrameLayout, IconSlot, PillRect, ProgressSlot, TooltipSlot,
};

use std::collections::HashMap;
use std::f32::consts::PI;
use crate::desktop::{DockEntry, DockEntryKind, DockSection};
use crate::menu::ContextMenuItem;
use crate::DockConfig;
use layout::{
    current_content_width, gap_between, gap_presence_weight, item_rest_extent, item_visual_centers,
    resting_pill_width,
};

const BOUNCE_AMPLITUDE: f32 = 22.0;
const BOUNCE_CYCLE_SECS: f32 = 0.56;
const BOUNCE_MAX_SECS: f32 = 6.0;
const DOT_RADIUS: f32 = 2.0;
const DIVIDER_WIDTH: f32 = 1.5;
pub const SPACER_SLOT_RATIO: f32 = 0.5;
const TOOLTIP_HEADROOM: f32 = 44.0;
const TOOLTIP_GAP: f32 = 8.0;

#[derive(Debug, Clone, Copy, Default)]
struct BounceState {
    active: bool,
    /// Fase normalizada [0.0, 1.0) de un salto individual.
    phase: f32,
    elapsed: f32,
}

impl BounceState {
    fn offset_y(&self) -> f32 {
        if self.phase <= 0.0001 {
            return 0.0;
        }
        (self.phase * PI).sin().powf(0.85) * BOUNCE_AMPLITUDE
    }

    fn is_animating(&self) -> bool {
        self.active || self.phase > 0.0001
    }
}

#[derive(Debug, Clone)]
struct ItemPhysics {
    key: String,
    label: String,
    section: DockSection,
    is_spacer: bool,
    current_size: f32,
    running: bool,
    minimized: bool,
    demands_attention: bool,
    icon_opacity: f32,
    dot_opacity: f32,
    badge_count: u64,
    badge_opacity: f32,
    progress_target: f32,
    progress_visible: bool,
    progress_current: f32,
    progress_opacity: f32,
    presence: f32,
    slide_offset: f32,
    bounce: BounceState,
}

#[derive(Debug, Clone)]
enum MenuAnchor {
    Entry(String),
    PointX(f32),
}

#[derive(Debug, Clone)]
struct MenuState {
    anchor: MenuAnchor,
    items: Vec<ContextMenuItem>,
    hovered_item: Option<usize>,
    opacity: f32,
    closing: bool,
}

pub struct DockPhysics {
    items: Vec<ItemPhysics>,
    current_pill_width: f32,
    cursor: Option<(f32, f32)>,
    hovered_index: Option<usize>,
    pressed_index: Option<usize>,
    hidden: bool,
    hide_progress: f32,
    tooltip_label: Option<String>,
    tooltip_anchor_x: f32,
    tooltip_anchor_y: f32,
    tooltip_opacity: f32,
    tooltip_has_pos: bool,
    menu: Option<MenuState>,
    max_axis_extent: Option<f32>,
    pinned_canvas_size: Option<(u32, u32)>,
    dragged_out_key: Option<String>,
}

impl DockPhysics {
    pub fn new(entries: &[DockEntry], config: &DockConfig) -> Self {
        let items: Vec<ItemPhysics> = entries
            .iter()
            .map(|e| {
                let is_spacer = matches!(e.kind, DockEntryKind::Spacer { .. });
                ItemPhysics {
                    key: e.key.clone(),
                    label: e.label.clone(),
                    section: e.section,
                    is_spacer,
                    current_size: item_rest_extent(is_spacer, config),
                    running: false,
                    minimized: false,
                    demands_attention: false,
                    icon_opacity: 1.0,
                    dot_opacity: 0.0,
                    badge_count: 0,
                    badge_opacity: 0.0,
                    progress_target: 0.0,
                    progress_visible: false,
                    progress_current: 0.0,
                    progress_opacity: 0.0,
                    presence: 1.0,
                    slide_offset: 0.0,
                    bounce: BounceState::default(),
                }
            })
            .collect();

        let resting_width = resting_pill_width(&items, config);
        Self {
            items,
            current_pill_width: resting_width,
            cursor: None,
            hovered_index: None,
            pressed_index: None,
            hidden: false,
            hide_progress: 0.0,
            tooltip_label: None,
            tooltip_anchor_x: 0.0,
            tooltip_anchor_y: 0.0,
            tooltip_opacity: 0.0,
            tooltip_has_pos: false,
            menu: None,
            max_axis_extent: None,
            pinned_canvas_size: None,
            dragged_out_key: None,
        }
    }

    /// Establece el tamaño máximo lógico disponible en el eje principal del monitor.
    /// Devuelve `true` si el límite cambió.
    pub fn set_max_axis_extent(&mut self, extent: Option<f32>) -> bool {
        let changed = match (self.max_axis_extent, extent) {
            (Some(a), Some(b)) => (a - b).abs() > 0.5,
            (None, None) => false,
            _ => true,
        };
        self.max_axis_extent = extent;
        changed
    }

    /// Devuelve la configuración efectiva escalada proporcionalmente si el dock excede el monitor.
    fn effective_config<'a>(&self, config: &'a DockConfig) -> std::borrow::Cow<'a, DockConfig> {
        let Some(extent) = self.max_axis_extent else {
            return std::borrow::Cow::Borrowed(config);
        };
        let n = self.items.len();
        if n == 0 || extent <= 1.0 {
            return std::borrow::Cow::Borrowed(config);
        }

        let rest_len = resting_pill_width(&self.items, config);
        let extra_per_icon = if config.magnification_enabled {
            (config.max_icon_size - config.icon_size).max(0.0)
        } else {
            0.0
        };
        let max_pill_len = rest_len + extra_per_icon * (n.min(4) as f32);
        let available = (extent * 0.94).max(160.0);

        if max_pill_len <= available || max_pill_len <= 1.0 {
            return std::borrow::Cow::Borrowed(config);
        }

        let scale = (available / max_pill_len).clamp(0.35, 1.0);
        let mut scaled = config.clone();
        scaled.icon_size = (config.icon_size * scale).max(16.0);
        scaled.max_icon_size = (config.max_icon_size * scale).max(scaled.icon_size);
        scaled.icon_spacing = (config.icon_spacing * scale).max(2.0);
        scaled.pill_padding_x = (config.pill_padding_x * scale).max(6.0);
        scaled.pill_padding_y = (config.pill_padding_y * scale).max(4.0);
        std::borrow::Cow::Owned(scaled)
    }

    /// Sincroniza la lista visible de iconos preservando animaciones por clave.
    /// Devuelve `true` si cambió la composición, orden o etiquetas.
    /// Indica qué ícono está siendo arrastrado fuera del dock para colapsar su espacio.
    pub fn set_dragged_out_key(&mut self, key: Option<String>) -> bool {
        if self.dragged_out_key == key {
            return false;
        }
        self.dragged_out_key = key;
        true
    }

    /// Calcula el índice destino al reordenar usando centros en reposo (sin `slide_offset`
    /// ni magnificación) e histéresis para evitar oscilaciones al intercambiar íconos.
    pub fn reorder_target_at_cursor(
        &self,
        current_entry_idx: usize,
        config: &DockConfig,
    ) -> Option<usize> {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        let n = self.items.len();
        if n == 0 || current_entry_idx >= n {
            return None;
        }
        let (cx, cy) = self.cursor?;
        let (canvas_w, canvas_h) = self.canvas_size(config);
        let rest_w = resting_pill_width(&self.items, config);

        let (cursor_axis, mut rx) = if config.position.is_vertical() {
            (cy, (canvas_h as f32 - rest_w) * 0.5 + config.pill_padding_x)
        } else {
            (cx, (canvas_w as f32 - rest_w) * 0.5 + config.pill_padding_x)
        };

        let mut rest_centers = Vec::with_capacity(n);
        for i in 0..n {
            let extent = item_rest_extent(self.items[i].is_spacer, config);
            rest_centers.push(rx + extent * 0.5);
            rx += extent;
            if i + 1 < n {
                rx += gap_between(self.items[i].section, self.items[i + 1].section, config);
            }
        }

        let cur_dist = (cursor_axis - rest_centers[current_entry_idx]).abs();
        let mut best_idx = current_entry_idx;
        let mut best_dist = cur_dist;
        for (i, &center) in rest_centers.iter().enumerate() {
            let d = (cursor_axis - center).abs();
            if d < best_dist {
                best_dist = d;
                best_idx = i;
            }
        }

        // Exige cruzar ~12% del ancho del ícono más allá del punto medio antes de intercambiar
        let hysteresis = config.icon_size * 0.24;
        if best_idx != current_entry_idx && (cur_dist - best_dist) >= hysteresis {
            Some(best_idx)
        } else {
            Some(current_entry_idx)
        }
    }

    pub fn sync_entries(&mut self, entries: &[DockEntry], config: &DockConfig) -> bool {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        let unchanged = self.items.len() == entries.len()
            && self.items.iter().zip(entries.iter()).all(|(old, new)| {
                let new_spacer = matches!(new.kind, DockEntryKind::Spacer { .. });
                old.key == new.key
                    && old.section == new.section
                    && old.label == new.label
                    && old.is_spacer == new_spacer
            });
        if unchanged {
            return false;
        }

        let old_centers = item_visual_centers(&self.items, config, true);

        let pressed_key = self
            .pressed_index
            .and_then(|i| self.items.get(i))
            .map(|it| it.key.clone());

        let mut existing: HashMap<String, ItemPhysics> = self
            .items
            .drain(..)
            .map(|it| (it.key.clone(), it))
            .collect();

        let mut rebuilt = Vec::with_capacity(entries.len());
        for entry in entries {
            let is_spacer = matches!(entry.kind, DockEntryKind::Spacer { .. });
            if let Some(mut old) = existing.remove(&entry.key) {
                old.section = entry.section;
                old.label = entry.label.clone();
                if old.is_spacer != is_spacer {
                    old.is_spacer = is_spacer;
                    old.current_size = item_rest_extent(is_spacer, config);
                }
                rebuilt.push(old);
            } else {
                rebuilt.push(ItemPhysics {
                    key: entry.key.clone(),
                    label: entry.label.clone(),
                    section: entry.section,
                    is_spacer,
                    current_size: item_rest_extent(is_spacer, config),
                    running: false,
                    minimized: false,
                    demands_attention: false,
                    icon_opacity: 1.0,
                    dot_opacity: 0.0,
                    badge_count: 0,
                    badge_opacity: 0.0,
                    progress_target: 0.0,
                    progress_visible: false,
                    progress_current: 0.0,
                    progress_opacity: 0.0,
                    presence: 0.0,
                    slide_offset: 0.0,
                    bounce: BounceState::default(),
                });
            }
        }

        let new_centers = item_visual_centers(&rebuilt, config, false);
        let max_slide = (config.icon_size * 5.0).max(160.0);
        for item in &mut rebuilt {
            if let (Some(&old_c), Some(&new_c)) =
                (old_centers.get(&item.key), new_centers.get(&item.key))
            {
                let delta = old_c - new_c;
                if delta.abs() > 0.5 {
                    item.slide_offset = delta.clamp(-max_slide, max_slide);
                } else {
                    item.slide_offset = 0.0;
                }
            }
        }

        self.items = rebuilt;

        // Si el icono asociado al menú abierto desapareció, cerramos el menú
        if let Some(menu) = &self.menu {
            if let MenuAnchor::Entry(key) = &menu.anchor {
                if !self.items.iter().any(|it| &it.key == key) {
                    self.menu = None;
                }
            }
        }

        self.pressed_index = pressed_key
            .and_then(|k| self.items.iter().position(|it| it.key == k));
        self.hovered_index = self.hit_test(config);
        true
    }

    pub fn icon_count(&self) -> usize {
        self.items.len()
    }

    pub fn icon_is_running(&self, index: usize) -> bool {
        self.items.get(index).is_some_and(|it| it.running)
    }

    pub fn set_cursor(&mut self, pos: Option<(f32, f32)>) {
        self.cursor = pos;
        if pos.is_none() {
            self.hovered_index = None;
            self.pressed_index = None;
            if let Some(menu) = &mut self.menu {
                menu.hovered_item = None;
            }
        }
    }

    /// Ajusta la posición almacenada del cursor cuando la superficie Wayland cambia de tamaño
    /// manteniendo anclaje inferior centrado.
    pub fn adjust_cursor_for_resize(&mut self, old_w: u32, old_h: u32, new_w: u32, new_h: u32) {
        if let Some((cx, cy)) = &mut self.cursor {
            *cx += (new_w as f32 - old_w as f32) * 0.5;
            *cy += new_h as f32 - old_h as f32;
        }
    }

    pub fn is_cursor_inside(&self) -> bool {
        self.cursor.is_some()
    }

    /// Controla si el dock debe deslizarse fuera de pantalla (cuando `auto_hide` está activo).
    /// Devuelve `true` si cambió el estado objetivo.
    pub fn set_hidden(&mut self, hidden: bool) -> bool {
        if self.hidden == hidden {
            return false;
        }
        self.hidden = hidden;
        if hidden {
            self.hovered_index = None;
            self.pressed_index = None;
            self.close_menu();
        }
        true
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn hide_progress(&self) -> f32 {
        self.hide_progress
    }

    pub fn set_pressed(&mut self, pressed: bool, config: &DockConfig) -> Option<usize> {
        if pressed {
            self.pressed_index = self.hit_test(config);
            None
        } else {
            let released_on = self.hit_test(config);
            match (self.pressed_index.take(), released_on) {
                (Some(a), Some(b)) if a == b => Some(a),
                _ => None,
            }
        }
    }

    pub fn hovered_index(&self) -> Option<usize> {
        self.hovered_index
    }

    /// Inicia la animación de rebote al lanzar una app si está habilitada en la configuración.
    pub fn trigger_bounce(&mut self, index: usize, config: &DockConfig) {
        if !config.animate_opening {
            return;
        }
        if let Some(item) = self.items.get_mut(index) {
            item.bounce.active = true;
            item.bounce.elapsed = 0.0;
        }
    }

    /// Actualiza el contador de notificaciones (badge) de cada entrada.
    pub fn set_badge_counts(&mut self, counts: &[u64]) -> bool {
        let mut changed = false;
        for (item, &count) in self.items.iter_mut().zip(counts.iter()) {
            if item.badge_count != count {
                item.badge_count = count;
                changed = true;
            }
        }
        changed
    }

    /// Actualiza la barra de progreso de cada entrada (`Some(0.0..=1.0)` si visible, `None` si oculta).
    pub fn set_progress_states(&mut self, states: &[Option<f32>]) -> bool {
        let mut changed = false;
        for (item, &state) in self.items.iter_mut().zip(states.iter()) {
            match state {
                Some(raw) if raw.is_finite() => {
                    let clamped = raw.clamp(0.0, 1.0);
                    if !item.progress_visible {
                        if item.progress_opacity <= 0.005 {
                            item.progress_current = clamped;
                        }
                        item.progress_visible = true;
                        item.progress_target = clamped;
                        changed = true;
                    } else if (item.progress_target - clamped).abs() > 0.001
                        || (clamped == 0.0 && item.progress_target != 0.0)
                        || (clamped == 1.0 && item.progress_target != 1.0)
                    {
                        item.progress_target = clamped;
                        changed = true;
                    }
                }
                Some(_) => {
                    // Ignora valores no finitos (NaN / Inf) sin corromper la física.
                }
                None => {
                    if item.progress_visible {
                        item.progress_visible = false;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Actualiza qué entradas tienen todas sus ventanas minimizadas/ocultas.
    pub fn set_minimized_states(&mut self, states: &[bool]) -> bool {
        let mut changed = false;
        for (item, &is_min) in self.items.iter_mut().zip(states.iter()) {
            if item.minimized != is_min {
                item.minimized = is_min;
                changed = true;
            }
        }
        changed
    }

    /// Actualiza qué entradas solicitan atención (`STATE_DEMANDS_ATTENTION`) y dispara el rebote.
    pub fn set_attention_states(&mut self, states: &[bool], config: &DockConfig) -> bool {
        let mut changed = false;
        for (item, &wants_attn) in self.items.iter_mut().zip(states.iter()) {
            if item.demands_attention != wants_attn {
                item.demands_attention = wants_attn;
                if wants_attn && config.bounce_on_attention {
                    item.bounce.active = true;
                    item.bounce.elapsed = 0.0;
                } else if !wants_attn && item.running {
                    item.bounce.active = false;
                }
                changed = true;
            }
        }
        changed
    }

    /// Actualiza qué elementos tienen ventanas abiertas.
    pub fn set_running_states(&mut self, states: &[bool]) -> bool {
        let mut changed = false;
        for (item, &is_open) in self.items.iter_mut().zip(states.iter()) {
            if item.running != is_open {
                item.running = is_open;
                changed = true;
            }
            if is_open && item.bounce.active {
                item.bounce.active = false;
                changed = true;
            }
        }
        changed
    }

    /// Calcula el tamaño lógico del lienzo Wayland reservando margen para ampliación,
    /// rebote, tooltips, menú contextual activo y el margen inferior integrado.
    /// Fija temporalmente el tamaño del lienzo (por ejemplo durante el arrastre
    /// del separador) para evitar recrear el swapchain de wgpu en cada frame.
    pub fn set_pinned_canvas_size(&mut self, size: Option<(u32, u32)>) {
        self.pinned_canvas_size = size;
    }

    /// Avanza ampliación, rebote, indicadores, auto-ocultamiento, tooltip y menú contextual.
    pub fn step(&mut self, dt_secs: f32, config: &DockConfig) -> bool {
        let _eff_cfg = self.effective_config(config);
        let config = _eff_cfg.as_ref();
        let n = self.items.len();
        if n == 0 {
            return false;
        }

        let mut animating = false;

        // 0. Deslizamiento suave de auto-ocultamiento (pausado si hay menú abierto)
        let target_hide = if config.hiding_enabled() && self.hidden && self.menu.is_none() {
            1.0
        } else {
            0.0
        };
        let hide_diff = target_hide - self.hide_progress;
        if hide_diff.abs() > 0.002 {
            let hide_speed = if target_hide > self.hide_progress {
                11.0
            } else {
                16.0
            };
            let hide_factor = (1.0 - (-hide_speed * dt_secs).exp()).clamp(0.0, 1.0);
            self.hide_progress += hide_diff * hide_factor;
            animating = true;
        } else {
            self.hide_progress = target_hide;
        }

        let (canvas_w, canvas_h) = self.canvas_size(config);
        let bottom_gap = config.bottom_margin.max(0) as f32;
        let pill_h = config.icon_size + config.pill_padding_y * 2.0;
        let rest_w = resting_pill_width(&self.items, config);

        let (rest_start_x, active_cursor_x) = if config.position.is_vertical() {
            let rest_start_y = (canvas_h as f32 - rest_w) * 0.5 + config.pill_padding_x;
            let pill_left = canvas_w as f32 - bottom_gap - pill_h;
            let active = if self.hidden || self.hide_progress > 0.35 || self.is_menu_open() {
                None
            } else {
                self.cursor.and_then(|(cx, cy)| {
                    let inside_y = cy >= rest_start_y - config.pill_padding_x - 18.0
                        && cy <= rest_start_y + rest_w - config.pill_padding_x + 18.0;
                    let inside_x = if config.position == crate::DockPosition::Left {
                        cx >= 0.0 && cx <= bottom_gap + pill_h + 14.0
                    } else {
                        cx >= pill_left - 14.0 && cx <= canvas_w as f32
                    };
                    (inside_x && inside_y).then_some(cy)
                })
            };
            (rest_start_y, active)
        } else {
            let pill_top = canvas_h as f32 - bottom_gap - pill_h;
            let rest_start_x = (canvas_w as f32 - rest_w) * 0.5 + config.pill_padding_x;
            let active = if self.hidden || self.hide_progress > 0.35 || self.is_menu_open() {
                None
            } else {
                self.cursor.and_then(|(cx, cy)| {
                    let inside_x = cx >= rest_start_x - config.pill_padding_x - 18.0
                        && cx <= rest_start_x + rest_w - config.pill_padding_x + 18.0;
                    let inside_y = if config.position == crate::DockPosition::Top {
                        cy >= 0.0 && cy <= bottom_gap + pill_h + 14.0
                    } else {
                        cy >= pill_top - 14.0 && cy <= canvas_h as f32
                    };
                    (inside_x && inside_y).then_some(cx)
                })
            };
            (rest_start_x, active)
        };

        let sigma = (config.icon_size * 1.45).max(1.0);
        let two_sigma_sq = 2.0 * sigma * sigma;
        let max_delta = if config.magnification_enabled {
            (config.max_icon_size - config.icon_size).max(0.0)
        } else {
            0.0
        };

        let factor = (1.0 - (-22.0 * dt_secs).exp()).clamp(0.0, 1.0);
        let dot_factor = (1.0 - (-14.0 * dt_secs).exp()).clamp(0.0, 1.0);

        let slide_factor = (1.0 - (-18.0 * dt_secs).exp()).clamp(0.0, 1.0);
        for item in &mut self.items {
            let target_presence = if self.dragged_out_key.as_deref() == Some(item.key.as_str()) {
                0.0
            } else {
                1.0
            };
            let p_diff = target_presence - item.presence;
            if p_diff.abs() > 0.004 {
                item.presence += p_diff * slide_factor;
                animating = true;
            } else {
                item.presence = target_presence;
            }

            if item.slide_offset.abs() > 0.15 {
                item.slide_offset *= 1.0 - slide_factor;
                animating = true;
            } else {
                item.slide_offset = 0.0;
            }
        }

        let mut rest_centers = Vec::with_capacity(n);
        let mut rx = rest_start_x;
        for i in 0..n {
            let slot_w =
                item_rest_extent(self.items[i].is_spacer, config) * self.items[i].presence;
            rest_centers.push(rx + slot_w * 0.5);
            rx += slot_w;
            if i + 1 < n {
                let w = gap_presence_weight(&self.items, i);
                rx += gap_between(self.items[i].section, self.items[i + 1].section, config) * w;
            }
        }

        // 1. Ampliación gaussiana de iconos (congelada mientras el menú contextual está abierto;
        //    los espaciadores conservan su ranura compacta 0.5× sin magnificarse)
        let menu_open = self.is_menu_open();
        for (i, item) in self.items.iter_mut().enumerate() {
            let rest = item_rest_extent(item.is_spacer, config);
            let target = if item.is_spacer {
                rest
            } else if menu_open {
                item.current_size.max(rest)
            } else {
                match active_cursor_x {
                    Some(cx) if max_delta > 0.0 => {
                        let dist = cx - rest_centers[i];
                        config.icon_size + max_delta * (-(dist * dist) / two_sigma_sq).exp()
                    }
                    _ => rest,
                }
            };

            let diff = target - item.current_size;
            if diff.abs() > 0.08 {
                item.current_size += diff * factor;
                animating = true;
            } else {
                item.current_size = target;
            }
        }

        // 2. Ancho elástico de la píldora incluyendo separadores
        let content_w = current_content_width(&self.items, config);
        let target_pill_w = content_w + config.pill_padding_x * 2.0;

        let pw_diff = target_pill_w - self.current_pill_width;
        if pw_diff.abs() > 0.08 {
            self.current_pill_width += pw_diff * factor;
            animating = true;
        } else {
            self.current_pill_width = target_pill_w;
        }

        // 3. Opacidad suave de los puntos indicadores, badges y barras de progreso
        let prog_factor = (1.0 - (-16.0 * dt_secs).exp()).clamp(0.0, 1.0);
        for item in &mut self.items {
            let target_alpha = if config.show_indicators && item.running {
                1.0
            } else {
                0.0
            };
            let diff = target_alpha - item.dot_opacity;
            if diff.abs() > 0.005 {
                item.dot_opacity += diff * dot_factor;
                animating = true;
            } else {
                item.dot_opacity = target_alpha;
            }

            let target_badge = if config.show_badges && item.badge_count > 0 {
                1.0
            } else {
                0.0
            };
            let b_diff = target_badge - item.badge_opacity;
            if b_diff.abs() > 0.005 {
                item.badge_opacity += b_diff * dot_factor;
                animating = true;
            } else {
                item.badge_opacity = target_badge;
            }

            let target_prog_alpha = if item.progress_visible { 1.0 } else { 0.0 };
            let pa_diff = target_prog_alpha - item.progress_opacity;
            if pa_diff.abs() > 0.005 {
                item.progress_opacity += pa_diff * dot_factor;
                animating = true;
            } else {
                item.progress_opacity = target_prog_alpha;
            }

            let p_diff = item.progress_target - item.progress_current;
            if item.progress_opacity > 0.005 && p_diff.abs() > 0.002 {
                item.progress_current += p_diff * prog_factor;
                animating = true;
            } else {
                item.progress_current = item.progress_target;
            }

            let target_icon_alpha = if config.dim_minimized && item.running && item.minimized {
                0.55
            } else {
                1.0
            };
            let i_diff = target_icon_alpha - item.icon_opacity;
            if i_diff.abs() > 0.005 {
                item.icon_opacity += i_diff * dot_factor;
                animating = true;
            } else {
                item.icon_opacity = target_icon_alpha;
            }
        }

        // 4. Física de rebote al abrir
        for item in &mut self.items {
            if !item.bounce.is_animating() {
                continue;
            }
            item.bounce.elapsed += dt_secs;
            if !item.demands_attention && item.bounce.elapsed >= BOUNCE_MAX_SECS {
                item.bounce.active = false;
            }
            item.bounce.phase += dt_secs / BOUNCE_CYCLE_SECS;
            if item.bounce.phase >= 1.0 {
                if item.bounce.active {
                    item.bounce.phase -= 1.0;
                } else {
                    item.bounce.phase = 0.0;
                }
            }
            if item.bounce.is_animating() {
                animating = true;
            }
        }

        self.hovered_index = self.hit_test(config);

        // 5. Tooltip flotante con seguimiento suave y fundido de opacidad
        let active_tooltip_idx = if config.show_tooltips
            && self.menu.is_none()
            && !self.hidden
            && self.hide_progress < 0.15
            && self.pressed_index.is_none()
        {
            self.hovered_index.filter(|&i| {
                self.items
                    .get(i)
                    .is_some_and(|it| !it.is_spacer && !it.bounce.is_animating())
            })
        } else {
            None
        };

        let target_tip_alpha = if let Some(idx) = active_tooltip_idx {
            if let Some((tx, ty)) = self.icon_tooltip_anchor(idx, config) {
                self.tooltip_label = Some(self.items[idx].label.clone());
                if !self.tooltip_has_pos || self.tooltip_opacity < 0.05 {
                    self.tooltip_anchor_x = tx;
                    self.tooltip_anchor_y = ty;
                    self.tooltip_has_pos = true;
                } else {
                    let glide = (1.0 - (-26.0 * dt_secs).exp()).clamp(0.0, 1.0);
                    let dx = tx - self.tooltip_anchor_x;
                    let dy = ty - self.tooltip_anchor_y;
                    if dx.abs() > 0.2 || dy.abs() > 0.2 {
                        self.tooltip_anchor_x += dx * glide;
                        self.tooltip_anchor_y += dy * glide;
                        animating = true;
                    } else {
                        self.tooltip_anchor_x = tx;
                        self.tooltip_anchor_y = ty;
                    }
                }
                1.0
            } else {
                0.0
            }
        } else {
            0.0
        };

        let tip_diff = target_tip_alpha - self.tooltip_opacity;
        if tip_diff.abs() > 0.005 {
            let speed = if target_tip_alpha > self.tooltip_opacity {
                22.0
            } else {
                18.0
            };
            let tip_factor = (1.0 - (-speed * dt_secs).exp()).clamp(0.0, 1.0);
            self.tooltip_opacity += tip_diff * tip_factor;
            animating = true;
        } else {
            self.tooltip_opacity = target_tip_alpha;
            if self.tooltip_opacity <= 0.001 {
                self.tooltip_has_pos = false;
            }
        }

        // 6. Fundido y hover del menú contextual
        let next_menu_hover = self.menu_hit_test(config);
        let mut remove_menu = false;
        if let Some(menu) = &mut self.menu {
            menu.hovered_item = next_menu_hover;
            let target_alpha = if menu.closing { 0.0 } else { 1.0 };
            let diff = target_alpha - menu.opacity;
            if diff.abs() > 0.005 {
                let speed = if menu.closing { 26.0 } else { 28.0 };
                let m_factor = (1.0 - (-speed * dt_secs).exp()).clamp(0.0, 1.0);
                menu.opacity += diff * m_factor;
                animating = true;
            } else {
                menu.opacity = target_alpha;
                if menu.closing {
                    remove_menu = true;
                }
            }
        }
        if remove_menu {
            self.menu = None;
        }

        animating
    }


}

#[cfg(test)]
mod tests;
