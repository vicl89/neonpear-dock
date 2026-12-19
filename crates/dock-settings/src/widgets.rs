use eframe::egui;

/// Contenedor tipo Kirigami `FormCard` para agrupar ajustes relacionados.
pub(crate) fn form_card(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    let visuals = ui.visuals().clone();
    let frame = egui::Frame::none()
        .fill(visuals.faint_bg_color)
        .stroke(visuals.widgets.noninteractive.bg_stroke)
        .rounding(egui::Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(14.0, 12.0));

    frame.show(ui, |ui| {
        let w = ui.available_width();
        ui.set_min_width(w);
        ui.set_max_width(w);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.label(egui::RichText::new(title.trim_end_matches(':')).strong());
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(6.0);
        add_contents(ui);
    });
    ui.add_space(10.0);
}

/// Deslizador con etiqueta superior y ancho adaptado a la tarjeta (evita empalmes).
pub(crate) fn labeled_slider<Num: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
) -> bool {
    ui.label(label);
    let prev = ui.spacing().slider_width;
    ui.spacing_mut().slider_width = (ui.available_width() - 78.0).max(90.0);
    let changed = ui.add(egui::Slider::new(value, range)).changed();
    ui.spacing_mut().slider_width = prev;
    ui.add_space(4.0);
    changed
}

/// Botón de navegación estilo lista lateral de Preferencias del Sistema de KDE.
pub(crate) fn sidebar_nav_item(ui: &mut egui::Ui, selected: bool, label: &str) -> bool {
    let row_h = (ui.text_style_height(&egui::TextStyle::Body) * 2.1).max(32.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());

    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let bg = if selected {
            visuals.selection.bg_fill
        } else if response.hovered() {
            visuals.widgets.hovered.bg_fill
        } else {
            egui::Color32::TRANSPARENT
        };
        let text_color = if selected {
            visuals.selection.stroke.color
        } else {
            visuals.text_color()
        };

        ui.painter()
            .rect_filled(rect, egui::Rounding::same(6.0), bg);
        ui.painter().text(
            egui::pos2(rect.left() + 12.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::TextStyle::Body.resolve(ui.style()),
            text_color,
        );
    }

    response.clicked()
}
