pub mod i18n;
pub mod i18n_settings;
pub use i18n::Language;
pub mod desktop;
pub mod media;
pub mod menu;
pub mod physics;
pub mod preview;
pub mod wallpaper;

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockPosition {
    Bottom,
    Top,
    Left,
    Right,
}

impl DockPosition {
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GlassTheme {
    Auto,
    Wallpaper,
    Dark,
    Light,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlurMode {
    Auto,
    Kwin,
    External,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HideMode {
    /// Siempre visible; reserva zona exclusiva en el borde inferior.
    None,
    /// Se oculta siempre que el cursor sale del dock.
    AutoHide,
    /// Ocultamiento inteligente: se oculta solo cuando una ventana maximizada o flotante toca el dock.
    DodgeWindows,
    /// Ocultamiento inteligente solo frente a la ventana activa.
    DodgeActive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MiddleClickAction {
    /// Lanza una nueva instancia de la aplicación (comportamiento por defecto).
    #[default]
    NewInstance,
    /// Cierra la ventana activa de la aplicación (o la más reciente si ninguna tiene el foco).
    CloseActiveWindow,
    /// Minimiza todas las ventanas abiertas de la aplicación.
    MinimizeAll,
    /// No realiza ninguna acción sobre aplicaciones.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderViewMode {
    #[default]
    Auto,
    Fan,
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FolderSortOrder {
    #[default]
    DateModified,
    Name,
    Type,
}

pub const CURRENT_CONFIG_VERSION: u32 = 1;

#[derive(Debug, Deserialize, Default)]
struct LegacyConfigHints {
    config_version: Option<u32>,
    hide_mode: Option<HideMode>,
    auto_hide: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextStyleConfig {
    pub size_px: f32,
    pub weight: u16,
    pub italic: bool,
    pub underline: bool,
}

impl TextStyleConfig {
    pub fn default_tooltip() -> Self {
        Self {
            size_px: 13.0,
            weight: 500,
            italic: false,
            underline: false,
        }
    }

    pub fn default_stack() -> Self {
        Self {
            size_px: 14.2,
            weight: 500,
            italic: false,
            underline: false,
        }
    }
}

impl Default for TextStyleConfig {
    fn default() -> Self {
        Self::default_tooltip()
    }
}

fn default_window_preview_scale() -> f32 {
    preview::PREVIEW_SCALE_DEFAULT
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockConfig {
    pub config_version: u32,
    pub namespace: String,
    pub icon_size: f32,
    pub max_icon_size: f32,
    pub magnification_enabled: bool,
    pub show_indicators: bool,
    pub show_badges: bool,
    pub animate_opening: bool,
    pub bounce_on_attention: bool,
    pub dim_minimized: bool,
    pub show_tooltips: bool,
    pub show_window_previews: bool,
    #[serde(default = "default_true")]
    pub show_media_previews: bool,
    pub aero_peek: bool,
    #[serde(default = "default_window_preview_scale")]
    pub window_preview_scale: f32,
    pub hide_mode: HideMode,
    pub auto_hide_delay_ms: u64,
    #[serde(default)]
    pub middle_click_action: MiddleClickAction,
    pub active_apps_only: bool,
    pub current_desktop_only: bool,
    #[serde(default)]
    pub current_activity_only: bool,
    pub show_recent_apps: bool,
    pub max_recent_apps: usize,
    pub show_launchpad: bool,
    pub show_trash: bool,
    pub show_mounted_drives: bool,
    pub pinned_folders: Vec<String>,
    pub folder_view_modes: std::collections::BTreeMap<String, FolderViewMode>,
    pub folder_sort_orders: std::collections::BTreeMap<String, FolderSortOrder>,
    pub icon_spacing: f32,
    pub pill_padding_x: f32,
    pub pill_padding_y: f32,
    pub corner_radius: f32,
    pub bottom_margin: i32,
    pub position: DockPosition,
    pub monitor: Option<String>,
    pub blur_mode: BlurMode,
    pub glass_theme: GlassTheme,
    pub glass_opacity: f32,
    pub border_intensity: f32,
    pub custom_tint: [u8; 3],
    pub language: Language,
    #[serde(default = "TextStyleConfig::default_tooltip")]
    pub tooltip_text: TextStyleConfig,
    #[serde(default = "TextStyleConfig::default_stack")]
    pub stack_text: TextStyleConfig,
    pub pinned_apps: Vec<String>,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            config_version: CURRENT_CONFIG_VERSION,
            namespace: "neonpear-dock".to_string(),
            icon_size: 48.0,
            max_icon_size: 76.0,
            magnification_enabled: true,
            show_indicators: true,
            show_badges: true,
            animate_opening: true,
            bounce_on_attention: true,
            dim_minimized: true,
            show_tooltips: true,
            show_window_previews: true,
            show_media_previews: true,
            aero_peek: true,
            window_preview_scale: preview::PREVIEW_SCALE_DEFAULT,
            hide_mode: HideMode::DodgeWindows,
            auto_hide_delay_ms: 450,
            middle_click_action: MiddleClickAction::default(),
            active_apps_only: false,
            current_desktop_only: false,
            current_activity_only: false,
            show_recent_apps: true,
            max_recent_apps: 3,
            show_launchpad: false,
            show_trash: true,
            show_mounted_drives: true,
            pinned_folders: Vec::new(),
            folder_view_modes: std::collections::BTreeMap::new(),
            folder_sort_orders: std::collections::BTreeMap::new(),
            icon_spacing: 8.0,
            pill_padding_x: 12.0,
            pill_padding_y: 10.0,
            corner_radius: 20.0,
            bottom_margin: 10,
            position: DockPosition::Bottom,
            monitor: None,
            blur_mode: BlurMode::Auto,
            glass_theme: GlassTheme::Auto,
            glass_opacity: 0.50,
            border_intensity: 1.0,
            custom_tint: [30, 30, 46],
            language: Language::Auto,
            tooltip_text: TextStyleConfig::default_tooltip(),
            stack_text: TextStyleConfig::default_stack(),
            pinned_apps: vec![
                "org.kde.dolphin".into(),
                "kitty".into(),
                "systemsettings".into(),
                "org.kde.discover".into(),
            ],
        }
    }
}

impl DockConfig {
    pub fn config_path() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("neonpear-dock").join("config.toml"))
    }

    pub fn effective_hide_mode(&self) -> HideMode {
        self.hide_mode
    }

    pub fn hiding_enabled(&self) -> bool {
        self.effective_hide_mode() != HideMode::None
    }

    /// Normaliza valores fuera de rango provenientes de ediciones manuales o versiones previas.
    pub fn sanitize(&mut self) {
        if self.namespace.trim().is_empty() {
            self.namespace = "neonpear-dock".to_string();
        }
        self.icon_size = self.icon_size.clamp(24.0, 128.0);
        self.max_icon_size = self.max_icon_size.clamp(self.icon_size, 192.0);
        self.icon_spacing = self.icon_spacing.clamp(0.0, 48.0);
        self.pill_padding_x = self.pill_padding_x.clamp(0.0, 64.0);
        self.pill_padding_y = self.pill_padding_y.clamp(0.0, 64.0);
        self.corner_radius = self.corner_radius.clamp(0.0, 64.0);
        self.bottom_margin = self.bottom_margin.clamp(0, 128);
        self.glass_opacity = self.glass_opacity.clamp(0.0, 1.0);
        self.border_intensity = self.border_intensity.clamp(0.0, 2.0);
        if !self.window_preview_scale.is_finite() {
            self.window_preview_scale = preview::PREVIEW_SCALE_DEFAULT;
        }
        self.window_preview_scale = self
            .window_preview_scale
            .clamp(preview::PREVIEW_SCALE_MIN, preview::PREVIEW_SCALE_MAX);
        self.auto_hide_delay_ms = self.auto_hide_delay_ms.clamp(0, 5000);
        self.max_recent_apps = self.max_recent_apps.clamp(0, 10);
        if self.monitor.as_deref().is_some_and(|m| m.trim().is_empty()) {
            self.monitor = None;
        }
    }

    /// Parsea `config.toml` aplicando migraciones de esquema heredado y saneamiento.
    /// Devuelve `(config, migrated)` donde `migrated` indica si conviene persistir el esquema actualizado.
    pub fn from_toml_str_with_status(raw: &str) -> Result<(Self, bool), toml::de::Error> {
        let hints: LegacyConfigHints = toml::from_str(raw)?;
        let mut cfg: Self = toml::from_str(raw)?;

        let source_version = hints.config_version.unwrap_or(0);
        let mut migrated = source_version < CURRENT_CONFIG_VERSION;

        if let Some(legacy_auto_hide) = hints.auto_hide {
            migrated = true;
            if legacy_auto_hide
                && matches!(hints.hide_mode, None | Some(HideMode::DodgeWindows))
            {
                cfg.hide_mode = HideMode::AutoHide;
            }
        }

        cfg.config_version = CURRENT_CONFIG_VERSION;
        cfg.sanitize();
        Ok((cfg, migrated))
    }

    /// Parsea `config.toml` aplicando migraciones y saneamiento.
    pub fn from_toml_str(raw: &str) -> Result<Self, toml::de::Error> {
        Self::from_toml_str_with_status(raw).map(|(cfg, _)| cfg)
    }

    pub fn load_or_create() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };

        if let Ok(raw) = fs::read_to_string(&path) {
            match Self::from_toml_str_with_status(&raw) {
                Ok((cfg, migrated)) => {
                    if migrated {
                        tracing::info!(
                            ?path,
                            version = CURRENT_CONFIG_VERSION,
                            "config.toml migrado al esquema actual"
                        );
                        cfg.save();
                    }
                    return cfg;
                }
                Err(err) => {
                    tracing::warn!(?path, "config.toml inválido ({err}); usando valores por defecto")
                }
            }
        }

        let cfg = Self::default();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(serialized) = toml::to_string_pretty(&cfg) {
            let _ = fs::write(&path, serialized);
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match toml::to_string_pretty(self) {
            Ok(serialized) => {
                let tmp_path = path.with_extension("toml.tmp");
                if let Err(err) = fs::write(&tmp_path, serialized)
                    .and_then(|_| fs::rename(&tmp_path, &path))
                {
                    let _ = fs::remove_file(&tmp_path);
                    tracing::error!(?path, "No se pudo guardar config.toml: {err}");
                } else {
                    tracing::info!(?path, "Configuración guardada");
                }
            }
            Err(err) => tracing::error!("No se pudo serializar config.toml: {err}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ThemeTransition {
    pub current: f32,
    pub target: f32,
    pub speed: f32,
}

impl Default for ThemeTransition {
    fn default() -> Self {
        Self {
            current: 0.0,
            target: 0.0,
            speed: 8.0,
        }
    }
}

impl ThemeTransition {
    pub fn set_dark(&mut self, dark: bool) {
        self.target = if dark { 1.0 } else { 0.0 };
    }

    pub fn is_animating(&self) -> bool {
        (self.current - self.target).abs() > 0.002
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        let diff = self.target - self.current;
        if diff.abs() <= 0.002 {
            self.current = self.target;
            return false;
        }
        let factor = (1.0 - (-self.speed * dt_secs).exp()).clamp(0.0, 1.0);
        self.current += diff * factor;
        self.is_animating()
    }
}

/// Transición suave para el tinte de cristal (`[r, g, b, alpha]` en `0.0..=1.0`).
/// Converge de forma exacta y detiene la animación en reposo (0 % CPU).
#[derive(Debug, Clone, Copy)]
pub struct GlassTintTransition {
    pub current: [f32; 4],
    pub target: [f32; 4],
    pub speed: f32,
}

impl Default for GlassTintTransition {
    fn default() -> Self {
        Self {
            current: [0.0; 4],
            target: [0.0; 4],
            speed: 8.0,
        }
    }
}

impl GlassTintTransition {
    pub fn set_target(&mut self, mut next: [f32; 4]) {
        // Al activar tinte desde cristal sin tinte (alpha == 0), igualar el RGB inicial
        // al objetivo para fundir limpiamente sin pasar por negro.
        if self.current[3] <= 0.002 && next[3] > 0.002 {
            self.current[0] = next[0];
            self.current[1] = next[1];
            self.current[2] = next[2];
        } else if next[3] <= 0.002 && self.current[3] > 0.002 {
            // Al volver al cristal estándar, mantener el RGB actual mientras el alpha baja a 0.
            next[0] = self.current[0];
            next[1] = self.current[1];
            next[2] = self.current[2];
        }
        self.target = next;
    }

    pub fn is_animating(&self) -> bool {
        self.current
            .iter()
            .zip(self.target.iter())
            .any(|(c, t)| (c - t).abs() > 0.002)
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        if !self.is_animating() {
            self.current = self.target;
            return false;
        }
        let factor = (1.0 - (-self.speed * dt_secs).exp()).clamp(0.0, 1.0);
        for (c, t) in self.current.iter_mut().zip(self.target.iter()) {
            *c += (*t - *c) * factor;
        }
        if !self.is_animating() {
            self.current = self.target;
            return false;
        }
        true
    }
}

/// Unidad extraíble (USB / tarjeta SD / disco externo) actualmente montada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountedDrive {
    /// Ruta del objeto D-Bus del bloque (ej. `/org/freedesktop/UDisks2/block_devices/sda1`).
    pub block_path: String,
    /// Ruta del objeto D-Bus del disco padre (para expulsión/apagado seguro).
    pub drive_path: String,
    /// Nombre visible en el tooltip (etiqueta de volumen o modelo del dispositivo).
    pub label: String,
    /// Punto de montaje en el sistema de archivos (ej. `/run/media/fernando/MI_USB`).
    pub mount_point: String,
    /// Nombre del ícono freedesktop a renderizar.
    pub icon_name: String,
}

pub mod stack;

impl DockConfig {
    pub fn folder_sort_order(&self, path: &str) -> FolderSortOrder {
        self.folder_sort_orders
            .get(path)
            .copied()
            .unwrap_or_default()
    }

    pub fn folder_view_mode(&self, path: &str) -> FolderViewMode {
        self.folder_view_modes.get(path).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod config_migration_tests {
    use super::*;

    #[test]
    fn default_config_roundtrip_preserves_schema_v1() {
        let default_cfg = DockConfig::default();
        let serialized = toml::to_string_pretty(&default_cfg).expect("serialización válida");

        assert!(serialized.contains("config_version = 1"));
        assert!(!serialized.lines().any(|l| l.starts_with("auto_hide =")));

        let (parsed, migrated) =
            DockConfig::from_toml_str_with_status(&serialized).expect("parseo válido");
        assert!(!migrated);
        assert_eq!(parsed, default_cfg);
    }

    #[test]
    fn migrates_legacy_auto_hide_without_hide_mode() {
        let raw = r#"
auto_hide = true
icon_size = 52.0
"#;
        let (cfg, migrated) = DockConfig::from_toml_str_with_status(raw).expect("parseo válido");
        assert!(migrated);
        assert_eq!(cfg.config_version, CURRENT_CONFIG_VERSION);
        assert_eq!(cfg.hide_mode, HideMode::AutoHide);
        assert_eq!(cfg.icon_size, 52.0);
    }

    #[test]
    fn migrates_legacy_auto_hide_with_dodge_windows() {
        let raw = r#"
hide_mode = "dodge-windows"
auto_hide = true
"#;
        let (cfg, migrated) = DockConfig::from_toml_str_with_status(raw).expect("parseo válido");
        assert!(migrated);
        assert_eq!(cfg.hide_mode, HideMode::AutoHide);
    }

    #[test]
    fn preserves_explicit_hide_mode_none_with_legacy_auto_hide_false() {
        let raw = r#"
hide_mode = "none"
auto_hide = false
"#;
        let (cfg, migrated) = DockConfig::from_toml_str_with_status(raw).expect("parseo válido");
        assert!(migrated);
        assert_eq!(cfg.hide_mode, HideMode::None);
        assert!(!cfg.hiding_enabled());
    }

    #[test]
    fn ignores_unknown_legacy_fields() {
        let raw = r#"
config_version = 1
legacy_removed_option = "obsolete"
icon_size = 56.0
"#;
        let (cfg, migrated) = DockConfig::from_toml_str_with_status(raw).expect("parseo válido");
        assert!(!migrated);
        assert_eq!(cfg.icon_size, 56.0);
    }

    #[test]
    fn sanitizes_out_of_range_values() {
        let raw = r#"
config_version = 1
namespace = "   "
icon_size = 8.0
max_icon_size = 12.0
glass_opacity = 2.5
border_intensity = -0.4
monitor = ""
"#;
        let cfg = DockConfig::from_toml_str(raw).expect("parseo válido");
        assert_eq!(cfg.namespace, "neonpear-dock");
        assert_eq!(cfg.icon_size, 24.0);
        assert_eq!(cfg.max_icon_size, 24.0);
        assert_eq!(cfg.glass_opacity, 1.0);
        assert_eq!(cfg.border_intensity, 0.0);
        assert_eq!(cfg.monitor, None);
    }

    #[test]
    fn migrates_v0_snapshot_preserving_user_preferences() {
        let raw = r#"
icon_size = 50.0
max_icon_size = 80.0
aero_peek = false
current_desktop_only = true
hide_mode = "dodge-active"
position = "left"
glass_theme = "custom"
custom_tint = [49, 50, 68]
language = "es"
pinned_apps = ["kitty", "brave-browser"]
pinned_folders = ["/home/fernando/Descargas"]

[folder_view_modes]
"/home/fernando/Descargas" = "grid"

[folder_sort_orders]
"/home/fernando/Descargas" = "name"
"#;
        let (cfg, migrated) = DockConfig::from_toml_str_with_status(raw).expect("parseo válido");
        assert!(migrated);
        assert_eq!(cfg.config_version, CURRENT_CONFIG_VERSION);
        assert_eq!(cfg.icon_size, 50.0);
        assert_eq!(cfg.max_icon_size, 80.0);
        assert!(!cfg.aero_peek);
        assert!(cfg.current_desktop_only);
        assert_eq!(cfg.hide_mode, HideMode::DodgeActive);
        assert_eq!(cfg.position, DockPosition::Left);
        assert_eq!(cfg.glass_theme, GlassTheme::Custom);
        assert_eq!(cfg.custom_tint, [49, 50, 68]);
        assert_eq!(cfg.language, Language::Es);
        assert_eq!(cfg.pinned_apps, vec!["kitty", "brave-browser"]);
        assert_eq!(
            cfg.folder_view_mode("/home/fernando/Descargas"),
            FolderViewMode::Grid
        );
        assert_eq!(
            cfg.folder_sort_order("/home/fernando/Descargas"),
            FolderSortOrder::Name
        );
    }

    #[test]
    fn middle_click_action_defaults_to_new_instance_when_missing() {
        let raw = r#"
config_version = 1
icon_size = 48.0
"#;
        let (cfg, migrated) = DockConfig::from_toml_str_with_status(raw).expect("parseo válido");
        assert!(!migrated);
        assert_eq!(cfg.middle_click_action, MiddleClickAction::NewInstance);
    }

    #[test]
    fn middle_click_action_roundtrip_all_variants() {
        let cases = [
            (MiddleClickAction::NewInstance, "new-instance"),
            (MiddleClickAction::CloseActiveWindow, "close-active-window"),
            (MiddleClickAction::MinimizeAll, "minimize-all"),
            (MiddleClickAction::None, "none"),
        ];

        for (variant, expected_toml) in cases {
            let cfg = DockConfig {
                middle_click_action: variant,
                ..Default::default()
            };
            let serialized = toml::to_string_pretty(&cfg).expect("serialización válida");
            assert!(
                serialized.contains(&format!("middle_click_action = \"{expected_toml}\"")),
                "TOML esperado para {variant:?}: {expected_toml}\n{serialized}"
            );
            let parsed = DockConfig::from_toml_str(&serialized).expect("parseo válido");
            assert_eq!(parsed.middle_click_action, variant);
        }
    }

    #[test]
    fn current_activity_only_defaults_to_false_when_missing() {
        let raw = r#"
config_version = 1
current_desktop_only = true
"#;
        let (cfg, migrated) = DockConfig::from_toml_str_with_status(raw).expect("parseo válido");
        assert!(!migrated);
        assert!(cfg.current_desktop_only);
        assert!(!cfg.current_activity_only);
    }

    #[test]
    fn current_activity_only_roundtrip_preserves_flag() {
        for enabled in [false, true] {
            let cfg = DockConfig {
                current_activity_only: enabled,
                ..Default::default()
            };
            let serialized = toml::to_string_pretty(&cfg).expect("serialización válida");
            assert!(
                serialized.contains(&format!("current_activity_only = {enabled}")),
                "TOML esperado para current_activity_only = {enabled}\n{serialized}"
            );
            let (parsed, migrated) =
                DockConfig::from_toml_str_with_status(&serialized).expect("parseo válido");
            assert!(!migrated);
            assert_eq!(parsed.current_activity_only, enabled);
        }
    }

    #[test]
    fn window_preview_scale_sanitizes_and_preserves_existing_configs() {
        let low = DockConfig::from_toml_str("config_version = 1\nwindow_preview_scale = 0.5\n")
            .expect("parseo válido");
        assert_eq!(low.window_preview_scale, preview::PREVIEW_SCALE_MIN);

        let high = DockConfig::from_toml_str("config_version = 1\nwindow_preview_scale = 2.5\n")
            .expect("parseo válido");
        assert_eq!(high.window_preview_scale, preview::PREVIEW_SCALE_MAX);

        for valid in [1.0_f32, 1.25, 1.5, 1.6] {
            let raw = format!("config_version = 1\nwindow_preview_scale = {valid}\n");
            let parsed = DockConfig::from_toml_str(&raw).expect("parseo válido");
            assert!((parsed.window_preview_scale - valid).abs() < 1e-4);
        }

        let mut nan_cfg = DockConfig {
            window_preview_scale: f32::NAN,
            ..Default::default()
        };
        nan_cfg.sanitize();
        assert_eq!(nan_cfg.window_preview_scale, preview::PREVIEW_SCALE_DEFAULT);
    }

    #[test]
    fn glass_theme_wallpaper_roundtrip_and_legacy_compatibility() {
        let cfg = DockConfig {
            glass_theme: GlassTheme::Wallpaper,
            ..Default::default()
        };
        let serialized = toml::to_string_pretty(&cfg).expect("serialización válida");
        assert!(
            serialized.contains("glass_theme = \"wallpaper\""),
            "TOML esperado para GlassTheme::Wallpaper:\n{serialized}"
        );
        let (parsed, migrated) =
            DockConfig::from_toml_str_with_status(&serialized).expect("parseo válido");
        assert!(!migrated);
        assert_eq!(parsed.glass_theme, GlassTheme::Wallpaper);

        // Un config.toml existente sin glass_theme sigue resolviendo a Auto sin migración destructiva
        let legacy_v1 = "config_version = 1\nicon_size = 48.0\n";
        let (parsed_legacy, migrated_legacy) =
            DockConfig::from_toml_str_with_status(legacy_v1).expect("parseo válido");
        assert!(!migrated_legacy);
        assert_eq!(parsed_legacy.glass_theme, GlassTheme::Auto);
    }

    #[test]
    fn glass_tint_transition_converges_cleanly_to_rest() {
        let mut tr = GlassTintTransition::default();
        tr.set_target([0.2, 0.3, 0.5, 1.0]);
        assert!(tr.is_animating());
        // No debe cruzar por negro al iniciar desde alpha=0
        assert!((tr.current[0] - 0.2).abs() < 1e-6);
        assert!((tr.current[3] - 0.0).abs() < 1e-6);

        let mut steps = 0;
        while tr.step(0.016) && steps < 300 {
            steps += 1;
        }
        assert!(!tr.is_animating());
        assert_eq!(tr.current, [0.2, 0.3, 0.5, 1.0]);
    }

    #[test]
    fn show_media_previews_defaults_to_true_and_roundtrips() {
        let legacy_v1 = "config_version = 1\nshow_window_previews = true\n";
        let (parsed_legacy, migrated) =
            DockConfig::from_toml_str_with_status(legacy_v1).expect("parseo válido");
        assert!(!migrated);
        assert!(parsed_legacy.show_media_previews);

        for enabled in [false, true] {
            let cfg = DockConfig {
                show_media_previews: enabled,
                ..Default::default()
            };
            let serialized = toml::to_string_pretty(&cfg).expect("serialización válida");
            assert!(serialized.contains(&format!("show_media_previews = {enabled}")));
            let (parsed, migrated) =
                DockConfig::from_toml_str_with_status(&serialized).expect("parseo válido");
            assert!(!migrated);
            assert_eq!(parsed.show_media_previews, enabled);
        }
    }
}
