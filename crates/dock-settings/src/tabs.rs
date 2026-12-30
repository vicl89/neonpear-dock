use dock_core::i18n_settings::settings_strings;
use dock_core::{BlurMode, DockPosition, GlassTheme, HideMode, Language, MiddleClickAction};
use eframe::egui;

use crate::system::detect_connected_monitors;
use crate::theme::weight_label;
use crate::widgets::{form_card, labeled_slider};
use crate::{SettingsApp, Tab};

impl SettingsApp {
    pub(crate) fn show_current_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.tab {
            Tab::Appearance => self.show_appearance_tab(ui),
            Tab::Behavior => self.show_behavior_tab(ui, ctx),
            Tab::Pinned => self.show_pinned_tab(ui),
            Tab::About => self.show_about_tab(ui, ctx),
        }
    }

    fn show_appearance_tab(&mut self, ui: &mut egui::Ui) {
        let t = settings_strings(self.config.language);
        ui.columns(2, |cols| {
            // Columna izquierda: Tamaño/Magnificación + Geometría
            form_card(&mut cols[0], t.sec_size_mag, |ui| {
                if labeled_slider(
                    ui,
                    t.icon_base_size,
                    &mut self.config.icon_size,
                    28.0..=96.0,
                )
                {
                    if self.config.max_icon_size < self.config.icon_size {
                        self.config.max_icon_size = self.config.icon_size;
                    }
                    self.dirty = true;
                }
                if ui
                    .checkbox(
                        &mut self.config.magnification_enabled,
                        t.enable_magnification,
                    )
                    .changed()
                {
                    self.dirty = true;
                }
                ui.add_enabled_ui(self.config.magnification_enabled, |ui| {
                    if labeled_slider(
                        ui,
                        t.icon_max_size,
                        &mut self.config.max_icon_size,
                        self.config.icon_size..=128.0,
                    )
                    {
                        self.dirty = true;
                    }
                });
            });

            form_card(&mut cols[0], t.sec_geometry_glass, |ui| {
                if labeled_slider(
                    ui,
                    t.icon_spacing,
                    &mut self.config.icon_spacing,
                    2.0..=24.0,
                )
                {
                    self.dirty = true;
                }
                if labeled_slider(
                    ui,
                    t.pill_padding_x,
                    &mut self.config.pill_padding_x,
                    4.0..=32.0,
                )
                {
                    self.dirty = true;
                }
                if labeled_slider(
                    ui,
                    t.pill_padding_y,
                    &mut self.config.pill_padding_y,
                    4.0..=28.0,
                )
                {
                    self.dirty = true;
                }
                if labeled_slider(
                    ui,
                    t.corner_radius,
                    &mut self.config.corner_radius,
                    0.0..=36.0,
                )
                {
                    self.dirty = true;
                }
                if labeled_slider(
                    ui,
                    t.bottom_margin,
                    &mut self.config.bottom_margin,
                    0..=40,
                )
                {
                    self.dirty = true;
                }
            });

            // Columna derecha: Tema cristal y desenfoque
            form_card(&mut cols[1], t.glass_theme, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.glass_theme);
                    let theme_label = match self.config.glass_theme {
                        GlassTheme::Auto => t.theme_auto,
                        GlassTheme::Wallpaper => t.theme_wallpaper,
                        GlassTheme::Dark => t.theme_dark,
                        GlassTheme::Light => t.theme_light,
                        GlassTheme::Custom => t.theme_custom,
                    };
                    egui::ComboBox::from_id_salt("glass_theme")
                        .selected_text(theme_label)
                        .show_ui(ui, |ui| {
                            for (val, text) in [
                                (GlassTheme::Auto, t.theme_auto),
                                (GlassTheme::Wallpaper, t.theme_wallpaper),
                                (GlassTheme::Dark, t.theme_dark),
                                (GlassTheme::Light, t.theme_light),
                                (GlassTheme::Custom, t.theme_custom),
                            ] {
                                if ui
                                    .selectable_value(
                                        &mut self.config.glass_theme,
                                        val,
                                        text,
                                    )
                                    .changed()
                                {
                                    self.dirty = true;
                                }
                            }
                        });
                });
                if self.config.glass_theme == GlassTheme::Custom {
                    ui.horizontal(|ui| {
                        ui.label(t.tint_color);
                        if ui
                            .color_edit_button_srgb(&mut self.config.custom_tint)
                            .changed()
                        {
                            self.dirty = true;
                        }
                    });
                }
                if labeled_slider(
                    ui,
                    t.glass_opacity,
                    &mut self.config.glass_opacity,
                    0.0..=1.0,
                )
                {
                    self.dirty = true;
                }
                if labeled_slider(
                    ui,
                    t.border_intensity,
                    &mut self.config.border_intensity,
                    0.0..=2.0,
                )
                {
                    self.dirty = true;
                }
                ui.horizontal(|ui| {
                    ui.label(t.blur_mode);
                    egui::ComboBox::from_id_salt("blur_mode")
                        .selected_text(format!("{:?}", self.config.blur_mode))
                        .show_ui(ui, |ui| {
                            for mode in [
                                BlurMode::Auto,
                                BlurMode::Kwin,
                                BlurMode::External,
                                BlurMode::None,
                            ] {
                                if ui
                                    .selectable_value(
                                        &mut self.config.blur_mode,
                                        mode,
                                        format!("{mode:?}"),
                                    )
                                    .changed()
                                {
                                    self.dirty = true;
                                }
                            }
                        });
                });
            });

            form_card(&mut cols[1], t.sec_typography, |ui| {
                ui.label(egui::RichText::new(t.typo_tooltips).strong());
                if text_style_controls(
                    ui,
                    "tooltip_weight",
                    &mut self.config.tooltip_text,
                    &self.available_weights,
                    t.typo_size,
                    t.typo_weight,
                    t.typo_italic,
                    t.typo_underline,
                ) {
                    self.dirty = true;
                }
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(egui::RichText::new(t.typo_stacks).strong());
                if text_style_controls(
                    ui,
                    "stack_weight",
                    &mut self.config.stack_text,
                    &self.available_weights,
                    t.typo_size,
                    t.typo_weight,
                    t.typo_italic,
                    t.typo_underline,
                ) {
                    self.dirty = true;
                }
            });
        });
    }

    fn show_behavior_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = settings_strings(self.config.language);
        ui.columns(2, |cols| {
            // Columna izquierda: Idioma + Ocultado + Posición/Monitor
            form_card(&mut cols[0], t.sec_language, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.ui_language);
                    let current_lang = self.config.language;
                    egui::ComboBox::from_id_salt("language_selector")
                        .selected_text(current_lang.native_name(current_lang))
                        .show_ui(ui, |ui| {
                            for &lang in Language::ALL {
                                if ui
                                    .selectable_value(
                                        &mut self.config.language,
                                        lang,
                                        lang.native_name(current_lang),
                                    )
                                    .changed()
                                {
                                    self.dirty = true;
                                    let new_t = settings_strings(
                                        self.config.language,
                                    );
                                    ctx.send_viewport_cmd(
                                        egui::ViewportCommand::Title(
                                            new_t.window_title.to_owned(),
                                        ),
                                    );
                                }
                            }
                        });
                });
            });

            form_card(&mut cols[0], t.sec_hiding, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.hide_mode);
                    let label = match self.config.hide_mode {
                        HideMode::None => t.hide_none,
                        HideMode::AutoHide => t.hide_auto,
                        HideMode::DodgeWindows => t.hide_dodge_windows,
                        HideMode::DodgeActive => t.hide_dodge_active,
                    };
                    egui::ComboBox::from_id_salt("hide_mode")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for (val, text) in [
                                (HideMode::None, t.hide_none),
                                (HideMode::AutoHide, t.hide_auto),
                                (HideMode::DodgeWindows, t.hide_dodge_windows),
                                (HideMode::DodgeActive, t.hide_dodge_active),
                            ] {
                                if ui
                                    .selectable_value(
                                        &mut self.config.hide_mode,
                                        val,
                                        text,
                                    )
                                    .changed()
                                {
                                    self.dirty = true;
                                }
                            }
                        });
                });
                if labeled_slider(
                    ui,
                    t.auto_hide_delay,
                    &mut self.config.auto_hide_delay_ms,
                    0..=2000,
                )
                {
                    self.dirty = true;
                }
            });

            form_card(&mut cols[0], t.screen_position, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.screen_position);
                    let pos_label = match self.config.position {
                        DockPosition::Bottom => t.pos_bottom,
                        DockPosition::Top => t.pos_top,
                        DockPosition::Left => t.pos_left,
                        DockPosition::Right => t.pos_right,
                    };
                    egui::ComboBox::from_id_salt("dock_position")
                        .selected_text(pos_label)
                        .show_ui(ui, |ui| {
                            for (val, text) in [
                                (DockPosition::Bottom, t.pos_bottom),
                                (DockPosition::Top, t.pos_top),
                                (DockPosition::Left, t.pos_left),
                                (DockPosition::Right, t.pos_right),
                            ] {
                                if ui
                                    .selectable_value(
                                        &mut self.config.position,
                                        val,
                                        text,
                                    )
                                    .changed()
                                {
                                    self.dirty = true;
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label(t.monitor_optional);
                    let detected = detect_connected_monitors();
                    let current_label = self
                        .config
                        .monitor
                        .as_deref()
                        .filter(|m| !m.trim().is_empty())
                        .unwrap_or(t.monitor_follow_cursor);
                    egui::ComboBox::from_id_salt("monitor_select")
                        .width(180.0)
                        .selected_text(current_label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(
                                    self.config.monitor.is_none(),
                                    t.monitor_follow_cursor,
                                )
                                .clicked()
                            {
                                self.config.monitor = None;
                                self.dirty = true;
                            }
                            for mon in detected {
                                let selected = self
                                    .config
                                    .monitor
                                    .as_deref()
                                    .is_some_and(|m| m.eq_ignore_ascii_case(mon));
                                if ui.selectable_label(selected, mon).clicked() {
                                    self.config.monitor = Some(mon.clone());
                                    self.dirty = true;
                                }
                            }
                        });
                });
            });

            form_card(&mut cols[0], t.sec_interaction, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.middle_click_action);
                    let action_label = match self.config.middle_click_action {
                        MiddleClickAction::NewInstance => t.middle_click_new_instance,
                        MiddleClickAction::CloseActiveWindow => t.middle_click_close_active,
                        MiddleClickAction::MinimizeAll => t.middle_click_minimize_all,
                        MiddleClickAction::None => t.middle_click_none,
                    };
                    egui::ComboBox::from_id_salt("middle_click_action")
                        .selected_text(action_label)
                        .show_ui(ui, |ui| {
                            for (val, text) in [
                                (
                                    MiddleClickAction::NewInstance,
                                    t.middle_click_new_instance,
                                ),
                                (
                                    MiddleClickAction::CloseActiveWindow,
                                    t.middle_click_close_active,
                                ),
                                (
                                    MiddleClickAction::MinimizeAll,
                                    t.middle_click_minimize_all,
                                ),
                                (MiddleClickAction::None, t.middle_click_none),
                            ] {
                                if ui
                                    .selectable_value(
                                        &mut self.config.middle_click_action,
                                        val,
                                        text,
                                    )
                                    .changed()
                                {
                                    self.dirty = true;
                                }
                            }
                        });
                });
            });

            // Columna derecha: Indicadores + Secciones del dock
            form_card(&mut cols[1], t.sec_indicators, |ui| {
                for (val, text) in [
                    (&mut self.config.show_indicators, t.show_indicators),
                    (&mut self.config.show_badges, t.show_badges),
                    (&mut self.config.animate_opening, t.animate_opening),
                    (
                        &mut self.config.bounce_on_attention,
                        t.bounce_on_attention,
                    ),
                    (&mut self.config.dim_minimized, t.dim_minimized),
                    (&mut self.config.show_tooltips, t.show_tooltips),
                    (
                        &mut self.config.show_window_previews,
                        t.show_window_previews,
                    ),
                ] {
                    if ui.checkbox(val, text).changed() {
                        self.dirty = true;
                    }
                }
                ui.add_enabled_ui(self.config.show_window_previews, |ui| {
                    ui.indent("aero_peek_indent", |ui| {
                        if ui.checkbox(&mut self.config.aero_peek, t.aero_peek).changed() {
                            self.dirty = true;
                        }
                        ui.add_space(4.0);
                        ui.label(t.window_preview_scale);
                        let min_scale = dock_core::preview::PREVIEW_SCALE_MIN;
                        let max_scale = dock_core::preview::PREVIEW_SCALE_MAX;
                        let min_pct = (min_scale * 100.0).round();
                        let max_pct = (max_scale * 100.0).round();
                        let mut pct =
                            (self.config.window_preview_scale.clamp(min_scale, max_scale) * 100.0)
                                .round();
                        if ui
                            .add(
                                egui::Slider::new(&mut pct, min_pct..=max_pct)
                                    .step_by(5.0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            self.config.window_preview_scale =
                                (pct / 100.0).clamp(min_scale, max_scale);
                            self.dirty = true;
                        }
                    });
                });
                if ui
                    .checkbox(&mut self.config.show_media_previews, t.show_media_previews)
                    .changed()
                {
                    self.dirty = true;
                }
            });

            form_card(&mut cols[1], t.sec_dock_sections, |ui| {
                if ui.checkbox(&mut self.autostart, t.autostart).changed() {
                    self.dirty = true;
                }
                if ui
                    .checkbox(&mut self.config.show_launchpad, t.show_launchpad)
                    .changed()
                {
                    self.dirty = true;
                }
                if ui
                    .checkbox(&mut self.config.show_trash, t.show_trash)
                    .changed()
                {
                    self.dirty = true;
                }
                if ui
                    .checkbox(
                        &mut self.config.show_mounted_drives,
                        t.show_mounted_drives,
                    )
                    .changed()
                {
                    self.dirty = true;
                }
                if ui
                    .checkbox(
                        &mut self.config.active_apps_only,
                        t.active_apps_only,
                    )
                    .changed()
                {
                    self.dirty = true;
                }
                if ui
                    .checkbox(
                        &mut self.config.current_desktop_only,
                        t.current_desktop_only,
                    )
                    .changed()
                {
                    self.dirty = true;
                }
                if ui
                    .checkbox(
                        &mut self.config.current_activity_only,
                        t.current_activity_only,
                    )
                    .changed()
                {
                    self.dirty = true;
                }
                ui.add_enabled_ui(!self.config.active_apps_only, |ui| {
                    if ui
                        .checkbox(
                            &mut self.config.show_recent_apps,
                            t.show_recent_apps,
                        )
                        .changed()
                    {
                        self.dirty = true;
                    }
                });
                ui.add_enabled_ui(
                    self.config.show_recent_apps
                        && !self.config.active_apps_only,
                    |ui| {
                        if labeled_slider(
                            ui,
                            t.max_recent_apps,
                            &mut self.config.max_recent_apps,
                            0..=10,
                        )
                        {
                            self.dirty = true;
                        }
                    },
                );
            });
        });
    }

    fn show_pinned_tab(&mut self, ui: &mut egui::Ui) {
        let t = settings_strings(self.config.language);
        form_card(ui, t.sec_pinned, |ui| {
            ui.label(egui::RichText::new(t.pinned_instant_hint).weak());
            ui.add_space(6.0);

            let mut swap_op: Option<(usize, usize)> = None;
            let mut remove_idx: Option<usize> = None;
            let len = self.config.pinned_apps.len();

            for (idx, app_id) in self.config.pinned_apps.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{}. {app_id}", idx + 1));
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui.button(t.remove).clicked() {
                                remove_idx = Some(idx);
                            }
                            if ui
                                .add_enabled(
                                    idx + 1 < len,
                                    egui::Button::new("⬇"),
                                )
                                .clicked()
                            {
                                swap_op = Some((idx, idx + 1));
                            }
                            if ui
                                .add_enabled(idx > 0, egui::Button::new("⬆"))
                                .clicked()
                            {
                                swap_op = Some((idx, idx - 1));
                            }
                        },
                    );
                });
                if idx + 1 < len {
                    ui.separator();
                }
            }

            if let Some((a, b)) = swap_op {
                self.config.pinned_apps.swap(a, b);
                self.dirty = true;
            }
            if let Some(idx) = remove_idx {
                self.config.pinned_apps.remove(idx);
                self.dirty = true;
            }
        });

        form_card(ui, t.add_desktop_id, |ui| {
            ui.horizontal(|ui| {
                let resp = ui.text_edit_singleline(&mut self.new_app_id);
                let enter = resp.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button(t.add).clicked() || enter)
                    && !self.new_app_id.trim().is_empty()
                {
                    self.config
                        .pinned_apps
                        .push(self.new_app_id.trim().to_string());
                    self.new_app_id.clear();
                    self.dirty = true;
                }
            });
        });
    }

    fn show_about_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = settings_strings(self.config.language);
        form_card(ui, "NeonPear Dock", |ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{}{}{}",
                    t.about_subtitle_prefix,
                    env!("CARGO_PKG_VERSION"),
                    t.about_subtitle_suffix
                ))
                .weak(),
            );
            ui.add_space(8.0);

            egui::Grid::new("about_grid")
                .num_columns(2)
                .min_col_width(120.0)
                .spacing([24.0, 8.0])
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode =
                        Some(egui::TextWrapMode::Extend);
                    ui.strong(t.about_author);
                    ui.label("FVidriales");
                    ui.end_row();

                    ui.strong(t.about_license);
                    ui.label("MIT");
                    ui.end_row();

                    ui.strong(t.about_tech);
                    ui.label("Rust · Wayland (wlr-layer-shell) · wgpu");
                    ui.end_row();

                    ui.strong(t.about_contact);
                    ui.horizontal(|ui| {
                        ui.label("fernando.vidriales.89@gmail.com");
                        if ui.small_button(t.copy).clicked() {
                            ctx.copy_text(
                                "fernando.vidriales.89@gmail.com".to_owned(),
                            );
                            self.copied_email = true;
                        }
                        if self.copied_email {
                            ui.label(
                                egui::RichText::new(t.copied)
                                    .small()
                                    .color(egui::Color32::from_rgb(
                                        166, 227, 161,
                                    )),
                            );
                        }
                    });
                    ui.end_row();
                });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.hyperlink_to(
                    t.github_repo,
                    "https://github.com/vicl89/neonpear-dock",
                );
                ui.label("·");
                ui.hyperlink_to(
                    t.support_paypal,
                    "https://paypal.me/fvidriales",
                );
            });

            ui.add_space(8.0);
            ui.label(egui::RichText::new(t.about_footer).small().weak());
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn text_style_controls(
    ui: &mut egui::Ui,
    combo_id: &str,
    style: &mut dock_core::TextStyleConfig,
    available_weights: &[(u16, &'static str)],
    size_label: &str,
    weight_lbl: &str,
    italic_lbl: &str,
    underline_lbl: &str,
) -> bool {
    let mut changed = false;
    if labeled_slider(ui, size_label, &mut style.size_px, 9.0..=24.0) {
        changed = true;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(weight_lbl);
        let current_name = available_weights
            .iter()
            .find(|(w, _)| *w == style.weight)
            .map_or_else(|| weight_label(style.weight), |(_, n)| *n);
        egui::ComboBox::from_id_salt(combo_id)
            .width(105.0)
            .selected_text(current_name)
            .show_ui(ui, |ui| {
                for &(w, name) in available_weights {
                    if ui.selectable_value(&mut style.weight, w, name).changed() {
                        changed = true;
                    }
                }
            });
        if ui.checkbox(&mut style.italic, italic_lbl).changed() {
            changed = true;
        }
        if ui.checkbox(&mut style.underline, underline_lbl).changed() {
            changed = true;
        }
    });
    changed
}
