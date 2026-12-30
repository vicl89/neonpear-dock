use super::*;
use crate::desktop::{DesktopApp, DockSection};
use crate::DockPosition;
use crate::menu::{build_dock_quick_menu, layout_item_rects, measure_menu};

fn sample_app_entry(id: &str, section: DockSection) -> DockEntry {
    DockEntry::from_app(
        DesktopApp {
            id: id.to_string(),
            name: id.to_string(),
            exec: id.to_string(),
            exec_binary: Some(id.to_string()),
            startup_wm_class: None,
            icon_name: id.to_string(),
            icon_path: None,
            actions: Vec::new(),
        },
        section,
    )
}

fn sample_entries(count: usize) -> Vec<DockEntry> {
    (0..count)
        .map(|i| sample_app_entry(&format!("item-{i}"), DockSection::Pinned))
        .collect()
}

#[test]
fn dock_position_orientation_flags() {
    assert!(!DockPosition::Bottom.is_vertical());
    assert!(!DockPosition::Top.is_vertical());
    assert!(DockPosition::Left.is_vertical());
    assert!(DockPosition::Right.is_vertical());
}

#[test]
fn auto_scaling_shrinks_and_restores_metrics() {
    let config = DockConfig::default();
    let entries = sample_entries(24);
    let mut physics = DockPhysics::new(&entries, &config);

    // Sin límite de monitor, mantiene el tamaño configurado
    let base_eff = physics.effective_config(&config);
    assert_eq!(base_eff.icon_size, config.icon_size);

    // Con un monitor estrecho, reduce proporcionalmente sin mutar `config`
    assert!(physics.set_max_axis_extent(Some(600.0)));
    let scaled_eff = physics.effective_config(&config);
    assert!(
        scaled_eff.icon_size < config.icon_size,
        "icon_size debería escalar hacia abajo (base={}, escalado={})",
        config.icon_size,
        scaled_eff.icon_size
    );

    // Al liberar el límite, recupera el tamaño original
    assert!(physics.set_max_axis_extent(None));
    let restored_eff = physics.effective_config(&config);
    assert_eq!(restored_eff.icon_size, config.icon_size);
}

#[test]
fn canvas_size_respects_orientation_in_four_positions() {
    let small = DockPhysics::new(&sample_entries(8), &DockConfig::default());
    let large = DockPhysics::new(&sample_entries(16), &DockConfig::default());

    for pos in [
        DockPosition::Bottom,
        DockPosition::Top,
        DockPosition::Left,
        DockPosition::Right,
    ] {
        let cfg = DockConfig {
            position: pos,
            ..Default::default()
        };
        let (w, h) = small.canvas_size(&cfg);
        let (lw, lh) = large.canvas_size(&cfg);
        let (pill_w, pill_h) = small.resting_pill_size(&cfg);

        assert!(w > 0 && h > 0, "canvas inválido para {pos:?}: {w}x{h}");
        assert!(
            (w as f32) >= pill_w && (h as f32) >= pill_h,
            "en {pos:?} el canvas ({w}x{h}) debe contener la píldora ({pill_w}x{pill_h})"
        );
        if pos.is_vertical() {
            assert!(lh > h, "en {pos:?} añadir íconos debe aumentar el alto ({h} -> {lh})");
            assert_eq!(lw, w, "en {pos:?} añadir íconos no debe cambiar el ancho ({w} vs {lw})");
        } else {
            assert!(lw > w, "en {pos:?} añadir íconos debe aumentar el ancho ({w} -> {lw})");
            assert_eq!(lh, h, "en {pos:?} añadir íconos no debe cambiar el alto ({h} vs {lh})");
        }
    }
}

#[test]
fn quick_menu_measurement_and_layout_match_items() {
    let cfg = DockConfig::default();
    let items = build_dock_quick_menu(&cfg);
    assert!(!items.is_empty());

    let (w, h, _) = measure_menu(&items);
    assert!(w > 0.0 && h > 0.0);

    let rects = layout_item_rects(10.0, 20.0, w, &items);
    assert_eq!(rects.len(), items.len());
    for rect in rects {
        assert!(rect[2] > 0.0 && rect[3] > 0.0);
    }
}

#[test]
fn dock_menu_opens_steps_and_closes_in_all_positions() {
    let entries = sample_entries(6);
    let mut physics = DockPhysics::new(&entries, &DockConfig::default());

    for pos in [
        DockPosition::Bottom,
        DockPosition::Top,
        DockPosition::Left,
        DockPosition::Right,
    ] {
        let cfg = DockConfig {
            position: pos,
            ..Default::default()
        };
        let items = build_dock_quick_menu(&cfg);

        assert!(physics.open_dock_menu(120.0, items));
        assert!(physics.is_menu_open());
        physics.step(0.016, &cfg);
        let _frame = physics.compute_frame(&cfg);

        assert!(physics.close_menu());
        assert!(!physics.is_menu_open());
    }
}

#[test]
fn hit_testing_matches_icon_centers_in_all_four_positions() {
    let entries = sample_entries(5);

    for pos in [
        DockPosition::Bottom,
        DockPosition::Top,
        DockPosition::Left,
        DockPosition::Right,
    ] {
        let cfg = DockConfig {
            position: pos,
            ..Default::default()
        };
        let mut physics = DockPhysics::new(&entries, &cfg);
        let frame = physics.compute_frame(&cfg);
        assert_eq!(frame.icons.len(), entries.len());

        let target = 2;
        let slot = &frame.icons[target];
        let cx = slot.x + slot.size * 0.5;
        let cy = slot.y + slot.size * 0.5;

        physics.set_cursor(Some((cx, cy)));
        assert_eq!(
            physics.icon_at_cursor(&cfg),
            Some(target),
            "hit-test falló en posición {pos:?} para el ícono {target}"
        );

        physics.set_cursor(None);
        assert_eq!(physics.icon_at_cursor(&cfg), None);
    }
}

#[test]
fn magnification_scales_hovered_icon_above_resting_size() {
    let cfg = DockConfig::default();
    let entries = sample_entries(5);
    let mut physics = DockPhysics::new(&entries, &cfg);

    let rest_frame = physics.compute_frame(&cfg);
    let target = 2;
    let slot = &rest_frame.icons[target];
    let base_size = slot.size;

    physics.set_cursor(Some((slot.x + slot.size * 0.5, slot.y + slot.size * 0.5)));
    for _ in 0..40 {
        physics.step(0.016, &cfg);
    }

    let mag_frame = physics.compute_frame(&cfg);
    assert!(
        mag_frame.icons[target].size > base_size,
        "el ícono bajo el cursor debería magnificarse (base={base_size}, actual={})",
        mag_frame.icons[target].size
    );
}

#[test]
fn trigger_bounce_offsets_icon_and_settles() {
    let cfg = DockConfig::default();
    let entries = sample_entries(4);
    let mut physics = DockPhysics::new(&entries, &cfg);

    let rest_frame = physics.compute_frame(&cfg);
    let target = 1;
    let rest_x = rest_frame.icons[target].x;
    let rest_y = rest_frame.icons[target].y;

    physics.trigger_bounce(target, &cfg);

    let mut max_delta: f32 = 0.0;
    for _ in 0..30 {
        physics.step(0.016, &cfg);
        let f = physics.compute_frame(&cfg);
        let dx = (f.icons[target].x - rest_x).abs();
        let dy = (f.icons[target].y - rest_y).abs();
        max_delta = max_delta.max(dx.max(dy));
    }
    assert!(
        max_delta > 0.5,
        "el rebote debería desplazar el ícono (max_delta={max_delta})"
    );

    for _ in 0..1000 {
        if !physics.step(0.016, &cfg) {
            break;
        }
    }
    let settled = physics.compute_frame(&cfg);
    assert!((settled.icons[target].x - rest_x).abs() < 0.5);
    assert!((settled.icons[target].y - rest_y).abs() < 0.5);
}

#[test]
fn auto_hide_progress_transitions_and_recovers() {
    let cfg = DockConfig::default();
    let entries = sample_entries(4);
    let mut physics = DockPhysics::new(&entries, &cfg);

    assert!(physics.set_hidden(true));
    for _ in 0..60 {
        physics.step(0.016, &cfg);
    }
    assert!(
        physics.hide_progress() > 0.9,
        "hide_progress debería acercarse a 1.0 (actual={})",
        physics.hide_progress()
    );

    assert!(physics.set_hidden(false));
    for _ in 0..60 {
        physics.step(0.016, &cfg);
    }
    assert!(
        physics.hide_progress() < 0.1,
        "hide_progress debería volver cerca de 0.0 (actual={})",
        physics.hide_progress()
    );
}

#[test]
fn progress_bar_converges_without_idle_wakeups_and_sanitizes_inputs() {
    let cfg = DockConfig {
        show_badges: false, // Independiente de show_badges
        ..Default::default()
    };
    let entries = sample_entries(3);
    let mut physics = DockPhysics::new(&entries, &cfg);

    // NaN se ignora sin corromper estado; fuera de rango se acota a [0.0, 1.0]
    assert!(!physics.set_progress_states(&[Some(f32::NAN), None, None]));
    assert!(physics.set_progress_states(&[Some(1.5), Some(-0.2), None]));

    let mut settled = false;
    for _ in 0..200 {
        if !physics.step(0.016, &cfg) {
            settled = true;
            break;
        }
    }
    assert!(settled, "la animación de entrada debe converger (0 wakeups en reposo)");

    let frame = physics.compute_frame(&cfg);
    assert_eq!(frame.progress_bars.len(), 2);
    assert!((frame.progress_bars[0].progress - 1.0).abs() < 1e-4);
    assert!((frame.progress_bars[1].progress - 0.0).abs() < 1e-4);
    assert!((frame.progress_bars[0].opacity - 1.0).abs() < 1e-4);

    // Cambio de valor converge y vuelve a devolver false
    assert!(physics.set_progress_states(&[Some(0.4), None, None]));
    let mut settled_after_update = false;
    for _ in 0..200 {
        if !physics.step(0.016, &cfg) {
            settled_after_update = true;
            break;
        }
    }
    assert!(settled_after_update, "el cambio y fade-out deben converger sin wakeups");
    let after = physics.compute_frame(&cfg);
    assert_eq!(after.progress_bars.len(), 1);
    assert!((after.progress_bars[0].progress - 0.4).abs() < 0.005);
}

#[test]
fn progress_bar_geometry_sits_at_icon_base_and_coexists_with_badges_in_all_positions() {
    let entries = sample_entries(4);
    let target = 1;

    for pos in [
        DockPosition::Bottom,
        DockPosition::Top,
        DockPosition::Left,
        DockPosition::Right,
    ] {
        let cfg = DockConfig {
            position: pos,
            show_badges: true,
            ..Default::default()
        };
        let mut physics = DockPhysics::new(&entries, &cfg);
        assert!(physics.set_badge_counts(&[0, 12, 0, 0]));
        assert!(physics.set_progress_states(&[None, Some(0.6), None, None]));

        for _ in 0..120 {
            if !physics.step(0.016, &cfg) {
                break;
            }
        }

        let frame = physics.compute_frame(&cfg);
        assert_eq!(frame.badges.len(), 1, "el badge debe coexistir en {pos:?}");
        assert_eq!(frame.progress_bars.len(), 1, "la barra debe renderizarse en {pos:?}");

        let icon = &frame.icons[target];
        let bar = &frame.progress_bars[0];
        let badge = &frame.badges[0];

        assert!(
            bar.x >= icon.x && bar.x + bar.width <= icon.x + icon.size,
            "en {pos:?} la barra ({}, w={}) debe caber horizontalmente en el ícono ({}, s={})",
            bar.x,
            bar.width,
            icon.x,
            icon.size
        );
        assert!(
            bar.y >= icon.y + icon.size * 0.5 && bar.y + bar.height <= icon.y + icon.size,
            "en {pos:?} la barra ({}, h={}) debe ubicarse en la base del ícono ({}, s={})",
            bar.y,
            bar.height,
            icon.y,
            icon.size
        );
        assert!(
            badge.y < bar.y,
            "en {pos:?} el badge superior (y={}) no debe solaparse con la barra inferior (y={})",
            badge.y,
            bar.y
        );
    }
}

#[test]
fn spacer_uses_half_icon_slot_does_not_magnify_and_hit_tests_in_all_positions() {
    let entries = vec![
        sample_app_entry("app-a", DockSection::Pinned),
        DockEntry::spacer("__spacer__:1".to_string()),
        sample_app_entry("app-b", DockSection::Pinned),
    ];

    for pos in [
        DockPosition::Bottom,
        DockPosition::Top,
        DockPosition::Left,
        DockPosition::Right,
    ] {
        let cfg = DockConfig {
            position: pos,
            icon_size: 48.0,
            max_icon_size: 76.0,
            magnification_enabled: true,
            ..Default::default()
        };
        let mut physics = DockPhysics::new(&entries, &cfg);
        let frame = physics.compute_frame(&cfg);
        assert_eq!(frame.icons.len(), 3);
        // El espaciador de usuario se mantiene en blanco (sin emitir DividerSlot)
        assert!(frame.dividers.is_empty());

        let spacer = &frame.icons[1];
        let expected_half = cfg.icon_size * SPACER_SLOT_RATIO;
        if pos.is_vertical() {
            assert!((spacer.height - expected_half).abs() < 1e-3);
            assert!((spacer.width - cfg.icon_size).abs() < 1e-3);
        } else {
            assert!((spacer.width - expected_half).abs() < 1e-3);
            assert!((spacer.height - cfg.icon_size).abs() < 1e-3);
        }

        // Hit-test exacto sobre el espaciador y sobre el ícono contiguo sin solaparse
        let scx = spacer.x + spacer.width * 0.5;
        let scy = spacer.y + spacer.height * 0.5;
        physics.set_cursor(Some((scx, scy)));
        assert_eq!(physics.icon_at_cursor(&cfg), Some(1));

        // La magnificación sobre el espaciador no infla su ranura de 0.5×
        for _ in 0..40 {
            physics.step(0.016, &cfg);
        }
        let mag = physics.compute_frame(&cfg);
        let spacer_after = &mag.icons[1];
        let main_after = if pos.is_vertical() {
            spacer_after.height
        } else {
            spacer_after.width
        };
        assert!(
            (main_after - expected_half).abs() < 0.05,
            "en {pos:?} el espaciador no debe magnificarse (esperado={expected_half}, actual={main_after})"
        );

        let app_b = &mag.icons[2];
        physics.set_cursor(Some((app_b.x + app_b.width * 0.5, app_b.y + app_b.height * 0.5)));
        assert_eq!(physics.icon_at_cursor(&cfg), Some(2));
    }
}

#[test]
fn section_divider_gap_is_capped_at_half_icon_and_line_stays_centered() {
    let entries = vec![
        sample_app_entry("pinned-a", DockSection::Pinned),
        sample_app_entry("util-trash", DockSection::Utility),
    ];

    for pos in [
        DockPosition::Bottom,
        DockPosition::Top,
        DockPosition::Left,
        DockPosition::Right,
    ] {
        // Espaciado grande para forzar el acotamiento al 50 % del tamaño de ícono
        let cfg = DockConfig {
            position: pos,
            icon_size: 48.0,
            icon_spacing: 24.0,
            ..Default::default()
        };
        let mut physics = DockPhysics::new(&entries, &cfg);
        let frame = physics.compute_frame(&cfg);
        assert_eq!(frame.dividers.len(), 1);

        let a = &frame.icons[0];
        let b = &frame.icons[1];
        let d = &frame.dividers[0];
        let max_gap = cfg.icon_size * SPACER_SLOT_RATIO;

        if pos.is_vertical() {
            let actual_gap = b.y - (a.y + a.height);
            assert!(
                actual_gap <= max_gap + 1e-3,
                "en {pos:?} divider_gap ({actual_gap}) supera 0.5× icon_size ({max_gap})"
            );
            let gap_center = (a.y + a.height) + actual_gap * 0.5;
            let div_center = d.y + d.height * 0.5;
            assert!((gap_center - div_center).abs() < 0.05);
            physics.set_cursor(Some((d.x + d.width * 0.5, div_center)));
        } else {
            let actual_gap = b.x - (a.x + a.width);
            assert!(
                actual_gap <= max_gap + 1e-3,
                "en {pos:?} divider_gap ({actual_gap}) supera 0.5× icon_size ({max_gap})"
            );
            let gap_center = (a.x + a.width) + actual_gap * 0.5;
            let div_center = d.x + d.width * 0.5;
            assert!((gap_center - div_center).abs() < 0.05);
            physics.set_cursor(Some((div_center, d.y + d.height * 0.5)));
        }

        assert!(
            physics.divider_at_cursor(&cfg),
            "en {pos:?} divider_at_cursor debe detectar el separador centrado"
        );
    }
}
