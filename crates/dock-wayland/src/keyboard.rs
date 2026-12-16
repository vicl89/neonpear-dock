use smithay_client_toolkit::{
    delegate_keyboard,
    seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
};
use wayland_client::{
    protocol::{wl_keyboard, wl_surface},
    Connection, QueueHandle,
};

use crate::{stack_thumbs, DockApp, StackLayout};

impl KeyboardHandler for DockApp {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        self.modifiers = Modifiers::default();
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        let mut redraw = false;
        if let Some(ref mut fs) = self.fan_stack {
            let max_items = match fs.view_mode {
                dock_core::FolderViewMode::Grid => 24,
                dock_core::FolderViewMode::List => 16,
                _ => 8,
            };
            let is_grid = matches!(fs.layout, StackLayout::Grid(_));
            let is_list = matches!(fs.layout, StackLayout::List(_));
            let count = fs.data.items.len();
            let can_back = fs.can_go_back();
            let cols = if let StackLayout::Grid(ref gl) = fs.layout {
                if let Some(first) = gl.slots.first() {
                    let y0 = first.cell_rect[1];
                    gl.slots
                        .iter()
                        .take_while(|slot| (slot.cell_rect[1] - y0).abs() < 1.0)
                        .count()
                        .max(1)
                } else {
                    1
                }
            } else {
                1
            };

            let mut navigate_to: Option<(String, bool)> = None; // (path, push)

            match event.keysym {
                Keysym::Escape => {
                    fs.closing = true;
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::BackSpace if can_back => {
                    fs.nav_stack.pop();
                    if let Some(prev_path) = fs.nav_stack.last().cloned() {
                        navigate_to = Some((prev_path, false));
                    }
                }
                Keysym::Left if is_list && can_back => {
                    fs.nav_stack.pop();
                    if let Some(prev_path) = fs.nav_stack.last().cloned() {
                        navigate_to = Some((prev_path, false));
                    }
                }
                Keysym::Right if is_list => {
                    if let Some(idx) = fs.hovered_slot {
                        if let Some(item) = fs.data.items.get(idx) {
                            if item.is_dir {
                                navigate_to = Some((item.path.clone(), true));
                            }
                        }
                    }
                }
                Keysym::Down if is_list || is_grid => {
                    if fs.hover_back {
                        fs.hover_back = false;
                        if count > 0 {
                            fs.hovered_slot = Some(0);
                            fs.hover_more = false;
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if let Some(i) = fs.hovered_slot {
                        let step = if is_grid { cols } else { 1 };
                        if i + step < count {
                            fs.hovered_slot = Some(i + step);
                            fs.hover_more = false;
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if fs.hover_more {
                        fs.hover_more = false;
                        if can_back {
                            fs.hover_back = true;
                            fs.hovered_slot = None;
                        } else if count > 0 {
                            fs.hovered_slot = Some(0);
                        } else {
                            fs.hover_more = true;
                        }
                    } else if count > 0 {
                        fs.hovered_slot = Some(0);
                    } else {
                        fs.hover_more = true;
                    }
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::Up if is_list || is_grid => {
                    if fs.hover_more {
                        fs.hover_more = false;
                        if count > 0 {
                            fs.hovered_slot = Some(count - 1);
                        } else if can_back {
                            fs.hover_back = true;
                        } else {
                            fs.hover_more = true;
                        }
                    } else if let Some(i) = fs.hovered_slot {
                        let step = if is_grid { cols } else { 1 };
                        if i >= step {
                            fs.hovered_slot = Some(i - step);
                        } else if can_back {
                            fs.hovered_slot = None;
                            fs.hover_back = true;
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if fs.hover_back {
                        fs.hover_back = false;
                        fs.hover_more = true;
                    } else if count > 0 {
                        fs.hovered_slot = Some(count - 1);
                    } else {
                        fs.hover_more = true;
                    }
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::Right if is_grid => {
                    if fs.hover_back {
                        fs.hover_back = false;
                        if count > 0 {
                            fs.hovered_slot = Some(0);
                        } else {
                            fs.hover_more = true;
                        }
                    } else if let Some(i) = fs.hovered_slot {
                        if i + 1 < count {
                            fs.hovered_slot = Some(i + 1);
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if fs.hover_more {
                        fs.hover_more = false;
                        if count > 0 {
                            fs.hovered_slot = Some(0);
                        } else {
                            fs.hover_more = true;
                        }
                    } else if count > 0 {
                        fs.hovered_slot = Some(0);
                    } else {
                        fs.hover_more = true;
                    }
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::Left if is_grid => {
                    if fs.hover_more {
                        fs.hover_more = false;
                        if count > 0 {
                            fs.hovered_slot = Some(count - 1);
                        } else if can_back {
                            fs.hover_back = true;
                        } else {
                            fs.hover_more = true;
                        }
                    } else if let Some(i) = fs.hovered_slot {
                        if i > 0 {
                            fs.hovered_slot = Some(i - 1);
                        } else if can_back {
                            fs.hovered_slot = None;
                            fs.hover_back = true;
                        } else {
                            fs.hovered_slot = None;
                            fs.hover_more = true;
                        }
                    } else if fs.hover_back {
                        fs.hover_back = false;
                        fs.hover_more = true;
                    } else if count > 0 {
                        fs.hovered_slot = Some(count - 1);
                    } else {
                        fs.hover_more = true;
                    }
                    fs.dirty = true;
                    redraw = true;
                }
                Keysym::Return | Keysym::KP_Enter if is_list || is_grid => {
                    if fs.hover_back && can_back {
                        fs.nav_stack.pop();
                        if let Some(prev_path) = fs.nav_stack.last().cloned() {
                            navigate_to = Some((prev_path, false));
                        }
                    } else if fs.hover_more {
                        let _ = std::process::Command::new("xdg-open")
                            .arg(&fs.data.folder_path)
                            .spawn();
                        fs.closing = true;
                        fs.dirty = true;
                        redraw = true;
                    } else if let Some(slot_idx) = fs.hovered_slot {
                        if let Some(item) = fs.data.items.get(slot_idx).cloned() {
                            if item.is_dir {
                                navigate_to = Some((item.path, true));
                            } else {
                                let _ = std::process::Command::new("xdg-open")
                                    .arg(&item.path)
                                    .spawn();
                                fs.closing = true;
                                fs.dirty = true;
                                redraw = true;
                            }
                        }
                    }
                }
                _ => {}
            }

            if let Some((target_path, push)) = navigate_to {
                if push {
                    fs.nav_stack.push(target_path.clone());
                }
                fs.data = dock_core::stack::build_folder_stack_data_sorted(
                    &target_path,
                    max_items,
                    fs.sort_order,
                );
                let items: Vec<(usize, String)> = fs
                    .data
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| it.needs_async_thumb)
                    .map(|(i, it)| (i, it.path.clone()))
                    .collect();
                let base_px = match fs.view_mode {
                    dock_core::FolderViewMode::List => 28.0_f32,
                    _ => self.config.icon_size,
                };
                let scale = self.renderer.as_ref().map_or(1.0, dock_render::DockRenderer::scale_factor);
                fs.generation = stack_thumbs::request_stack_thumbnails(
                    items,
                    (base_px * scale).round().max(32.0) as u32,
                    self.event_tx.clone(),
                );
                fs.pending_thumbs.clear();
                fs.hovered_slot = if fs.data.items.is_empty() {
                    None
                } else {
                    Some(0)
                };
                fs.hover_more = false;
                fs.hover_back = false;
                fs.dirty = true;
                redraw = true;
            }
        }
        if redraw {
            self.request_redraw();
        }
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;
    }
}

delegate_keyboard!(DockApp);
