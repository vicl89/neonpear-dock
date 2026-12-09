use std::collections::HashMap;
use std::io::{PipeReader, Read};
use std::os::fd::AsFd;
use std::sync::{mpsc, OnceLock};

use dock_core::preview::PreviewThumbnail;
use zbus::zvariant::{Fd, OwnedValue, Value};

use crate::SystemEvent;

struct ThumbnailJob {
    targets: Vec<(u64, String)>,
    max_w: u32,
    max_h: u32,
    tx: calloop::channel::Sender<SystemEvent>,
}

enum WorkerCommand {
    Capture(ThumbnailJob),
    Highlight(Vec<String>),
}

struct PipeReadMeta {
    width: u32,
    height: u32,
    stride: u32,
    format: u32,
    max_w: u32,
    max_h: u32,
}

struct PipeReaderHandle {
    pipe_tx: mpsc::Sender<PipeReader>,
    meta_tx: mpsc::Sender<Option<PipeReadMeta>>,
    res_rx: mpsc::Receiver<Option<PreviewThumbnail>>,
}

static WORKER_TX: OnceLock<mpsc::Sender<WorkerCommand>> = OnceLock::new();

#[cfg(target_env = "gnu")]
fn trim_heap() {
    extern "C" {
        fn malloc_trim(pad: usize) -> std::ffi::c_int;
    }
    unsafe {
        let _ = malloc_trim(0);
    }
}

#[cfg(not(target_env = "gnu"))]
fn trim_heap() {}

fn spawn_pipe_reader() -> PipeReaderHandle {
    let (pipe_tx, pipe_rx) = mpsc::channel::<PipeReader>();
    let (meta_tx, meta_rx) = mpsc::channel::<Option<PipeReadMeta>>();
    let (res_tx, res_rx) = mpsc::channel::<Option<PreviewThumbnail>>();

    let _ = std::thread::Builder::new()
        .name("neonpear-pipe-rd".into())
        .spawn(move || {
            while let Ok(mut reader) = pipe_rx.recv() {
                let mut raw = Vec::new();
                let _ = reader.read_to_end(&mut raw);
                drop(reader);

                let Ok(meta_opt) = meta_rx.recv() else {
                    break;
                };

                let thumb = meta_opt.and_then(|m| {
                    if m.width == 0
                        || m.height == 0
                        || (raw.len() as u32) < m.stride.saturating_mul(m.height)
                    {
                        None
                    } else {
                        Some(downscale_to_premul(
                            &raw, m.width, m.height, m.stride, m.format, m.max_w, m.max_h,
                        ))
                    }
                });

                drop(raw);
                trim_heap();

                if res_tx.send(thumb).is_err() {
                    break;
                }
            }
        });

    PipeReaderHandle {
        pipe_tx,
        meta_tx,
        res_rx,
    }
}

fn worker_sender() -> &'static mpsc::Sender<WorkerCommand> {
    WORKER_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<WorkerCommand>();
        let _ = std::thread::Builder::new()
            .name("neonpear-thumbs".into())
            .spawn(move || worker_loop(rx));
        tx
    })
}

fn send_highlight(conn: &zbus::blocking::Connection, uuids: &[String]) -> bool {
    let refs: Vec<&str> = uuids.iter().map(String::as_str).collect();
    if let Err(e) = conn.call_method(
        Some("org.kde.KWin"),
        "/org/kde/KWin/HighlightWindow",
        Some("org.kde.KWin.HighlightWindow"),
        "highlightWindows",
        &(refs,),
    ) {
        tracing::debug!(error = %e, "KWin HighlightWindow no respondió");
        return false;
    }
    true
}

fn worker_loop(rx: mpsc::Receiver<WorkerCommand>) {
    let mut conn: Option<zbus::blocking::Connection> = None;
    let pipe_reader = spawn_pipe_reader();

    while let Ok(first) = rx.recv() {
        let mut latest_capture: Option<ThumbnailJob> = None;
        let mut latest_highlight: Option<Vec<String>> = None;

        match first {
            WorkerCommand::Capture(j) => latest_capture = Some(j),
            WorkerCommand::Highlight(u) => latest_highlight = Some(u),
        }

        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                WorkerCommand::Capture(j) => latest_capture = Some(j),
                WorkerCommand::Highlight(u) => latest_highlight = Some(u),
            }
        }

        if conn.is_none() {
            match zbus::blocking::Connection::session() {
                Ok(c) => conn = Some(c),
                Err(e) => {
                    tracing::warn!("No se pudo abrir sesión D-Bus para KWin: {e}");
                    continue;
                }
            }
        }

        let Some(ref c) = conn else {
            continue;
        };

        let mut dbus_failed = false;

        if let Some(uuids) = latest_highlight {
            if !send_highlight(c, &uuids) {
                dbus_failed = true;
            }
        }

        if let Some(job) = latest_capture {
            for (window_id, uuid) in job.targets {
                if uuid.is_empty() {
                    continue;
                }
                match capture_window(c, &pipe_reader, &uuid, job.max_w, job.max_h) {
                    Ok(thumbnail) => {
                        if job
                            .tx
                            .send(SystemEvent::WindowThumbnailReady {
                                window_id,
                                thumbnail,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(e) => {
                        tracing::debug!(
                            window_id,
                            uuid = %uuid,
                            error = %e,
                            "KWin ScreenShot2 no devolvió miniatura para la ventana"
                        );
                        if e.contains("D-Bus") {
                            dbus_failed = true;
                        }
                    }
                }
            }
            trim_heap();
        }

        if dbus_failed {
            conn = None;
        }
    }
}

/// Encola la captura de miniaturas en el hilo trabajador persistente.
pub fn request_window_thumbnails(
    targets: Vec<(u64, String)>,
    max_w: u32,
    max_h: u32,
    tx: calloop::channel::Sender<SystemEvent>,
) {
    if targets.is_empty() {
        return;
    }
    let _ = worker_sender().send(WorkerCommand::Capture(ThumbnailJob {
        targets,
        max_w,
        max_h,
        tx,
    }));
}

/// Activa o desactiva el resaltado temporal de ventana (Window Peek) en KWin.
pub fn highlight_windows(uuids: Vec<String>) {
    tracing::debug!(?uuids, "Enviando HighlightWindow a KWin");
    let _ = worker_sender().send(WorkerCommand::Highlight(uuids));
}

fn extract_u32(map: &HashMap<String, OwnedValue>, key: &str) -> Option<u32> {
    let val = map.get(key)?;
    match &**val {
        Value::U32(n) => Some(*n),
        Value::I32(n) if *n >= 0 => Some(*n as u32),
        Value::U64(n) => u32::try_from(*n).ok(),
        _ => None,
    }
}

fn capture_window(
    conn: &zbus::blocking::Connection,
    pipe_reader: &PipeReaderHandle,
    uuid: &str,
    max_w: u32,
    max_h: u32,
) -> Result<PreviewThumbnail, String> {
    let (reader, writer) = std::io::pipe().map_err(|e| format!("pipe: {e}"))?;
    pipe_reader
        .pipe_tx
        .send(reader)
        .map_err(|_| "pipe reader cerrado".to_string())?;

    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("include-decoration", Value::Bool(true));
    options.insert("include-cursor", Value::Bool(false));
    options.insert("native-resolution", Value::Bool(false));

    let reply = conn.call_method(
        Some("org.kde.KWin"),
        "/org/kde/KWin/ScreenShot2",
        Some("org.kde.KWin.ScreenShot2"),
        "CaptureWindow",
        &(uuid, &options, Fd::from(writer.as_fd())),
    );
    drop(writer);

    let parsed_meta = reply
        .map_err(|e| format!("CaptureWindow D-Bus: {e}"))
        .and_then(|r| {
            let meta: HashMap<String, OwnedValue> = r
                .body()
                .deserialize()
                .map_err(|e| format!("deserialize meta: {e}"))?;
            let width = extract_u32(&meta, "width").ok_or_else(|| "falta width".to_string())?;
            let height = extract_u32(&meta, "height").ok_or_else(|| "falta height".to_string())?;
            let stride = extract_u32(&meta, "stride").unwrap_or(width * 4);
            let format = extract_u32(&meta, "format").unwrap_or(6);
            Ok(PipeReadMeta {
                width,
                height,
                stride,
                format,
                max_w,
                max_h,
            })
        });

    match parsed_meta {
        Ok(m) => {
            let _ = pipe_reader.meta_tx.send(Some(m));
            pipe_reader
                .res_rx
                .recv()
                .map_err(|_| "pipe reader cerrado".to_string())?
                .ok_or_else(|| "buffer incompleto".to_string())
        }
        Err(e) => {
            let _ = pipe_reader.meta_tx.send(None);
            let _ = pipe_reader.res_rx.recv();
            Err(e)
        }
    }
}

fn decode_qimage_pixel_premul(px: &[u8], format: u32) -> [u8; 4] {
    match format {
        4 => [px[2], px[1], px[0], 255],
        5 => {
            let a = px[3] as u16;
            [
                ((px[2] as u16 * a) / 255) as u8,
                ((px[1] as u16 * a) / 255) as u8,
                ((px[0] as u16 * a) / 255) as u8,
                px[3],
            ]
        }
        6 => [px[2], px[1], px[0], px[3]],
        17 => [px[0], px[1], px[2], 255],
        18 => {
            let a = px[3] as u16;
            [
                ((px[0] as u16 * a) / 255) as u8,
                ((px[1] as u16 * a) / 255) as u8,
                ((px[2] as u16 * a) / 255) as u8,
                px[3],
            ]
        }
        19 => [px[0], px[1], px[2], px[3]],
        _ => [px[2], px[1], px[0], px[3]],
    }
}

fn downscale_to_premul(
    raw: &[u8],
    src_w: u32,
    src_h: u32,
    stride: u32,
    format: u32,
    max_w: u32,
    max_h: u32,
) -> PreviewThumbnail {
    let scale = (max_w as f32 / src_w as f32)
        .min(max_h as f32 / src_h as f32)
        .min(1.0);
    let dst_w = ((src_w as f32 * scale).round() as u32).max(1);
    let dst_h = ((src_h as f32 * scale).round() as u32).max(1);

    let mut out = vec![0u8; (dst_w * dst_h * 4) as usize];
    let step_x = src_w as f32 / dst_w as f32;
    let step_y = src_h as f32 / dst_h as f32;

    for dy in 0..dst_h {
        let sy0 = ((dy as f32) * step_y).floor() as u32;
        let sy1 = (((dy + 1) as f32) * step_y).ceil().min(src_h as f32) as u32;
        let sy1 = sy1.max(sy0 + 1).min(src_h);

        for dx in 0..dst_w {
            let sx0 = ((dx as f32) * step_x).floor() as u32;
            let sx1 = (((dx + 1) as f32) * step_x).ceil().min(src_w as f32) as u32;
            let sx1 = sx1.max(sx0 + 1).min(src_w);

            let mut acc = [0u32; 4];
            let mut count = 0u32;
            for sy in sy0..sy1 {
                let row = (sy * stride) as usize;
                for sx in sx0..sx1 {
                    let off = row + (sx * 4) as usize;
                    let p = decode_qimage_pixel_premul(&raw[off..off + 4], format);
                    acc[0] += p[0] as u32;
                    acc[1] += p[1] as u32;
                    acc[2] += p[2] as u32;
                    acc[3] += p[3] as u32;
                    count += 1;
                }
            }

            let dst_off = ((dy * dst_w + dx) * 4) as usize;
            let div = count.max(1);
            out[dst_off] = (acc[0] / div) as u8;
            out[dst_off + 1] = (acc[1] / div) as u8;
            out[dst_off + 2] = (acc[2] / div) as u8;
            out[dst_off + 3] = (acc[3] / div) as u8;
        }
    }

    PreviewThumbnail {
        width: dst_w,
        height: dst_h,
        rgba_premul: out,
    }
}
