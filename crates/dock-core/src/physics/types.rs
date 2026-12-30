use crate::menu::MenuLayout;

#[derive(Debug, Clone, Copy)]
pub struct PillRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl PillRect {
    pub fn center(&self) -> [f32; 2] {
        [self.x + self.width * 0.5, self.y + self.height * 0.5]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct IconSlot {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub size: f32,
    pub pressed: bool,
    pub opacity: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct DotSlot {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub opacity: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct BadgeSlot {
    /// Centro X del globo en coordenadas lógicas del lienzo.
    pub x: f32,
    /// Centro Y del globo en coordenadas lógicas del lienzo.
    pub y: f32,
    pub scale: f32,
    pub count: u64,
    pub opacity: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct ProgressSlot {
    /// Rectángulo lógico `(x, y, width, height)` de la pista en la base del ícono.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Progreso interpolado en `[0.0, 1.0]`.
    pub progress: f32,
    /// Opacidad suave `[0.0, 1.0]` para entrada/salida y presencia del ícono.
    pub opacity: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct DividerSlot {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone)]
pub struct TooltipSlot {
    pub label: String,
    /// Centro X del icono objetivo en coordenadas lógicas del lienzo.
    pub anchor_x: f32,
    /// Coordenada Y donde descansa la punta inferior de la flecha del tooltip.
    pub anchor_y: f32,
    pub opacity: f32,
    pub position: crate::DockPosition,
}

#[derive(Debug, Clone)]
pub struct FrameLayout {
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub pill: PillRect,
    pub icons: Vec<IconSlot>,
    pub dots: Vec<DotSlot>,
    pub badges: Vec<BadgeSlot>,
    pub progress_bars: Vec<ProgressSlot>,
    pub dividers: Vec<DividerSlot>,
    pub tooltip: Option<TooltipSlot>,
    pub menu: Option<MenuLayout>,
    pub hide_progress: f32,
}
