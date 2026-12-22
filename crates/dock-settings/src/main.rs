mod system;
mod tabs;
mod theme;
mod widgets;

use dock_core::i18n_settings::settings_strings;
use dock_core::DockConfig;
use eframe::egui;

use system::{is_autostart_enabled, sync_autostart_file};
use theme::{apply_kde_theme, blend_color, configure_system_font, detect_available_font_weights};
use widgets::sidebar_nav_item;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Appearance,
    Behavior,
    Pinned,
    About,
}

struct SettingsApp {
    config: DockConfig,
    tab: Tab,
    new_app_id: String,
    autostart: bool,
    dirty: bool,
    copied_email: bool,
    available_weights: Vec<(u16, &'static str)>,
}

impl SettingsApp {
    fn new() -> Self {
        Self {
            config: DockConfig::load_or_create(),
            tab: Tab::Appearance,
            new_app_id: String::new(),
            autostart: is_autostart_enabled(),
            dirty: false,
            copied_email: false,
            available_weights: detect_available_font_weights(),
        }
    }

    fn save_if_dirty(&mut self) {
        if self.dirty {
            // Si no estamos editando la pestaña de Apps fijadas, preservar los cambios
            // hechos desde el dock (Drag & Drop o menú contextual)
            let on_disk = DockConfig::load_or_create();
            if self.tab != Tab::Pinned && !on_disk.pinned_apps.is_empty() {
                self.config.pinned_apps = on_disk.pinned_apps;
            }
            self.config.pinned_folders = on_disk.pinned_folders;
            self.config.save();
            sync_autostart_file(self.autostart);
            self.dirty = false;
        }
    }
}

impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let t = settings_strings(self.config.language);

        // Barra inferior estilo KDE (Restaurar a la izquierda; Aplicar / Aceptar a la derecha)
        egui::TopBottomPanel::bottom("settings_footer")
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(t.restore_defaults).clicked() {
                        let pinned = self.config.pinned_apps.clone();
                        self.config = DockConfig::default();
                        self.config.pinned_apps = pinned;
                        self.dirty = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t.ok).clicked() {
                            self.save_if_dirty();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.add_enabled(self.dirty, egui::Button::new(t.apply)).clicked() {
                            self.save_if_dirty();
                        }
                    });
                });
            });

        // Barra lateral izquierda estilo Preferencias del Sistema de KDE
        let sidebar_bg = blend_color(
            ctx.style().visuals.window_fill,
            ctx.style().visuals.extreme_bg_color,
            0.35,
        );
        egui::SidePanel::left("kde_sidebar")
            .resizable(false)
            .exact_width(170.0)
            .frame(
                egui::Frame::none()
                    .fill(sidebar_bg)
                    .stroke(ctx.style().visuals.widgets.noninteractive.bg_stroke)
                    .inner_margin(egui::Margin::symmetric(10.0, 14.0)),
            )
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("NeonPear Dock").heading().strong());
                ui.label(
                    egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .small()
                        .weak(),
                );
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                for (tab, label) in [
                    (Tab::Appearance, t.tab_appearance),
                    (Tab::Behavior, t.tab_behavior),
                    (Tab::Pinned, t.tab_pinned),
                    (Tab::About, t.tab_about),
                ] {
                    if sidebar_nav_item(ui, self.tab == tab, label) {
                        self.tab = tab;
                    }
                    ui.add_space(2.0);
                }
            });

        // Área principal con encabezado de sección y tarjetas en 2 columnas
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                let page_title = match self.tab {
                    Tab::Appearance => t.tab_appearance,
                    Tab::Behavior => t.tab_behavior,
                    Tab::Pinned => t.tab_pinned,
                    Tab::About => t.tab_about,
                };
                ui.heading(page_title);
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.show_current_tab(ui, ctx));
            });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(settings_strings(DockConfig::load_or_create().language).window_title)
            .with_app_id("neonpear-dock-settings")
            .with_inner_size([980.0, 660.0])
            .with_min_inner_size([780.0, 580.0]),
        ..Default::default()
    };
    eframe::run_native(
        "neonpear-dock-settings",
        options,
        Box::new(|cc| {
            configure_system_font(&cc.egui_ctx, dock_core::DockConfig::load_or_create().language);
            apply_kde_theme(&cc.egui_ctx);
            Ok(Box::new(SettingsApp::new()))
        }),
    )
}
