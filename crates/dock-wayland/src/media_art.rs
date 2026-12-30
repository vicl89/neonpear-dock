use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, OnceLock};

use dock_core::media::MediaArtwork;

use crate::SystemEvent;

const MAX_LOCAL_ART_BYTES: u64 = 5 * 1024 * 1024;
const MAX_REMOTE_ART_BYTES: u64 = 5 * 1024 * 1024;

struct MediaArtJob {
    generation: u64,
    bus_name: String,
    art_url: String,
    target_px: u32,
    tx: calloop::channel::Sender<SystemEvent>,
}

static LATEST_GENERATION: AtomicU64 = AtomicU64::new(0);
static WORKER_TX: OnceLock<mpsc::Sender<MediaArtJob>> = OnceLock::new();

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn trim_heap() {
    extern "C" {
        fn malloc_trim(pad: usize) -> std::ffi::c_int;
    }
    unsafe {
        let _ = malloc_trim(0);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn trim_heap() {}

fn worker_sender() -> &'static mpsc::Sender<MediaArtJob> {
    WORKER_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<MediaArtJob>();
        let _ = std::thread::Builder::new()
            .name("neonpear-media-art".into())
            .spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        job = newer;
                    }
                    if LATEST_GENERATION.load(Ordering::Relaxed) != job.generation {
                        continue;
                    }

                    let artwork = fetch_and_decode_artwork(&job.art_url, job.target_px);
                    trim_heap();

                    if LATEST_GENERATION.load(Ordering::Relaxed) != job.generation {
                        continue;
                    }

                    if job
                        .tx
                        .send(SystemEvent::MediaArtReady {
                            generation: job.generation,
                            bus_name: job.bus_name,
                            art_url: job.art_url,
                            artwork,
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

/// Cancela cualquier descarga o decodificación de portada pendiente.
pub fn cancel_pending() {
    LATEST_GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Encola la carga asíncrona de una portada (`file://` o `https://`/`http://`) en hilo secundario.
pub fn request_media_art(
    bus_name: String,
    art_url: String,
    target_px: u32,
    tx: calloop::channel::Sender<SystemEvent>,
) -> u64 {
    let generation = LATEST_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let _ = worker_sender().send(MediaArtJob {
        generation,
        bus_name,
        art_url,
        target_px: target_px.clamp(64, 256),
        tx,
    });
    generation
}

fn fetch_and_decode_artwork(raw_url: &str, target_px: u32) -> Option<MediaArtwork> {
    let url = normalize_art_url(raw_url)?;
    let bytes = if url.starts_with("file://") {
        let path = parse_file_uri(&url)?;
        read_bounded_file(&path, MAX_LOCAL_ART_BYTES)?
    } else if url.starts_with("https://") || url.starts_with("http://") {
        fetch_bounded_http(&url, MAX_REMOTE_ART_BYTES)?
    } else if url.starts_with('/') {
        read_bounded_file(&PathBuf::from(&url), MAX_LOCAL_ART_BYTES)?
    } else {
        return None;
    };

    let decoded = dock_render::icons::decode_media_art_bytes(&bytes, target_px);
    drop(bytes);
    decoded
}

fn normalize_art_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(id) = trimmed.strip_prefix("https://open.spotify.com/image/") {
        return Some(format!("https://i.scdn.co/image/{id}"));
    }
    if let Some(id) = trimmed.strip_prefix("http://open.spotify.com/image/") {
        return Some(format!("https://i.scdn.co/image/{id}"));
    }
    Some(trimmed.to_string())
}

fn parse_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path_part.starts_with('/') {
        return None;
    }
    let decoded = percent_decode(path_part)?;
    Some(PathBuf::from(decoded))
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex_nibble(bytes[i + 1]);
            let lo = hex_nibble(bytes[i + 2]);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn read_bounded_file(path: &PathBuf, max_bytes: u64) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > max_bytes {
            tracing::debug!(?path, size = meta.len(), "Portada local excede límite de tamaño");
            return None;
        }
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    if (buf.len() as u64) > max_bytes || buf.is_empty() {
        return None;
    }
    Some(buf)
}

fn fetch_bounded_http(url: &str, max_bytes: u64) -> Option<Vec<u8>> {
    let max_size_str = max_bytes.to_string();
    let mut child = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--proto",
            "=https,http",
            "--max-time",
            "6",
            "--max-filesize",
            &max_size_str,
            "--max-redirs",
            "4",
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let mut buf = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut buf);
    }

    if (buf.len() as u64) > max_bytes {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }

    let status = child.wait().ok()?;
    if !status.success() || buf.is_empty() {
        return None;
    }
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_file_uris_with_percent_encoding_and_utf8() {
        assert_eq!(
            parse_file_uri("file:///home/user/My%20Music/Canc%C3%B3n%2001.jpg"),
            Some(PathBuf::from("/home/user/My Music/Cancón 01.jpg"))
        );
        assert_eq!(
            parse_file_uri("file://localhost/tmp/cover.png"),
            Some(PathBuf::from("/tmp/cover.png"))
        );
        assert_eq!(parse_file_uri("file://remote-host/tmp/cover.png"), None);
        assert_eq!(parse_file_uri("https://example.com/a.jpg"), None);
    }

    #[test]
    fn normalizes_spotify_open_image_urls() {
        assert_eq!(
            normalize_art_url("https://open.spotify.com/image/ab67616d0000b273"),
            Some("https://i.scdn.co/image/ab67616d0000b273".to_string())
        );
        assert_eq!(
            normalize_art_url("  https://i.scdn.co/image/xyz  "),
            Some("https://i.scdn.co/image/xyz".to_string())
        );
        assert_eq!(normalize_art_url("   "), None);
    }
}
