use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, OnceLock};

use crate::SystemEvent;

struct StackThumbBatch {
    generation: u64,
    target_px: u32,
    items: Vec<(usize, String)>,
    tx: calloop::channel::Sender<SystemEvent>,
}

static LATEST_GENERATION: AtomicU64 = AtomicU64::new(0);
static WORKER_TX: OnceLock<mpsc::Sender<StackThumbBatch>> = OnceLock::new();

#[cfg(target_os = "linux")]
extern "C" {
    fn malloc_trim(pad: usize) -> std::ffi::c_int;
}

fn trim_heap() {
    #[cfg(target_os = "linux")]
    unsafe {
        let _ = malloc_trim(0);
    }
}

fn worker_sender() -> &'static mpsc::Sender<StackThumbBatch> {
    WORKER_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<StackThumbBatch>();
        let _ = std::thread::Builder::new()
            .name("neonpear-stack-thumbs".into())
            .spawn(move || {
                while let Ok(mut batch) = rx.recv() {
                    // Si llegaron lotes más nuevos mientras dormíamos, procesa solo el último.
                    while let Ok(newer) = rx.try_recv() {
                        batch = newer;
                    }

                    for (slot_idx, path) in batch.items {
                        if LATEST_GENERATION.load(Ordering::Relaxed) != batch.generation {
                            break;
                        }
                        let decoded = dock_render::icons::load_icon_rgba(
                            Some(Path::new(&path)),
                            batch.target_px,
                        );
                        if LATEST_GENERATION.load(Ordering::Relaxed) != batch.generation {
                            break;
                        }
                        if batch
                            .tx
                            .send(SystemEvent::StackThumbnailReady {
                                generation: batch.generation,
                                slot_idx,
                                decoded,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }

                    trim_heap();
                }
            });
        tx
    })
}

/// Invalida cualquier lote pendiente cuando se cierra el Stack.
pub fn cancel_pending() {
    LATEST_GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Encola la decodificación en segundo plano de imágenes sin miniatura en caché.
pub fn request_stack_thumbnails(
    items: Vec<(usize, String)>,
    target_px: u32,
    tx: calloop::channel::Sender<SystemEvent>,
) -> u64 {
    let generation = LATEST_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    if items.is_empty() {
        return generation;
    }
    let _ = worker_sender().send(StackThumbBatch {
        generation,
        target_px: target_px.max(32),
        items,
        tx,
    });
    generation
}
