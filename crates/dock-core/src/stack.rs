use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Elemento individual dentro de un Stack desplegado en abanico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackEntryItem {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_image: bool,
    pub icon_path: Option<String>,
    pub needs_async_thumb: bool,
}

/// Datos completos de un Stack listo para calcular su geometría de abanico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanStackData {
    pub folder_path: String,
    pub folder_name: String,
    pub items: Vec<StackEntryItem>,
    pub total_count: usize,
    pub remaining_count: usize,
}

/// Geometría calculada de un ítem del abanico en coordenadas de superficie (lógicas).
#[derive(Debug, Clone, Copy)]
pub struct FanSlotGeometry {
    pub icon_x: f32,
    pub icon_y: f32,
    pub icon_size: f32,
    pub angle_rad: f32,
    pub label_x: f32,
    pub label_y: f32,
    pub label_w: f32,
    pub label_h: f32,
    pub label_on_left: bool,
}

/// Geometría completa del abanico desplegado.
#[derive(Debug, Clone)]
pub struct FanLayout {
    pub slots: Vec<FanSlotGeometry>,
    pub more_button_center: Option<[f32; 2]>,
    pub more_button_radius: f32,
    pub more_label_rect: Option<[f32; 4]>, // [x, y, w, h]
    pub more_label_text: Option<String>,
    pub more_angle_rad: f32,
}

const MAX_VISIBLE_ITEMS: usize = 8;
pub const MAX_GRID_ITEMS: usize = 19;

const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "gif", "qoi", "tga", "tiff", "tif",
];

fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| IMAGE_EXTS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn candidate_icon_names(path: &Path, is_dir: bool) -> &'static [&'static str] {
    if is_dir {
        return &["folder", "inode-directory", "folder-blue"];
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_default(str::to_ascii_lowercase);

    match ext.as_str() {
        "xlsx" | "xls" | "ods" | "csv" => &[
            "application-vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "application-vnd.ms-excel",
            "x-office-spreadsheet",
            "libreoffice-calc",
        ],
        "docx" | "doc" | "odt" | "rtf" => &[
            "application-vnd.openxmlformats-officedocument.wordprocessingml.document",
            "application-msword",
            "x-office-document",
            "libreoffice-writer",
        ],
        "pptx" | "ppt" | "odp" => &[
            "application-vnd.openxmlformats-officedocument.presentationml.presentation",
            "application-vnd.ms-powerpoint",
            "x-office-presentation",
            "libreoffice-impress",
        ],
        "pdf" => &["application-pdf", "x-office-document"],
        "zip" | "tar" | "gz" | "xz" | "7z" | "rar" | "rpm" => &[
            "application-x-archive",
            "application-zip",
            "package-x-generic",
        ],
        "mp3" | "flac" | "wav" | "ogg" | "m4a" => &["audio-x-generic"],
        "mp4" | "mkv" | "webm" | "avi" | "mov" => &["video-x-generic"],
        "txt" | "md" | "rs" | "py" | "json" | "toml" | "sh" | "c" | "cpp" | "js" | "ts"
        | "html" | "css" => &["text-x-generic", "text-plain"],
        _ => &["text-x-generic", "application-octet-stream", "unknown"],
    }
}

fn icon_theme_roots() -> Vec<PathBuf> {
    let mut themes = Vec::new();
    if let Some(active) = crate::desktop::detect_kde_icon_theme() {
        themes.push(active);
    }
    for fallback in ["breeze-dark", "breeze", "Adwaita", "hicolor"] {
        if !themes.iter().any(|t| t == fallback) {
            themes.push(fallback.to_string());
        }
    }

    let mut base_dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        let h = PathBuf::from(home);
        base_dirs.push(h.join(".local/share/icons"));
        base_dirs.push(h.join(".icons"));
    }
    base_dirs.push(PathBuf::from("/usr/share/icons"));

    let mut roots = Vec::new();
    for theme in &themes {
        for base in &base_dirs {
            let dir = base.join(theme);
            if dir.is_dir() {
                roots.push(dir);
            }
        }
    }
    roots
}

fn resolve_entry_icon(roots: &[PathBuf], path: &Path, is_dir: bool) -> Option<String> {
    let names = candidate_icon_names(path, is_dir);
    let subdirs: &[&str] = if is_dir {
        &[
            "places/scalable",
            "places/64",
            "places/48",
            "places/32",
            "64x64/places",
            "48x48/places",
            "scalable/places",
        ]
    } else {
        &[
            "mimetypes/scalable",
            "mimetypes/64",
            "mimetypes/48",
            "mimetypes/32",
            "64x64/mimetypes",
            "48x48/mimetypes",
            "scalable/mimetypes",
            "apps/scalable",
            "48x48/apps",
        ]
    };

    for root in roots {
        for name in names {
            for sub in subdirs {
                for ext in ["svg", "png"] {
                    let candidate = root.join(sub).join(format!("{name}.{ext}"));
                    if candidate.is_file() {
                        return Some(candidate.to_string_lossy().to_string());
                    }
                }
            }
        }
    }
    None
}

/// Lee el contenido de una carpeta y prepara los datos del Stack en abanico.
pub fn build_fan_stack_data(folder_path: &str, _more_fmt: &str) -> FanStackData {
    build_folder_stack_data(folder_path, MAX_VISIBLE_ITEMS)
}

/// Resuelve `Auto` según la cantidad de elementos (<= 8 -> Fan, > 8 -> Grid).
pub fn resolve_folder_view_mode(
    mode: crate::FolderViewMode,
    total_count: usize,
) -> crate::FolderViewMode {
    match mode {
        crate::FolderViewMode::Auto => {
            if total_count > MAX_VISIBLE_ITEMS {
                crate::FolderViewMode::Grid
            } else {
                crate::FolderViewMode::Fan
            }
        }
        other => other,
    }
}

/// Lee el contenido de una carpeta con un límite configurable de elementos visibles.
pub fn build_folder_stack_data(folder_path: &str, max_items: usize) -> FanStackData {
    build_folder_stack_data_sorted(folder_path, max_items, crate::FolderSortOrder::DateModified)
}

pub fn build_folder_stack_data_sorted(
    folder_path: &str,
    max_items: usize,
    sort_order: crate::FolderSortOrder,
) -> FanStackData {
    let p = Path::new(folder_path);
    let folder_name = p
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(folder_path)
        .to_string();

    let roots = icon_theme_roots();
    let mut raw: Vec<(SystemTime, StackEntryItem)> = Vec::new();
    if let Ok(rd) = fs::read_dir(p) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let full_path = entry.path();
            let meta = entry.metadata().ok();
            let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
            let modified = meta
                .and_then(|m| m.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let is_image = !is_dir && is_image_file(&full_path);

            raw.push((
                modified,
                StackEntryItem {
                    name,
                    path: full_path.to_string_lossy().to_string(),
                    is_dir,
                    is_image,
                    icon_path: None,
                    needs_async_thumb: false,
                },
            ));
        }
    }

    match sort_order {
        crate::FolderSortOrder::DateModified => {
            raw.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
        }
        crate::FolderSortOrder::Name => {
            raw.sort_by(|a, b| {
                b.1.is_dir
                    .cmp(&a.1.is_dir)
                    .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
            });
        }
        crate::FolderSortOrder::Type => {
            raw.sort_by(|a, b| {
                let ext_a = Path::new(&a.1.name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                let ext_b = Path::new(&b.1.name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                b.1.is_dir
                    .cmp(&a.1.is_dir)
                    .then_with(|| ext_a.cmp(&ext_b))
                    .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
            });
        }
    }
    let total_count = raw.len();
    let items: Vec<StackEntryItem> = raw
        .into_iter()
        .take(max_items)
        .map(|(_, mut item)| {
            if item.is_image {
                let p = Path::new(&item.path);
                if let Some(thumb) = resolve_freedesktop_thumbnail(p) {
                    item.icon_path = Some(thumb);
                    item.needs_async_thumb = false;
                } else {
                    item.icon_path = resolve_entry_icon(&roots, p, false);
                    item.needs_async_thumb = true;
                }
            } else {
                item.icon_path = resolve_entry_icon(&roots, Path::new(&item.path), item.is_dir);
            }
            item
        })
        .collect();
    let remaining_count = total_count.saturating_sub(items.len());

    FanStackData {
        folder_path: folder_path.to_string(),
        folder_name,
        items,
        total_count,
        remaining_count,
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

/// Calcula un arco circular suave (estilo macOS Fan Stack) adaptado a las 4 posiciones del dock
/// y al tamaño dinámico `icon_size`, interpolado con `progress` (0.0 = cerrado, 1.0 = abierto).
#[allow(clippy::too_many_arguments)]
pub fn compute_fan_layout(
    data: &FanStackData,
    anchor_x: f32,
    anchor_y: f32,
    canvas_w: f32,
    canvas_h: f32,
    icon_size: f32,
    position: crate::DockPosition,
    progress: f32,
    lang: crate::i18n::Language,
) -> FanLayout {
    let n = data.items.len();
    let mut slots = Vec::with_capacity(n);

    let p = ease_out_cubic(progress);
    let icon_size = icon_size.clamp(28.0, 96.0);
    let label_h = (icon_size * 0.48).clamp(24.0, 30.0);
    let char_w = (label_h * 0.30).clamp(6.8, 8.6);

    // En Left/Right el abanico también se despliega verticalmente (hacia arriba, o hacia abajo si está muy arriba)
    // a un costado del dock para que las etiquetas horizontales nunca se empalmen.
    let fan_up = match position {
        crate::DockPosition::Bottom => true,
        crate::DockPosition::Top => false,
        crate::DockPosition::Left | crate::DockPosition::Right => anchor_y >= canvas_h * 0.42,
    };

    let available_span = if fan_up {
        (anchor_y - 28.0).max(160.0)
    } else {
        (canvas_h - anchor_y - 28.0).max(160.0)
    };
    let desired_step = icon_size + 10.0;
    let max_fit_step = if n > 0 {
        available_span / (n as f32 + 1.15)
    } else {
        desired_step
    };
    let step_px = desired_step.min(max_fit_step).max(icon_size * 0.72);

    let radius = (step_px * 36.0).max(1750.0);
    let step_rad = step_px / radius;

    let label_on_left = match position {
        crate::DockPosition::Bottom | crate::DockPosition::Top => anchor_x > canvas_w * 0.35,
        crate::DockPosition::Left => false,
        crate::DockPosition::Right => true,
    };
    let curve_right = match position {
        crate::DockPosition::Bottom | crate::DockPosition::Top => {
            anchor_x < canvas_w - icon_size - 48.0
        }
        crate::DockPosition::Left => true,
        crate::DockPosition::Right => false,
    };

    let base_x = match position {
        crate::DockPosition::Right => (anchor_x - icon_size).max(12.0),
        _ => anchor_x,
    };

    for (idx, item) in data.items.iter().enumerate() {
        let theta = (idx as f32 + 0.35) * step_rad * p;
        let along = radius * theta.sin();
        let perp = radius * (1.0 - theta.cos());

        let target_ix = if curve_right { base_x + perp } else { base_x - perp };
        let target_iy = if fan_up {
            anchor_y - icon_size - along
        } else {
            anchor_y + along
        };
        let angle_rad = match (fan_up, curve_right) {
            (true, true) => theta * 0.72,
            (true, false) => -(theta * 0.72),
            (false, true) => -(theta * 0.72),
            (false, false) => theta * 0.72,
        };

        let icon_x = target_ix.clamp(12.0, (canvas_w - icon_size - 12.0).max(12.0));
        let icon_y = target_iy.clamp(12.0, (canvas_h - icon_size - 12.0).max(12.0));

        let display_name = truncate_label(&item.name, 34);
        let text_len = display_name.chars().count() as f32;
        let label_w = (text_len * char_w + 24.0).clamp(76.0, 290.0);

        let label_y = icon_y + (icon_size - label_h) * 0.5;
        let label_x = if label_on_left {
            (icon_x - label_w - 14.0).max(10.0)
        } else {
            (icon_x + icon_size + 14.0).min((canvas_w - label_w - 10.0).max(10.0))
        };

        slots.push(FanSlotGeometry {
            icon_x,
            icon_y,
            icon_size,
            angle_rad,
            label_x,
            label_y,
            label_w,
            label_h,
            label_on_left,
        });
    }

    let (more_button_center, more_button_radius, more_label_rect, more_label_text, more_angle_rad) =
        if n > 0 {
            let top_theta = (n as f32 + 0.35) * step_rad * p;
            let along = radius * top_theta.sin();
            let perp = radius * (1.0 - top_theta.cos());
            let btn_r = (icon_size * 0.38).clamp(15.0, 24.0);

            let cx = (if curve_right { base_x + perp } else { base_x - perp } + icon_size * 0.5)
                .clamp(btn_r + 8.0, (canvas_w - btn_r - 8.0).max(btn_r + 8.0));
            let cy = (if fan_up {
                anchor_y - icon_size * 0.5 - along
            } else {
                anchor_y + icon_size * 0.5 + along
            })
            .clamp(btn_r + 8.0, (canvas_h - btn_r - 8.0).max(btn_r + 8.0));

            let mang = match (fan_up, curve_right) {
                (true, true) => top_theta * 0.72,
                (true, false) => -(top_theta * 0.72),
                (false, true) => -(top_theta * 0.72),
                (false, false) => top_theta * 0.72,
            };

            let tpl = crate::i18n::menu_strings(lang).fan_items_in_folder;
            let raw_label = tpl
                .replace("{count}", &data.total_count.to_string())
                .replace("{folder}", &data.folder_name);
            let label = truncate_label(&raw_label, 34);
            let lw = (label.chars().count() as f32 * char_w + 24.0).clamp(96.0, 290.0);
            let lh = label_h;
            let ly = cy - lh * 0.5;
            let lx = if label_on_left {
                (cx - btn_r - lw - 14.0).max(10.0)
            } else {
                (cx + btn_r + 14.0).min((canvas_w - lw - 10.0).max(10.0))
            };

            (Some([cx, cy]), btn_r, Some([lx, ly, lw, lh]), Some(label), mang)
        } else {
            (None, 16.0, None, None, 0.0)
        };

    FanLayout {
        slots,
        more_button_center,
        more_button_radius,
        more_label_rect,
        more_label_text,
        more_angle_rad,
    }
}


/// Geometría de una celda individual en la vista Cuadrícula (Grid).
#[derive(Debug, Clone, Copy)]
pub struct GridSlotGeometry {
    pub cell_rect: [f32; 4],  // [x, y, w, h]
    pub icon_rect: [f32; 4],  // [x, y, w, h]
    pub label_rect: [f32; 4], // [x, y, w, h]
}

/// Geometría completa del popover en modo Cuadrícula (Grid).
#[derive(Debug, Clone)]
pub struct GridLayout {
    pub box_rect: [f32; 4],   // [x, y, w, h]
    pub header_rect: [f32; 4],
    pub back_button_rect: Option<[f32; 4]>,
    pub back_button_label: String,
    pub arrow_tip: [f32; 2],
    pub position: crate::DockPosition,
    pub slots: Vec<GridSlotGeometry>,
    pub open_button_slot: GridSlotGeometry,
    pub open_button_label: String,
    pub progress: f32,
}

/// Calcula el layout del popover en modo Cuadrícula adaptado a las 4 posiciones del dock.
#[allow(clippy::too_many_arguments)]
pub fn compute_grid_layout(
    data: &FanStackData,
    anchor_x: f32,
    anchor_y: f32,
    canvas_w: f32,
    canvas_h: f32,
    icon_size: f32,
    position: crate::DockPosition,
    progress: f32,
    language: crate::Language,
    can_go_back: bool,
) -> GridLayout {
    let t = ease_out_cubic(progress);
    let total_cells = data.items.len() + 1; // +1 para el botón "Abrir en gestor de archivos"
    let cols = match total_cells {
        0..=4 => total_cells.max(2),
        5..=8 => 4,
        _ => 5,
    };
    let rows = total_cells.div_ceil(cols).max(1);

    let cell_w = 124.0_f32;
    let cell_h = 110.0_f32;
    let grid_icon = 64.0_f32;
    let pad_x = 18.0_f32;
    let pad_bottom = 16.0_f32;
    let header_h = 40.0_f32;
    let gap_x = 10.0_f32;
    let gap_y = 10.0_f32;

    let box_w = pad_x * 2.0 + cols as f32 * cell_w + (cols.saturating_sub(1)) as f32 * gap_x;
    let box_h = header_h + pad_bottom + rows as f32 * cell_h + (rows.saturating_sub(1)) as f32 * gap_y;

    let margin = 10.0_f32;
    let dock_gap = (icon_size * 0.65).max(34.0);
    let slide = (1.0 - t) * 14.0;

    let (mut box_x, mut box_y, arrow_tip) = match position {
        crate::DockPosition::Bottom => {
            let x = (anchor_x - box_w * 0.5).clamp(margin, (canvas_w - box_w - margin).max(margin));
            let y = (anchor_y - dock_gap - box_h + slide).clamp(margin, (canvas_h - box_h - margin).max(margin));
            (x, y, [anchor_x.clamp(x + 20.0, x + box_w - 20.0), y + box_h + 7.0])
        }
        crate::DockPosition::Top => {
            let x = (anchor_x - box_w * 0.5).clamp(margin, (canvas_w - box_w - margin).max(margin));
            let y = (anchor_y + dock_gap - slide).clamp(margin, (canvas_h - box_h - margin).max(margin));
            (x, y, [anchor_x.clamp(x + 20.0, x + box_w - 20.0), y - 7.0])
        }
        crate::DockPosition::Left => {
            let x = (anchor_x + dock_gap - slide).clamp(margin, (canvas_w - box_w - margin).max(margin));
            let y = (anchor_y - box_h * 0.5).clamp(margin, (canvas_h - box_h - margin).max(margin));
            (x, y, [x - 7.0, anchor_y.clamp(y + 20.0, y + box_h - 20.0)])
        }
        crate::DockPosition::Right => {
            let x = (anchor_x - dock_gap - box_w + slide).clamp(margin, (canvas_w - box_w - margin).max(margin));
            let y = (anchor_y - box_h * 0.5).clamp(margin, (canvas_h - box_h - margin).max(margin));
            (x, y, [x + box_w + 7.0, anchor_y.clamp(y + 20.0, y + box_h - 20.0)])
        }
    };

    box_x = box_x.round();
    box_y = box_y.round();

    let make_slot = |idx: usize| -> GridSlotGeometry {
        let col = idx % cols;
        let row = idx / cols;
        let cx = box_x + pad_x + col as f32 * (cell_w + gap_x);
        let cy = box_y + header_h + row as f32 * (cell_h + gap_y);
        let ix = cx + (cell_w - grid_icon) * 0.5;
        let iy = cy + 6.0;
        let ly = iy + grid_icon + 5.0;
        GridSlotGeometry {
            cell_rect: [cx, cy, cell_w, cell_h],
            icon_rect: [ix, iy, grid_icon, grid_icon],
            label_rect: [cx + 4.0, ly, cell_w - 8.0, 26.0],
        }
    };

    let slots = (0..data.items.len()).map(make_slot).collect();
    let open_button_slot = make_slot(data.items.len());
    let menu_t = crate::i18n::menu_strings(language);

    let back_button_rect = if can_go_back {
        Some([box_x + 12.0, box_y + 6.0, 92.0_f32.min(box_w * 0.35), header_h - 10.0])
    } else {
        None
    };

    GridLayout {
        box_rect: [box_x, box_y, box_w, box_h],
        header_rect: [box_x + 16.0, box_y + 4.0, box_w - 32.0, header_h - 4.0],
        back_button_rect,
        back_button_label: menu_t.back.to_string(),
        arrow_tip,
        position,
        slots,
        open_button_slot,
        open_button_label: menu_t.open_drive.to_string(),
        progress: t,
    }
}


/// Geometría de una fila individual en la vista Lista (List).
#[derive(Debug, Clone, Copy)]
pub struct ListSlotGeometry {
    pub row_rect: [f32; 4],   // [x, y, w, h]
    pub icon_rect: [f32; 4],  // [x, y, w, h]
    pub label_rect: [f32; 4], // [x, y, w, h]
}

/// Geometría completa del popover en modo Lista (List).
#[derive(Debug, Clone)]
pub struct ListLayout {
    pub box_rect: [f32; 4],   // [x, y, w, h]
    pub back_row_rect: Option<[f32; 4]>,
    pub top_separator_y: Option<f32>,
    pub back_button_label: String,
    pub arrow_tip: [f32; 2],
    pub position: crate::DockPosition,
    pub slots: Vec<ListSlotGeometry>,
    pub separator_y: f32,
    pub open_row_rect: [f32; 4],
    pub open_button_label: String,
    pub progress: f32,
}

/// Calcula el layout del popover en modo Lista adaptado a las 4 posiciones del dock.
#[allow(clippy::too_many_arguments)]
pub fn compute_list_layout(
    data: &FanStackData,
    anchor_x: f32,
    anchor_y: f32,
    canvas_w: f32,
    canvas_h: f32,
    icon_size: f32,
    position: crate::DockPosition,
    progress: f32,
    language: crate::Language,
    can_go_back: bool,
) -> ListLayout {
    let t = ease_out_cubic(progress);
    let menu_t = crate::i18n::menu_strings(language);
    let open_label = menu_t.open_drive.to_string();

    let max_chars = data
        .items
        .iter()
        .map(|it| it.name.chars().count() + if it.is_dir { 3 } else { 0 })
        .chain(std::iter::once(open_label.chars().count()))
        .max()
        .unwrap_or(14) as f32;

    let pad_x = 8.0_f32;
    let pad_y = 8.0_f32;
    let row_h = 34.0_f32;
    let icon_sz = 22.0_f32;
    let sep_h = 10.0_f32;

    let box_w = (max_chars * 9.0 + 68.0).clamp(250.0, 384.0).ceil();
    let visible_rows = data.items.len();
    let list_h = visible_rows as f32 * row_h;
    let back_extra_h = if can_go_back { row_h + sep_h } else { 0.0 };
    let box_h = (pad_y * 2.0 + back_extra_h + list_h + sep_h + row_h).ceil();

    let margin = 10.0_f32;
    let dock_gap = (icon_size * 0.65).max(34.0);
    let slide = (1.0 - t) * 12.0;

    let (mut box_x, mut box_y, arrow_tip) = match position {
        crate::DockPosition::Bottom => {
            let x = (anchor_x - box_w * 0.5).clamp(margin, (canvas_w - box_w - margin).max(margin));
            let y = (anchor_y - dock_gap - box_h + slide).clamp(margin, (canvas_h - box_h - margin).max(margin));
            (x, y, [anchor_x.clamp(x + 20.0, x + box_w - 20.0), y + box_h + 7.0])
        }
        crate::DockPosition::Top => {
            let x = (anchor_x - box_w * 0.5).clamp(margin, (canvas_w - box_w - margin).max(margin));
            let y = (anchor_y + dock_gap - slide).clamp(margin, (canvas_h - box_h - margin).max(margin));
            (x, y, [anchor_x.clamp(x + 20.0, x + box_w - 20.0), y - 7.0])
        }
        crate::DockPosition::Left => {
            let x = (anchor_x + dock_gap - slide).clamp(margin, (canvas_w - box_w - margin).max(margin));
            let y = (anchor_y - box_h * 0.5).clamp(margin, (canvas_h - box_h - margin).max(margin));
            (x, y, [x - 7.0, anchor_y.clamp(y + 20.0, y + box_h - 20.0)])
        }
        crate::DockPosition::Right => {
            let x = (anchor_x - dock_gap - box_w + slide).clamp(margin, (canvas_w - box_w - margin).max(margin));
            let y = (anchor_y - box_h * 0.5).clamp(margin, (canvas_h - box_h - margin).max(margin));
            (x, y, [x + box_w + 7.0, anchor_y.clamp(y + 20.0, y + box_h - 20.0)])
        }
    };

    box_x = box_x.round();
    box_y = box_y.round();

    let row_w = (box_w - pad_x * 2.0).max(60.0);
    let mut slots = Vec::with_capacity(visible_rows);
    let mut cy = box_y + pad_y;

    let (back_row_rect, top_separator_y) = if can_go_back {
        let br = [box_x + pad_x, cy, row_w, row_h];
        cy += row_h;
        let ts = cy + sep_h * 0.5;
        cy += sep_h;
        (Some(br), Some(ts))
    } else {
        (None, None)
    };

    for _ in 0..visible_rows {
        let rx = box_x + pad_x;
        let ix = rx + 6.0;
        let iy = cy + (row_h - icon_sz) * 0.5;
        let lx = ix + icon_sz + 8.0;
        let lw = (rx + row_w - lx - 6.0).max(40.0);
        slots.push(ListSlotGeometry {
            row_rect: [rx, cy, row_w, row_h],
            icon_rect: [ix, iy, icon_sz, icon_sz],
            label_rect: [lx, cy, lw, row_h],
        });
        cy += row_h;
    }

    let separator_y = cy + sep_h * 0.5;
    cy += sep_h;
    let open_row_rect = [box_x + pad_x, cy, row_w, row_h];

    ListLayout {
        box_rect: [box_x, box_y, box_w, box_h],
        back_row_rect,
        top_separator_y,
        back_button_label: menu_t.back.to_string(),
        arrow_tip,
        position,
        slots,
        separator_y,
        open_row_rect,
        open_button_label: open_label,
        progress: t,
    }
}

/// Busca una miniatura precalculada por KDE/Dolphin según el estándar Freedesktop
/// (`$XDG_CACHE_HOME/thumbnails/{large,normal}/<md5>.png`) y valida que no esté obsoleta.
fn resolve_freedesktop_thumbnail(path: &Path) -> Option<String> {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let orig_mtime = fs::metadata(&canonical).ok().and_then(|m| m.modified().ok());

    let cache_root = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| std::path::PathBuf::from(h).join(".cache"))
        })?;

    let uri = encode_file_uri(&canonical);
    let hash = md5_hex(uri.as_bytes());
    let filename = format!("{hash}.png");

    for subdir in ["large", "normal"] {
        let candidate = cache_root.join("thumbnails").join(subdir).join(&filename);
        if let Ok(meta) = fs::metadata(&candidate) {
            if let (Some(orig), Ok(thumb_mtime)) = (orig_mtime, meta.modified()) {
                if thumb_mtime < orig {
                    continue;
                }
            }
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

fn encode_file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = path.as_os_str().as_bytes();
    let mut out = String::with_capacity(7 + bytes.len() + 16);
    out.push_str("file://");
    for &b in bytes {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

/// Implementación ligera de MD5 (RFC 1321) sin dependencias externas.
fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee,
        0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be,
        0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa,
        0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c,
        0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05,
        0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039,
        0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1,
        0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut msg = input.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0): (u32, u32, u32, u32) = (
        0x6745_2301,
        0xefcd_ab89,
        0x98ba_dcfe,
        0x1032_5476,
    );

    for chunk in msg.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, w) in chunk.as_chunks::<4>().0.iter().enumerate() {
            m[i] = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            b = b.wrapping_add(
                a.wrapping_add(f)
                    .wrapping_add(K[i])
                    .wrapping_add(m[g])
                    .rotate_left(S[i]),
            );
            a = tmp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
    }
    out
}

#[cfg(test)]
mod thumb_tests {
    use super::*;

    #[test]
    fn md5_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn encodes_spaces_and_utf8() {
        assert_eq!(
            encode_file_uri(Path::new("/home/user/Mi Foto.png")),
            "file:///home/user/Mi%20Foto.png"
        );
    }
}

#[cfg(test)]
mod stack_sorting_tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn make_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "neonpear_dock_stack_test_{}_{}_{}",
            std::process::id(),
            tag,
            nanos
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("crear directorio temporal");
        dir
    }

    #[test]
    fn resolve_view_mode_auto_respects_threshold_and_explicit_modes() {
        assert_eq!(
            resolve_folder_view_mode(crate::FolderViewMode::Auto, 0),
            crate::FolderViewMode::Fan
        );
        assert_eq!(
            resolve_folder_view_mode(crate::FolderViewMode::Auto, MAX_VISIBLE_ITEMS),
            crate::FolderViewMode::Fan
        );
        assert_eq!(
            resolve_folder_view_mode(crate::FolderViewMode::Auto, MAX_VISIBLE_ITEMS + 1),
            crate::FolderViewMode::Grid
        );
        assert_eq!(
            resolve_folder_view_mode(crate::FolderViewMode::List, 2),
            crate::FolderViewMode::List
        );
        assert_eq!(
            resolve_folder_view_mode(crate::FolderViewMode::Fan, 50),
            crate::FolderViewMode::Fan
        );
    }

    #[test]
    fn sort_by_name_places_dirs_first_case_insensitive_and_skips_hidden() {
        let dir = make_temp_dir("name");
        fs::create_dir(dir.join("ZetaDir")).unwrap();
        fs::create_dir(dir.join("alpha_dir")).unwrap();
        fs::write(dir.join("Beta.txt"), b"b").unwrap();
        fs::write(dir.join("alpha.txt"), b"a").unwrap();
        fs::write(dir.join(".hidden_file"), b"h").unwrap();

        let data = build_folder_stack_data_sorted(
            dir.to_str().unwrap(),
            10,
            crate::FolderSortOrder::Name,
        );
        let _ = fs::remove_dir_all(&dir);

        let names: Vec<&str> = data.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(data.total_count, 4);
        assert_eq!(data.remaining_count, 0);
        assert_eq!(names, vec!["alpha_dir", "ZetaDir", "alpha.txt", "Beta.txt"]);
    }

    #[test]
    fn sort_by_type_groups_dirs_then_extension_then_name() {
        let dir = make_temp_dir("type");
        fs::create_dir(dir.join("dir_z")).unwrap();
        fs::write(dir.join("doc.pdf"), b"p").unwrap();
        fs::write(dir.join("b.md"), b"b").unwrap();
        fs::write(dir.join("a.md"), b"a").unwrap();
        fs::write(dir.join("README"), b"r").unwrap();

        let data = build_folder_stack_data_sorted(
            dir.to_str().unwrap(),
            10,
            crate::FolderSortOrder::Type,
        );
        let _ = fs::remove_dir_all(&dir);

        let names: Vec<&str> = data.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["dir_z", "README", "a.md", "b.md", "doc.pdf"]);
    }

    #[test]
    fn stack_respects_max_items_and_computes_remaining_count() {
        let dir = make_temp_dir("limit");
        for i in 0..6 {
            fs::write(dir.join(format!("item_{i}.txt")), b"x").unwrap();
        }

        let data = build_folder_stack_data_sorted(
            dir.to_str().unwrap(),
            4,
            crate::FolderSortOrder::Name,
        );
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(data.total_count, 6);
        assert_eq!(data.items.len(), 4);
        assert_eq!(data.remaining_count, 2);
    }

    #[test]
    fn stack_flags_image_entries_correctly() {
        let dir = make_temp_dir("images");
        fs::write(dir.join("photo.PNG"), b"not-a-real-png").unwrap();
        fs::write(dir.join("notes.txt"), b"hello").unwrap();

        let data = build_folder_stack_data_sorted(
            dir.to_str().unwrap(),
            10,
            crate::FolderSortOrder::Name,
        );
        let _ = fs::remove_dir_all(&dir);

        let img = data.items.iter().find(|i| i.name == "photo.PNG").unwrap();
        let txt = data.items.iter().find(|i| i.name == "notes.txt").unwrap();
        assert!(img.is_image);
        assert!(!txt.is_image);
    }

    #[test]
    fn stack_handles_nonexistent_directory_gracefully() {
        let missing = std::env::temp_dir().join("neonpear_dock_definitely_missing_dir_xyz");
        let data = build_folder_stack_data_sorted(
            missing.to_str().unwrap(),
            8,
            crate::FolderSortOrder::DateModified,
        );
        assert!(data.items.is_empty());
        assert_eq!(data.total_count, 0);
        assert_eq!(data.remaining_count, 0);
    }
}
