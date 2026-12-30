use std::time::{Duration, Instant};

use dock_core::desktop::{open_trash, DockEntryKind};
use dock_core::menu::build_menu_items_localized;
use smithay_client_toolkit::{
    delegate_pointer,
    seat::pointer::{CursorIcon, PointerEvent, PointerEventKind, PointerHandler, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT},
    shell::wlr_layer::KeyboardInteractivity,
    shell::WaylandSurface,
};
use wayland_client::{
    protocol::wl_pointer,
    Connection, QueueHandle,
};

use crate::{drag_ghost, stack_thumbs, DividerResizeState, DockApp, DragState, DragTarget, FanStackState, StackLayout, MENU_LEAVE_GRACE_MS, PREVIEW_CLOSE_GRACE_MS, PREVIEW_OPEN_DELAY_MS, SCROLL_CYCLE_COOLDOWN_MS};

impl DockApp {
    fn resize_cursor_icon(&self) -> CursorIcon {
        if self.config.position.is_vertical() {
            CursorIcon::EwResize
        } else {
            CursorIcon::NsResize
        }
    }

    fn edge_distance(&self, pos: (f32, f32)) -> f32 {
        match self.config.position {
            dock_core::DockPosition::Bottom => self.logical_height as f32 - pos.1,
            dock_core::DockPosition::Top => pos.1,
            dock_core::DockPosition::Left => pos.0,
            dock_core::DockPosition::Right => self.logical_width as f32 - pos.0,
        }
    }

    fn set_cursor_icon(&mut self, conn: &Connection, icon: CursorIcon) {
        if self.current_cursor == Some(icon) {
            return;
        }
        if let Some(ref pointer) = self.pointer {
            if pointer.set_cursor(conn, icon).is_ok() {
                self.current_cursor = Some(icon);
            }
        }
    }
}

impl PointerHandler for DockApp {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        let mut needs_redraw = false;

        for event in events {
            if let Some(target_output) = self
                .edge_triggers
                .iter()
                .find(|t| t.layer_surface.wl_surface() == &event.surface)
                .map(|t| t.output.clone())
            {
                if matches!(event.kind, PointerEventKind::Enter { .. })
                    && self.is_follow_cursor_mode()
                    && self.active_output.as_ref() != Some(&target_output)
                {
                    tracing::info!("Cursor detectado en otro monitor; moviendo dock");
                    self.hide_deadline = None;
                    if self.config.hiding_enabled() {
                        self.physics.set_hidden(false);
                    }
                    self.recreate_layer_surface(Some(&target_output), None);
                    self.sync_edge_triggers();
                    needs_redraw = true;
                }
                continue;
            }
            if &event.surface != self.layer_surface.wl_surface() {
                continue;
            }
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.hide_deadline = None;
                    self.menu_leave_deadline = None;
                    if self.config.hiding_enabled() {
                        self.physics.set_hidden(false);
                    }
                    let pos = (event.position.0 as f32, event.position.1 as f32);
                    if matches!(event.kind, PointerEventKind::Enter { .. }) {
                        self.current_cursor = None;
                    }
                    if let Some(ref rs) = self.divider_resize {
                        let cur_dist = self.edge_distance(pos);
                        let delta = cur_dist - rs.start_edge_dist;
                        let new_size = (rs.start_icon_size + delta).clamp(32.0, 96.0);
                        let ratio = if rs.start_icon_size > 0.0 {
                            (rs.start_max_icon_size / rs.start_icon_size).max(1.0)
                        } else {
                            1.0
                        };
                        if (new_size - self.config.icon_size).abs() >= 0.25 {
                            self.config.icon_size = new_size;
                            self.config.max_icon_size = (new_size * ratio).clamp(new_size, 128.0);
                            needs_redraw = true;
                        }
                        self.set_cursor_icon(conn, self.resize_cursor_icon());
                        continue;
                    }
                    self.physics.set_cursor(Some(pos));
                    let over_divider = self.fan_stack.is_none()
                        && !self.physics.is_menu_open()
                        && self.drag_state.is_none()
                        && self.physics.divider_at_cursor(&self.config);
                    let mut over_preview = false;
                    let mut over_preview_interactive = false;
                    let mut target_peek: Option<String> = None;
                    if let Some(ref mut wp) = self.window_preview {
                        if let Some(ref pl) = wp.layout {
                            if pl.contains(pos.0, pos.1) {
                                over_preview = true;
                                self.preview_close_deadline = None;
                                self.preview_open_deadline = None;
                                let (new_card, new_close) = match pl.hit_test(pos.0, pos.1) {
                                    Some(dock_core::preview::PreviewHit::Close(i)) => {
                                        over_preview_interactive = true;
                                        (Some(i), Some(i))
                                    }
                                    Some(dock_core::preview::PreviewHit::Card(i)) => {
                                        over_preview_interactive = true;
                                        (Some(i), None)
                                    }
                                    None => (None, None),
                                };
                                target_peek = new_card
                                    .and_then(|i| wp.windows.get(i))
                                    .map(|w| w.uuid.clone())
                                    .filter(|u| !u.is_empty());
                                if wp.hovered_card != new_card || wp.hovered_close != new_close {
                                    wp.hovered_card = new_card;
                                    wp.hovered_close = new_close;
                                    wp.dirty = true;
                                }
                            } else if wp.hovered_card.is_some() || wp.hovered_close.is_some() {
                                wp.hovered_card = None;
                                wp.hovered_close = None;
                                wp.dirty = true;
                            }
                        }
                    }
                    if let Some(ref mut mp) = self.media_preview {
                        if let Some(ref ml) = mp.layout {
                            if ml.contains(pos.0, pos.1) {
                                over_preview = true;
                                self.preview_close_deadline = None;
                                self.preview_open_deadline = None;
                                let hit = ml.hit_test(pos.0, pos.1);
                                over_preview_interactive = hit.is_some_and(|h| match h {
                                    dock_core::media::MediaPreviewHit::Previous => {
                                        mp.player.can_go_previous
                                    }
                                    dock_core::media::MediaPreviewHit::Next => {
                                        mp.player.can_go_next
                                    }
                                    dock_core::media::MediaPreviewHit::PlayPause => {
                                        mp.player.can_toggle_play_pause()
                                    }
                                    dock_core::media::MediaPreviewHit::Shuffle => {
                                        mp.player.shuffle.is_some()
                                    }
                                    dock_core::media::MediaPreviewHit::Loop => {
                                        mp.player.loop_status.is_some()
                                    }
                                    dock_core::media::MediaPreviewHit::SeekBar(_) => {
                                        mp.player.can_seek && mp.player.length_us > 0
                                    }
                                });
                                if mp.hovered != hit {
                                    mp.hovered = hit;
                                    mp.dirty = true;
                                }
                            } else if mp.hovered.is_some() {
                                mp.hovered = None;
                                mp.dirty = true;
                            }
                        }
                    }
                    self.set_window_peek(target_peek);

                    if !over_preview
                        && (self.config.show_window_previews || self.config.show_media_previews)
                        && self.fan_stack.is_none()
                        && !self.physics.is_menu_open()
                        && self.drag_state.is_none()
                    {
                        let open_preview_idx = self
                            .window_preview
                            .as_ref()
                            .map(|wp| wp.entry_idx)
                            .or_else(|| self.media_preview.as_ref().map(|mp| mp.entry_idx));
                        if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                            if self.has_hover_preview_for(idx) {
                                self.preview_close_deadline = None;
                                if let Some(open_idx) = open_preview_idx {
                                    if open_idx != idx {
                                        let _ = self.open_hover_preview_for(idx);
                                    }
                                } else if self.preview_hover_idx != Some(idx)
                                    || self.preview_open_deadline.is_none()
                                {
                                    self.preview_hover_idx = Some(idx);
                                    self.preview_open_deadline = Some(
                                        Instant::now()
                                            + Duration::from_millis(PREVIEW_OPEN_DELAY_MS),
                                    );
                                }
                            } else {
                                self.preview_hover_idx = None;
                                self.preview_open_deadline = None;
                                if open_preview_idx.is_some()
                                    && self.preview_close_deadline.is_none()
                                {
                                    self.preview_close_deadline = Some(
                                        Instant::now()
                                            + Duration::from_millis(PREVIEW_CLOSE_GRACE_MS),
                                    );
                                }
                            }
                        } else {
                            self.preview_hover_idx = None;
                            self.preview_open_deadline = None;
                            if open_preview_idx.is_some()
                                && self.preview_close_deadline.is_none()
                            {
                                self.preview_close_deadline = Some(
                                    Instant::now()
                                        + Duration::from_millis(PREVIEW_CLOSE_GRACE_MS),
                                );
                            }
                        }
                    }

                    let target_cursor = if over_divider {
                        self.resize_cursor_icon()
                    } else if over_preview_interactive {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    };
                    self.set_cursor_icon(conn, target_cursor);
                    if let Some(ref mut fs) = self.fan_stack {
                        let (slot_hit, more_hit, back_hit) = fs.hit_test(pos.0, pos.1);
                        if slot_hit != fs.hovered_slot
                            || more_hit != fs.hover_more
                            || back_hit != fs.hover_back
                        {
                            fs.hovered_slot = slot_hit;
                            fs.hover_more = more_hit;
                            fs.hover_back = back_hit;
                            fs.dirty = true;
                        }
                    }

                    let mut reorder_pair: Option<(usize, usize)> = None;
                    let mut cancel_press = false;
                    if let Some(drag) = self.drag_state.as_mut() {
                        if !drag.active {
                            let dist = (pos.0 - drag.start_pos.0).hypot(pos.1 - drag.start_pos.1);
                            if dist >= 10.0 {
                                drag.active = true;
                                cancel_press = true;
                            }
                        }
                        let perp_dist = match self.config.position {
                            dock_core::DockPosition::Bottom | dock_core::DockPosition::Top => {
                                (pos.1 - drag.start_pos.1).abs()
                            }
                            dock_core::DockPosition::Left | dock_core::DockPosition::Right => {
                                (pos.0 - drag.start_pos.0).abs()
                            }
                        };
                        let unpin_threshold = (self.config.icon_size * 1.15).max(68.0);
                        drag.outside = drag.active && perp_dist >= unpin_threshold;

                        if drag.active && !drag.outside {
                            if let DragTarget::PinnedApp(ref mut pinned_idx) = drag.target {
                                let pinned_offset = usize::from(self.config.show_launchpad);
                                let current_entry_idx = *pinned_idx + pinned_offset;
                                if let Some(entry_idx) = self
                                    .physics
                                    .reorder_target_at_cursor(current_entry_idx, &self.config)
                                {
                                    if !self.config.active_apps_only
                                        && entry_idx >= pinned_offset
                                        && entry_idx < pinned_offset + self.pinned_apps.len()
                                    {
                                        let target_idx = entry_idx - pinned_offset;
                                        if target_idx != *pinned_idx {
                                            reorder_pair = Some((*pinned_idx, target_idx));
                                            *pinned_idx = target_idx;
                                            drag.reordered = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if cancel_press {
                        self.physics.set_pressed(false, &self.config);
                    }
                    let dragged_out_key = self
                        .drag_state
                        .as_ref()
                        .filter(|d| d.active && d.outside)
                        .map(|d| d.entry_key.clone());
                    self.physics.set_dragged_out_key(dragged_out_key);

                    let ghost_outside = self
                        .drag_state
                        .as_ref()
                        .filter(|d| d.active && d.outside)
                        .map(|d| d.icon_path.clone());
                    if let Some(icon_path) = ghost_outside {
                        let (out_x, out_y) = self.dock_to_output_pos(pos.0, pos.1);
                        if let Some(ref mut ghost) = self.drag_ghost {
                            if !ghost.is_fading() {
                                ghost.move_to(out_x, out_y);
                            } else {
                                self.drag_ghost = drag_ghost::DragGhost::new(
                                    &self.compositor_state,
                                    &self.layer_shell,
                                    &self.shm,
                                    &self.qh,
                                    self.active_output.as_ref(),
                                    icon_path.as_deref(),
                                    self.config.icon_size.round() as u32,
                                    self.scale_factor.ceil().max(1.0) as u32,
                                    out_x,
                                    out_y,
                                );
                            }
                        } else {
                            self.drag_ghost = drag_ghost::DragGhost::new(
                                &self.compositor_state,
                                &self.layer_shell,
                                &self.shm,
                                &self.qh,
                                self.active_output.as_ref(),
                                icon_path.as_deref(),
                                self.config.icon_size.round() as u32,
                                self.scale_factor.ceil().max(1.0) as u32,
                                out_x,
                                out_y,
                            );
                        }
                    } else if self.drag_ghost.as_ref().is_some_and(|g| !g.is_fading()) {
                        self.drag_ghost = None;
                    }
                    if let Some((from, to)) = reorder_pair {
                        let app = self.pinned_apps.remove(from);
                        self.pinned_apps.insert(to, app);
                        self.config.pinned_apps = self
                            .pinned_apps
                            .iter()
                            .map(|a| a.id.clone())
                            .collect();
                        self.sync_dock_state();
                    }
                    needs_redraw = true;
                }
                PointerEventKind::Leave { .. } => {
                    if self.divider_resize.is_some() {
                        continue;
                    }
                    self.current_cursor = None;
                    if let Some(drag) = self.drag_state.as_mut() {
                        if drag.active {
                            drag.outside = true;
                        }
                    }
                    self.physics.set_cursor(None);
                    self.menu_pressed_item = None;
                    if let Some(ref mut fs) = self.fan_stack {
                        fs.closing = true;
                        fs.dirty = true;
                    }
                    self.preview_hover_idx = None;
                    self.preview_open_deadline = None;
                    self.set_window_peek(None);
                    let any_preview_open =
                        self.window_preview.is_some() || self.media_preview.is_some();
                    if any_preview_open {
                        self.preview_close_deadline = Some(
                            Instant::now() + Duration::from_millis(PREVIEW_CLOSE_GRACE_MS),
                        );
                    }
                    if self.physics.is_menu_open() {
                        self.menu_leave_deadline =
                            Some(Instant::now() + Duration::from_millis(MENU_LEAVE_GRACE_MS));
                    } else if !any_preview_open
                        && self.config.hiding_enabled()
                        && self.should_hide_now()
                    {
                        self.hide_deadline = Some(
                            Instant::now() + Duration::from_millis(self.config.auto_hide_delay_ms),
                        );
                    }
                    needs_redraw = true;
                }
                PointerEventKind::Press { button, .. } if button == BTN_RIGHT => {
                    if self.clear_window_preview() {
                        needs_redraw = true;
                    }
                    if self.fan_stack.is_some() {
                        self.fan_stack = None;
            stack_thumbs::cancel_pending();
                    self.layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
                    self.layer_surface.commit();
                    }
                    self.menu_pressed_item = None;
                    self.menu_leave_deadline = None;
                    if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                        if let Some(entry) = self.entries.get(idx) {
                            let is_running = self.physics.icon_is_running(idx);
                            let open_windows = match &entry.kind {
                                DockEntryKind::App(app) => {
                                    self.window_tracker.open_windows_for_app(app)
                                }
                                DockEntryKind::Trash { .. } | DockEntryKind::Spacer { .. } | DockEntryKind::Launchpad | DockEntryKind::MountedDrive(_) | DockEntryKind::Folder { .. } => Vec::new(),
                            };
                            let (folder_view_mode, folder_sort_order) = match &entry.kind {
                                DockEntryKind::Folder { path } => (
                                    self.config.folder_view_mode(path),
                                    self.config.folder_sort_order(path),
                                ),
                                _ => (
                                    dock_core::FolderViewMode::Auto,
                                    dock_core::FolderSortOrder::DateModified,
                                ),
                            };
                            let items = build_menu_items_localized(
                                entry,
                                is_running,
                                &open_windows,
                                self.config.language,
                                folder_view_mode,
                                folder_sort_order,
                            );
                            if self.physics.open_menu(idx, items) {
                                self.hide_deadline = None;
                                if !self.sync_canvas_size() {
                                    needs_redraw = true;
                                }
                            }
                        }
                    } else {
                        let monitors = self.connected_monitor_names();
                        let items = dock_core::menu::build_dock_quick_menu_with_monitors(&self.config, &monitors);
                        let anchor_pos = if self.config.position.is_vertical() {
                            event.position.1 as f32
                        } else {
                            event.position.0 as f32
                        };
                        if self.physics.open_dock_menu(anchor_pos, items) {
                            self.hide_deadline = None;
                            if !self.sync_canvas_size() {
                                needs_redraw = true;
                            }
                        }
                    }
                }
                PointerEventKind::Press { button, .. } if button == BTN_LEFT => {
                    if let Some(ref mut fs) = self.fan_stack {
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        let (slot_hit, more_hit, back_hit) = fs.hit_test(pos.0, pos.1);
                        let max_items = match fs.view_mode {
                            dock_core::FolderViewMode::Grid => 24,
                            dock_core::FolderViewMode::List => 16,
                            _ => 8,
                        };
                        if back_hit && fs.can_go_back() {
                            fs.nav_stack.pop();
                            if let Some(prev_path) = fs.nav_stack.last().cloned() {
                                fs.data = dock_core::stack::build_folder_stack_data_sorted(&prev_path, max_items, fs.sort_order);
                                let items: Vec<(usize, String)> = fs.data.items.iter().enumerate()
                                    .filter(|(_, it)| it.needs_async_thumb)
                                    .map(|(i, it)| (i, it.path.clone()))
                                    .collect();
                                let base_px = match fs.view_mode {
                                    dock_core::FolderViewMode::List => 28.0_f32,
                                    _ => self.config.icon_size,
                                };
                                let scale = self.renderer.as_ref().map_or(1.0, dock_render::DockRenderer::scale_factor);
                                fs.generation = stack_thumbs::request_stack_thumbnails(items, (base_px * scale).round().max(32.0) as u32, self.event_tx.clone());
                                fs.pending_thumbs.clear();
                                fs.hovered_slot = None;
                                fs.hover_more = false;
                                fs.hover_back = false;
                                fs.dirty = true;
                                needs_redraw = true;
                                continue;
                            }
                        } else if let Some(slot_idx) = slot_hit {
                            if let Some(item) = fs.data.items.get(slot_idx).cloned() {
                                if item.is_dir
                                    && matches!(
                                        fs.view_mode,
                                        dock_core::FolderViewMode::Grid | dock_core::FolderViewMode::List
                                    )
                                {
                                    fs.nav_stack.push(item.path.clone());
                                    fs.data = dock_core::stack::build_folder_stack_data_sorted(&item.path, max_items, fs.sort_order);
                                    let items: Vec<(usize, String)> = fs.data.items.iter().enumerate()
                                        .filter(|(_, it)| it.needs_async_thumb)
                                        .map(|(i, it)| (i, it.path.clone()))
                                        .collect();
                                    let base_px = match fs.view_mode {
                                        dock_core::FolderViewMode::List => 28.0_f32,
                                        _ => self.config.icon_size,
                                    };
                                    let scale = self.renderer.as_ref().map_or(1.0, dock_render::DockRenderer::scale_factor);
                                    fs.generation = stack_thumbs::request_stack_thumbnails(items, (base_px * scale).round().max(32.0) as u32, self.event_tx.clone());
                                    fs.pending_thumbs.clear();
                                    fs.hovered_slot = None;
                                    fs.hover_more = false;
                                    fs.hover_back = false;
                                    fs.dirty = true;
                                    needs_redraw = true;
                                    continue;
                                }
                                let _ = std::process::Command::new("xdg-open")
                                    .arg(&item.path)
                                    .spawn();
                            }
                        } else if more_hit {
                            let _ = std::process::Command::new("xdg-open")
                                .arg(&fs.data.folder_path)
                                .spawn();
                        }
                        fs.closing = true;
                        fs.dirty = true;
                        needs_redraw = true;
                        continue;
                    }
                    let click_pos = (event.position.0 as f32, event.position.1 as f32);
                    if let Some(ref mut mp) = self.media_preview {
                        if let Some(ref ml) = mp.layout {
                            if ml.contains(click_pos.0, click_pos.1) {
                                if let Some(hit) = ml.hit_test(click_pos.0, click_pos.1) {
                                    let cmd = match hit {
                                        dock_core::media::MediaPreviewHit::Previous
                                            if mp.player.can_go_previous =>
                                        {
                                            Some(dock_core::media::MprisCommand::Previous {
                                                bus_name: mp.bus_name.clone(),
                                            })
                                        }
                                        dock_core::media::MediaPreviewHit::Next
                                            if mp.player.can_go_next =>
                                        {
                                            Some(dock_core::media::MprisCommand::Next {
                                                bus_name: mp.bus_name.clone(),
                                            })
                                        }
                                        dock_core::media::MediaPreviewHit::PlayPause
                                            if mp.player.can_toggle_play_pause() =>
                                        {
                                            Some(dock_core::media::MprisCommand::PlayPause {
                                                bus_name: mp.bus_name.clone(),
                                            })
                                        }
                                        dock_core::media::MediaPreviewHit::Shuffle => {
                                            mp.player.shuffle.map(|cur| {
                                                dock_core::media::MprisCommand::SetShuffle {
                                                    bus_name: mp.bus_name.clone(),
                                                    enabled: !cur,
                                                }
                                            })
                                        }
                                        dock_core::media::MediaPreviewHit::Loop => {
                                            mp.player.loop_status.map(|cur| {
                                                dock_core::media::MprisCommand::SetLoopStatus {
                                                    bus_name: mp.bus_name.clone(),
                                                    status: cur.next_cycle(),
                                                }
                                            })
                                        }
                                        dock_core::media::MediaPreviewHit::SeekBar(_) => {
                                            ml.progress_bar_rect.and_then(|bar| {
                                                let target_us =
                                                    dock_core::media::seek_position_from_x(
                                                        bar,
                                                        click_pos.0,
                                                        mp.player.length_us,
                                                        mp.player.can_seek,
                                                    )?;
                                                let now = Instant::now();
                                                let current_us =
                                                    mp.player.estimated_position_us(now);
                                                mp.player.position_us = target_us;
                                                mp.player.position_updated_at = now;
                                                mp.last_rendered_elapsed_sec = None;
                                                mp.last_rendered_remaining_sec = None;
                                                mp.last_rendered_bar_px = None;
                                                mp.dirty = true;
                                                Some(dock_core::media::MprisCommand::SetPosition {
                                                    bus_name: mp.bus_name.clone(),
                                                    track_id: mp.player.track_id.clone(),
                                                    target_us,
                                                    current_us,
                                                })
                                            })
                                        }
                                        _ => None,
                                    };
                                    if let Some(cmd) = cmd {
                                        let _ = self.mpris_cmd_tx.send(cmd);
                                        needs_redraw = true;
                                    }
                                }
                                continue;
                            }
                        }
                    }
                    if let Some(hit_action) = self.window_preview.as_ref().and_then(|wp| {
                        let pl = wp.layout.as_ref()?;
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        pl.hit_test(pos.0, pos.1).map(|hit| (wp.entry_idx, hit, pl.cards.clone()))
                    }) {
                        let (entry_idx, hit, cards) = hit_action;
                        match hit {
                            dock_core::preview::PreviewHit::Close(card_idx) => {
                                if let Some(card) = cards.get(card_idx) {
                                    self.window_tracker.close_window_by_order(card.window_id);
                                    self.set_window_peek(None);
                                    if let Some(ref mut wp) = self.window_preview {
                                        wp.windows.retain(|w| w.id != card.window_id);
                                        wp.hovered_card = None;
                                        wp.hovered_close = None;
                                        wp.dirty = true;
                                        if wp.windows.is_empty() {
                                            self.window_preview = None;
                                        }
                                    }
                                    let _ = entry_idx;
                                    needs_redraw = true;
                                }
                                continue;
                            }
                            dock_core::preview::PreviewHit::Card(card_idx) => {
                                if let Some(card) = cards.get(card_idx) {
                                    self.window_tracker.activate_window_by_order(card.window_id);
                                }
                                self.clear_window_preview();
                                needs_redraw = true;
                                continue;
                            }
                        }
                    } else if self.clear_window_preview() {
                        needs_redraw = true;
                    }
                    if self.physics.is_menu_open() {
                        if let Some(item_idx) = self.physics.menu_hit_test(&self.config) {
                            self.menu_pressed_item = Some(item_idx);
                        } else if !self.physics.is_cursor_in_menu(&self.config) {
                            self.menu_pressed_item = None;
                            self.physics.close_menu();
                            needs_redraw = true;
                        }
                    } else if self.physics.divider_at_cursor(&self.config) {
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        let ratio = if self.config.icon_size > 0.0 {
                            (self.config.max_icon_size / self.config.icon_size).max(1.0)
                        } else {
                            1.0
                        };
                        let mut max_cfg = self.config.clone();
                        max_cfg.icon_size = 96.0;
                        max_cfg.max_icon_size = (96.0 * ratio).clamp(96.0, 128.0);
                        let cur_size = self.physics.canvas_size(&self.config);
                        let max_size = self.physics.canvas_size(&max_cfg);
                        let pin_size = (cur_size.0.max(max_size.0), cur_size.1.max(max_size.1));
                        self.divider_resize = Some(DividerResizeState {
                            start_edge_dist: self.edge_distance(pos),
                            start_icon_size: self.config.icon_size,
                            start_max_icon_size: self.config.max_icon_size,
                        });
                        self.physics.set_pinned_canvas_size(Some(pin_size));
                        self.physics.set_cursor(None);
                        self.sync_canvas_size();
                        self.drag_state = None;
                        self.set_cursor_icon(conn, self.resize_cursor_icon());
                        needs_redraw = true;
                    } else {
                        if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                            let pinned_offset = usize::from(self.config.show_launchpad);
                            let target = match self.entries.get(idx).map(|e| &e.kind) {
                                Some(DockEntryKind::Folder { path, .. }) => {
                                    Some(DragTarget::PinnedFolder(path.clone()))
                                }
                                _ if !self.config.active_apps_only
                                    && idx >= pinned_offset
                                    && idx < pinned_offset + self.pinned_apps.len() =>
                                {
                                    Some(DragTarget::PinnedApp(idx - pinned_offset))
                                }
                                _ => None,
                            };
                            let entry_key = self
                                .entries
                                .get(idx)
                                .map_or_default(|e| e.key.clone());
                            let icon_path = self.entries.get(idx).and_then(|e| e.icon_path.clone());
                            self.drag_state = target.map(|target| DragState {
                                target,
                                entry_key,
                                icon_path,
                                start_pos: (event.position.0 as f32, event.position.1 as f32),
                                active: false,
                                outside: false,
                                reordered: false,
                            });
                        } else {
                            self.drag_state = None;
                        }
                        self.physics.set_pressed(true, &self.config);
                        needs_redraw = true;
                    }
                }
                PointerEventKind::Release { button, .. } if button == BTN_LEFT => {
                    if self.divider_resize.take().is_some() {
                        self.config.icon_size = self.config.icon_size.round().clamp(32.0, 96.0);
                        self.config.max_icon_size = self
                            .config
                            .max_icon_size
                            .round()
                            .clamp(self.config.icon_size, 128.0);
                        self.physics.set_pinned_canvas_size(None);
                        self.sync_canvas_size();
                        if !self.config.hiding_enabled() {
                            let resting_pill_h =
                                (self.config.icon_size + self.config.pill_padding_y * 2.0)
                                    .round() as i32;
                            self.layer_surface
                                .set_exclusive_zone(resting_pill_h + self.config.bottom_margin);
                            self.layer_surface.commit();
                        }
                        let icon_px = self.max_icon_phys_px();
                        if let Some(renderer) = &mut self.renderer {
                            renderer.sync_icons(&self.entries, icon_px);
                        }
                        self.config.save();
                        tracing::info!(
                            icon_size = self.config.icon_size,
                            max_icon_size = self.config.max_icon_size,
                            "Tamaño del dock actualizado desde el separador"
                        );
                        let pos = (event.position.0 as f32, event.position.1 as f32);
                        self.physics.set_cursor(Some(pos));
                        let icon = if self.physics.divider_at_cursor(&self.config) {
                            self.resize_cursor_icon()
                        } else {
                            CursorIcon::Default
                        };
                        self.set_cursor_icon(conn, icon);
                        needs_redraw = true;
                        continue;
                    }
                    if self.physics.is_menu_open() {
                        let pressed = self.menu_pressed_item.take();
                        let released = self.physics.menu_hit_test(&self.config);
                        if let (Some(a), Some(b)) = (pressed, released) {
                            if a == b {
                                if let Some(action) = self.physics.take_menu_action(a) {
                                    self.execute_menu_action(action);
                                    needs_redraw = true;
                                }
                            }
                        }
                    } else if let Some(drag) = self.drag_state.take().filter(|d| d.active) {
                        self.physics.set_pressed(false, &self.config);
                        self.physics.set_dragged_out_key(None);
                        if drag.outside {
                            if let Some(ref mut ghost) = self.drag_ghost {
                                ghost.start_fade(&self.qh);
                            }
                            match drag.target {
                                DragTarget::PinnedApp(pinned_idx) => {
                                    if pinned_idx < self.pinned_apps.len() {
                                        let removed = self.pinned_apps.remove(pinned_idx);
                                        self.config.pinned_apps = self
                                            .pinned_apps
                                            .iter()
                                            .map(|a| a.id.clone())
                                            .collect();
                                        self.config.save();
                                        tracing::info!(app = %removed.name, "Aplicación desfijada mediante arrastre");
                                        self.sync_dock_state();
                                    }
                                }
                                DragTarget::PinnedFolder(folder_path) => {
                                    let before = self.config.pinned_folders.len();
                                    self.config.pinned_folders.retain(|p| p != &folder_path);
                                    self.config.folder_view_modes.remove(&folder_path);
                self.config.folder_sort_orders.remove(&folder_path);
                                    if self.config.pinned_folders.len() != before {
                                        if self.fan_stack.as_ref().is_some_and(|fs| fs.data.folder_path == folder_path) {
                                            self.fan_stack = None;
            stack_thumbs::cancel_pending();
                    self.layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
                    self.layer_surface.commit();
                                        }
                                        self.config.save();
                                        tracing::info!(folder = %folder_path, "Carpeta desfijada mediante arrastre");
                                        self.sync_dock_state();
                                    }
                                }
                            }
                        } else {
                            if self.drag_ghost.as_ref().is_some_and(|g| !g.is_fading()) {
                                self.drag_ghost = None;
                            }
                            if drag.reordered {
                            self.config.pinned_apps = self
                                .pinned_apps
                                .iter()
                                .map(|a| a.id.clone())
                                .collect();
                            self.config.save();
                            tracing::info!("Nuevo orden de aplicaciones fijadas guardado en config.toml");
                            }
                        }
                        needs_redraw = true;
                    } else {
                        self.drag_state = None;
                        if let Some(idx) = self.physics.set_pressed(false, &self.config) {
                            if let Some(entry) = self.entries.get(idx) {
                                match &entry.kind {
                                    DockEntryKind::App(app) => {
                                        if self.modifiers.shift {
                                            if !app.exec.is_empty() {
                                                self.physics.trigger_bounce(idx, &self.config);
                                                app.launch();
                                            }
                                        } else if !self.window_tracker.toggle_or_activate(app)
                                            && !app.exec.is_empty()
                                        {
                                            self.physics.trigger_bounce(idx, &self.config);
                                            app.launch();
                                        }
                                    }
                                    DockEntryKind::Spacer { .. } => {}
                                    DockEntryKind::Launchpad => dock_core::desktop::open_launchpad(),
                                DockEntryKind::Trash { .. } => {
                                        open_trash();
                                    }
                                DockEntryKind::MountedDrive(drive) => {
                                        let _ = std::process::Command::new("xdg-open")
                                            .arg(&drive.mount_point)
                                            .spawn();
                                    }
                                DockEntryKind::Folder { path } => {
                                        let configured_mode = self.config.folder_view_mode(path);
                                        let sort_order = self.config.folder_sort_order(path);
                                        let max_init = if configured_mode == dock_core::FolderViewMode::Fan {
                                            8
                                        } else {
                                            dock_core::stack::MAX_GRID_ITEMS
                                        };
                                        let mut data = dock_core::stack::build_folder_stack_data_sorted(
                                            path,
                                            max_init,
                                            sort_order,
                                        );
                                        let resolved_mode = dock_core::stack::resolve_folder_view_mode(
                                            configured_mode,
                                            data.total_count,
                                        );
                                        if resolved_mode == dock_core::FolderViewMode::Fan && data.items.len() > 8 {
                                            data.items.truncate(8);
                                            data.remaining_count = data.total_count.saturating_sub(data.items.len());
                                        }
                                        let cw = self.requested_width.max(1) as f32;
                                        let ch = self.requested_height.max(1) as f32;
                                        let layout = match resolved_mode {
                                            dock_core::FolderViewMode::List => {
                                                StackLayout::List(dock_core::stack::compute_list_layout(
                                                    &data,
                                                    event.position.0 as f32,
                                                    event.position.1 as f32,
                                                    cw,
                                                    ch,
                                                    self.config.icon_size,
                                                    self.config.position,
                                                    0.05,
                                                    self.config.language.resolve(),
                                                    false,
                                                ))
                                            }
                                            dock_core::FolderViewMode::Grid => {
                                                StackLayout::Grid(dock_core::stack::compute_grid_layout(
                                                    &data,
                                                    event.position.0 as f32,
                                                    event.position.1 as f32,
                                                    cw,
                                                    ch,
                                                    self.config.icon_size,
                                                    self.config.position,
                                                    0.05,
                                                    self.config.language.resolve(),
                                                    false,
                                                ))
                                            }
                                            _ => StackLayout::Fan(dock_core::stack::compute_fan_layout(
                                                &data,
                                                event.position.0 as f32,
                                                event.position.1 as f32,
                                                cw,
                                                ch,
                                                self.config.icon_size,
                                                self.config.position,
                                                0.05,
                                                self.config.language.resolve(),
                                            )),
                                        };
                                        let root_path = data.folder_path.clone();
                                        self.layer_surface.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
                                        self.layer_surface.commit();
                                        let generation = self.dispatch_stack_thumbnails(&data, resolved_mode);
                                        self.fan_stack = Some(FanStackState {
                                            entry_idx: idx,
                                            view_mode: resolved_mode,
                                            sort_order,
                                            nav_stack: vec![root_path],
                                            data,
                                            layout,
                                            hovered_slot: None,
                                            hover_more: false,
                                            hover_back: false,
                                            progress: 0.05,
                                            closing: false,
                                            dirty: true,
                                            anchor: None,
                                            generation,
                                            pending_thumbs: Vec::new(),
                                        });
                                        self.sync_canvas_size();
                                        self.hide_deadline = None;
                                    }
                                }
                            }
                        }
                        needs_redraw = true;
                    }
                }
                PointerEventKind::Press { button, .. } if button == BTN_MIDDLE => {
                    let mut acted = false;
                    if self.physics.is_menu_open() {
                        self.physics.close_menu();
                        acted = true;
                    }
                    if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                        if let Some(entry) = self.entries.get(idx) {
                            match &entry.kind {
                                DockEntryKind::App(app) => match self.config.middle_click_action {
                                    dock_core::MiddleClickAction::NewInstance => {
                                        if !app.exec.is_empty() {
                                            self.physics.trigger_bounce(idx, &self.config);
                                            app.launch();
                                            acted = true;
                                        }
                                    }
                                    dock_core::MiddleClickAction::CloseActiveWindow => {
                                        if self.window_tracker.close_active_window(app) {
                                            self.clear_window_preview();
                                            acted = true;
                                        }
                                    }
                                    dock_core::MiddleClickAction::MinimizeAll => {
                                        if self.window_tracker.minimize_all_windows(app) > 0 {
                                            self.clear_window_preview();
                                            acted = true;
                                        }
                                    }
                                    dock_core::MiddleClickAction::None => {}
                                },
                                DockEntryKind::Spacer { .. } => {}
                                DockEntryKind::Launchpad => {
                                    dock_core::desktop::open_launchpad();
                                    acted = true;
                                }
                                DockEntryKind::Trash { .. } => {
                                    open_trash();
                                    acted = true;
                                }
                                DockEntryKind::MountedDrive(drive) => {
                                    let _ = std::process::Command::new("xdg-open")
                                        .arg(&drive.mount_point)
                                        .spawn();
                                    acted = true;
                                }
                                DockEntryKind::Folder { path } => {
                                    let _ = std::process::Command::new("xdg-open")
                                        .arg(path)
                                        .spawn();
                                    acted = true;
                                }
                            }
                        }
                    }
                    if acted {
                        needs_redraw = true;
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let delta = if vertical.discrete != 0 {
                        vertical.discrete as f64
                    } else {
                        vertical.absolute
                    };
                    if delta.abs() > 0.0 && !self.physics.is_menu_open() {
                        let ready = self.last_scroll.is_none_or(|t| {
                            t.elapsed() >= Duration::from_millis(SCROLL_CYCLE_COOLDOWN_MS)
                        });
                        if ready {
                            if let Some(idx) = self.physics.icon_at_cursor(&self.config) {
                                if let Some(DockEntryKind::App(app)) =
                                    self.entries.get(idx).map(|e| &e.kind)
                                {
                                    if self.window_tracker.cycle_windows(app, delta > 0.0) {
                                        self.last_scroll = Some(Instant::now());
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if needs_redraw {
            self.request_redraw();
        }
    }
}

delegate_pointer!(DockApp);
