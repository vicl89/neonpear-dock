use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, OnceLock};

use dock_core::wallpaper::{
    detect_current_wallpaper_source, extract_dominant_color_from_rgba, parse_kde_rgb,
    read_kdeglobals_fallback_color, WallpaperSource,
};

use crate::SystemEvent;

const WALLPAPER_SAMPLE_MAX_DIM: u32 = 64;

struct WallpaperJob {
    generation: u64,
    active_activity: Option<String>,
    prefer_dark: bool,
    tx: calloop::channel::Sender<SystemEvent>,
}

static LATEST_GENERATION: AtomicU64 = AtomicU64::new(0);
static WORKER_TX: OnceLock<mpsc::Sender<WallpaperJob>> = OnceLock::new();

/// Decodifica una imagen de fondo de pantalla y extrae su color semilla OKLCH.
/// Diseñada para ejecutarse únicamente en el subproceso efímero `--sample-wallpaper`.
pub fn sample_wallpaper_file_seed(path: &Path) -> Option<[u8; 3]> {
    let (rgba, w, h) =
        dock_render::icons::load_wallpaper_sample_rgba(path, WALLPAPER_SAMPLE_MAX_DIM)?;
    extract_dominant_color_from_rgba(&rgba, w, h)
}

fn parse_sampled_seed_output(stdout: &[u8]) -> Option<[u8; 3]> {
    let text = std::str::from_utf8(stdout).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    parse_kde_rgb(text)
}

fn sample_image_in_subprocess(path: &Path) -> Option<[u8; 3]> {
    let exe = std::env::current_exe().ok()?;
    let output = Command::new(exe)
        .arg("--sample-wallpaper")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_sampled_seed_output(&output.stdout)
}

fn worker_sender() -> &'static mpsc::Sender<WallpaperJob> {
    WORKER_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<WallpaperJob>();
        let _ = std::thread::Builder::new()
            .name("neonpear-wallpaper-color".into())
            .spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    // Si llegaron solicitudes más recientes mientras dormíamos, procesa solo la última.
                    while let Ok(newer) = rx.try_recv() {
                        job = newer;
                    }

                    if LATEST_GENERATION.load(Ordering::Relaxed) != job.generation {
                        continue;
                    }

                    let seed_rgb = sample_seed_color(
                        job.active_activity.as_deref(),
                        job.prefer_dark,
                    );

                    if LATEST_GENERATION.load(Ordering::Relaxed) != job.generation {
                        continue;
                    }

                    if job
                        .tx
                        .send(SystemEvent::WallpaperColorReady {
                            generation: job.generation,
                            seed_rgb,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
        tx
    })
}

fn sample_seed_color(active_activity: Option<&str>, prefer_dark: bool) -> Option<[u8; 3]> {
    match detect_current_wallpaper_source(active_activity, prefer_dark) {
        WallpaperSource::Image(path) => {
            if let Some(seed) = sample_image_in_subprocess(&path) {
                tracing::debug!(
                    ?path,
                    ?seed,
                    "Color dominante extraído del fondo de pantalla (subproceso efímero)"
                );
                return Some(seed);
            }
            tracing::debug!(
                ?path,
                "No se pudo muestrear el fondo de pantalla en subproceso; usando fallback kdeglobals"
            );
            read_kdeglobals_fallback_color()
        }
        WallpaperSource::SolidColor(rgb) => {
            tracing::debug!(?rgb, "Color sólido de wallpaper detectado en Plasma");
            Some(rgb)
        }
        WallpaperSource::Fallback => {
            let fallback = read_kdeglobals_fallback_color();
            tracing::debug!(
                ?fallback,
                "Plugin de fondo sin imagen estática; aplicando cascada de fallback"
            );
            fallback
        }
    }
}

/// Cancela cualquier extracción en curso si el usuario sale del modo `Wallpaper`.
pub fn cancel_pending() {
    LATEST_GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Encola una extracción asíncrona del color dominante del fondo de pantalla actual.
pub fn request_wallpaper_color(
    active_activity: Option<String>,
    prefer_dark: bool,
    tx: calloop::channel::Sender<SystemEvent>,
) -> u64 {
    let generation = LATEST_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let _ = worker_sender().send(WallpaperJob {
        generation,
        active_activity,
        prefer_dark,
        tx,
    });
    generation
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sampled_seed_output_handles_rgb_and_empty_stdout() {
        assert_eq!(parse_sampled_seed_output(b"42,128,240\n"), Some([42, 128, 240]));
        assert_eq!(parse_sampled_seed_output(b"128,128,128"), Some([128, 128, 128]));
        assert_eq!(parse_sampled_seed_output(b""), None);
        assert_eq!(parse_sampled_seed_output(b"   \n\t "), None);
        assert_eq!(parse_sampled_seed_output(b"invalid"), None);
    }
}
