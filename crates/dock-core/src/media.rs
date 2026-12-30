use std::time::Instant;

use crate::desktop::{normalize_id, DesktopApp};
use crate::preview::PREVIEW_GAP_FROM_PILL;
use crate::DockPosition;

pub const MEDIA_CARD_W: f32 = 332.0;
pub const MEDIA_CARD_PAD: f32 = 12.0;
pub const MEDIA_ART_SIZE: f32 = 72.0;
pub const MEDIA_ART_RADIUS: f32 = 10.0;
pub const MEDIA_ART_GAP: f32 = 12.0;
pub const MEDIA_ROW_GAP: f32 = 10.0;
pub const MEDIA_BAR_ROW_H: f32 = 20.0;
pub const MEDIA_BAR_HEIGHT: f32 = 4.0;
pub const MEDIA_BAR_HIT_H: f32 = 16.0;
pub const MEDIA_TIME_COL_W: f32 = 42.0;
pub const MEDIA_CONTROLS_H: f32 = 34.0;
pub const MEDIA_BTN_MAIN_SIZE: f32 = 34.0;
pub const MEDIA_BTN_SIDE_SIZE: f32 = 28.0;
pub const MEDIA_BTN_AUX_SIZE: f32 = 26.0;
pub const MEDIA_BTN_GAP: f32 = 14.0;
pub const MEDIA_CORNER_RADIUS: f32 = 14.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl PlaybackStatus {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "playing" => Self::Playing,
            "paused" => Self::Paused,
            _ => Self::Stopped,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopStatus {
    None,
    Track,
    Playlist,
}

impl LoopStatus {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "track" => Some(Self::Track),
            "playlist" => Some(Self::Playlist),
            _ => None,
        }
    }

    pub fn as_dbus_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Track => "Track",
            Self::Playlist => "Playlist",
        }
    }

    pub fn next_cycle(self) -> Self {
        match self {
            Self::None => Self::Playlist,
            Self::Playlist => Self::Track,
            Self::Track => Self::None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MediaArtwork {
    pub width: u32,
    pub height: u32,
    /// Píxeles RGBA8888 con alfa premultiplicado (cuadrados, ≤ 256×256).
    pub rgba_premul: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct MprisPlayerState {
    pub bus_name: String,
    pub desktop_entry: Option<String>,
    pub identity: String,
    pub pid: Option<u32>,
    pub ppid: Option<u32>,
    pub status: PlaybackStatus,
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub art_url: Option<String>,
    pub track_url: Option<String>,
    pub track_id: Option<String>,
    pub length_us: i64,
    pub position_us: i64,
    pub position_updated_at: Instant,
    pub rate: f64,
    pub can_go_previous: bool,
    pub can_go_next: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_seek: bool,
    pub shuffle: Option<bool>,
    pub loop_status: Option<LoopStatus>,
}

impl MprisPlayerState {
    pub fn new(bus_name: String) -> Self {
        Self {
            bus_name,
            desktop_entry: None,
            identity: String::new(),
            pid: None,
            ppid: None,
            status: PlaybackStatus::Stopped,
            title: String::new(),
            artists: Vec::new(),
            album: String::new(),
            art_url: None,
            track_url: None,
            track_id: None,
            length_us: 0,
            position_us: 0,
            position_updated_at: Instant::now(),
            rate: 1.0,
            can_go_previous: false,
            can_go_next: false,
            can_play: false,
            can_pause: false,
            can_seek: false,
            shuffle: None,
            loop_status: None,
        }
    }

    pub fn artist_line(&self) -> String {
        self.artists
            .iter()
            .map(|a| a.trim())
            .filter(|a| !a.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn display_title(&self, fallback_app_name: &str) -> String {
        let t = self.title.trim();
        if !t.is_empty() {
            return t.to_string();
        }
        let id = self.identity.trim();
        if !id.is_empty() {
            return id.to_string();
        }
        fallback_app_name.trim().to_string()
    }

    pub fn has_loaded_track(&self) -> bool {
        if self.status == PlaybackStatus::Stopped {
            return false;
        }
        !self.title.trim().is_empty()
            || !self.artist_line().is_empty()
            || !self.album.trim().is_empty()
            || self.art_url.as_deref().is_some_and(|u| !u.trim().is_empty())
            || self.length_us > 0
    }

    pub fn normalized_bus_app(&self) -> String {
        normalize_mpris_bus_name(&self.bus_name)
    }

    pub fn is_web_browser(&self, dock_app: Option<&DesktopApp>) -> bool {
        if self
            .desktop_entry
            .as_deref()
            .is_some_and(is_web_browser_identifier)
        {
            return true;
        }
        let bus_norm = self.normalized_bus_app();
        if is_web_browser_identifier(&bus_norm) {
            return true;
        }
        if !self.identity.trim().is_empty() && is_web_browser_identifier(&self.identity) {
            return true;
        }
        if let Some(app) = dock_app {
            if is_web_browser_identifier(&app.id)
                || app
                    .exec_binary
                    .as_deref()
                    .is_some_and(is_web_browser_identifier)
                || app
                    .startup_wm_class
                    .as_deref()
                    .is_some_and(is_web_browser_identifier)
            {
                return true;
            }
        }
        false
    }

    pub fn should_show_preview(&self, dock_app: Option<&DesktopApp>) -> bool {
        if !self.has_loaded_track() {
            return false;
        }
        if self.is_web_browser(dock_app) {
            self.status == PlaybackStatus::Playing
        } else {
            matches!(self.status, PlaybackStatus::Playing | PlaybackStatus::Paused)
        }
    }

    pub fn can_toggle_play_pause(&self) -> bool {
        match self.status {
            PlaybackStatus::Playing => self.can_pause,
            PlaybackStatus::Paused | PlaybackStatus::Stopped => self.can_play,
        }
    }

    pub fn estimated_position_us(&self, now: Instant) -> i64 {
        let base = self.position_us.max(0);
        let raw = if self.status == PlaybackStatus::Playing {
            let elapsed_us = now
                .saturating_duration_since(self.position_updated_at)
                .as_micros()
                .min(i64::MAX as u128);
            let rate = if self.rate.is_finite() && self.rate > 0.0 {
                self.rate
            } else {
                1.0
            };
            let delta = ((elapsed_us as f64) * rate).round();
            let delta_i64 = if delta.is_finite() && delta >= 0.0 {
                delta.min(i64::MAX as f64) as i64
            } else {
                0
            };
            base.saturating_add(delta_i64)
        } else {
            base
        };

        if self.length_us > 0 {
            raw.clamp(0, self.length_us)
        } else {
            raw.max(0)
        }
    }

    pub fn progress_fraction(&self, now: Instant) -> f32 {
        if self.length_us <= 0 {
            return 0.0;
        }
        let pos = self.estimated_position_us(now);
        ((pos as f64) / (self.length_us as f64)).clamp(0.0, 1.0) as f32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MprisCommand {
    PlayPause {
        bus_name: String,
    },
    Previous {
        bus_name: String,
    },
    Next {
        bus_name: String,
    },
    SetPosition {
        bus_name: String,
        track_id: Option<String>,
        target_us: i64,
        current_us: i64,
    },
    SetShuffle {
        bus_name: String,
        enabled: bool,
    },
    SetLoopStatus {
        bus_name: String,
        status: LoopStatus,
    },
    RefreshPosition {
        bus_name: String,
    },
}

const MPRIS_BUS_PREFIX: &str = "org.mpris.MediaPlayer2.";

/// Normaliza el nombre de bus MPRIS2 retirando el prefijo `org.mpris.MediaPlayer2.`
/// y el sufijo `.instance*` usado por navegadores y reproductores multi-instancia.
pub fn normalize_mpris_bus_name(bus_name: &str) -> String {
    let trimmed = bus_name.trim();
    let without_prefix = trimmed
        .strip_prefix(MPRIS_BUS_PREFIX)
        .unwrap_or(trimmed);
    let base = if let Some(idx) = without_prefix.to_ascii_lowercase().find(".instance") {
        &without_prefix[..idx]
    } else {
        without_prefix
    };
    normalize_id(base)
}

const BROWSER_IDENTIFIERS: &[&str] = &[
    "brave",
    "brave-browser",
    "brave-browser-beta",
    "brave-browser-nightly",
    "chrome",
    "google-chrome",
    "google-chrome-stable",
    "google-chrome-beta",
    "google-chrome-unstable",
    "chromium",
    "chromium-browser",
    "chromium-freeworld",
    "firefox",
    "firefox-esr",
    "firefox-nightly",
    "firefox-developer-edition",
    "librewolf",
    "waterfox",
    "floorp",
    "zen",
    "zen-browser",
    "microsoft-edge",
    "microsoft-edge-stable",
    "microsoft-edge-beta",
    "microsoft-edge-dev",
    "edge",
    "vivaldi",
    "vivaldi-stable",
    "vivaldi-snapshot",
    "opera",
    "epiphany",
    "falkon",
    "thorium",
    "thorium-browser",
    "ungoogled-chromium",
    "helium",
    "qutebrowser",
    "midori",
    "tor-browser",
];

/// Determina si un identificador (`DesktopEntry`, nombre de bus normalizado, `app_id` o binario)
/// corresponde a un navegador web (incluyendo variantes reverse-DNS y PWAs basadas en Chromium).
pub fn is_web_browser_identifier(raw: &str) -> bool {
    let norm = normalize_id(raw);
    if norm.is_empty() {
        return false;
    }

    if BROWSER_IDENTIFIERS.contains(&norm.as_str()) {
        return true;
    }

    // Reverse-DNS como `org.mozilla.firefox`, `org.gnome.epiphany`, `com.brave.browser`, `app.zen_browser.zen`
    if let Some(last) = norm.rsplit('.').next() {
        if BROWSER_IDENTIFIERS.contains(&last) {
            return true;
        }
    }

    // Nombres compuestos tipo `brave browser`, `google chrome`, `mozilla firefox`, `zen browser`
    let dashed = norm.replace([' ', '_'], "-");
    if BROWSER_IDENTIFIERS.contains(&dashed.as_str()) {
        return true;
    }
    if dashed.contains("mozilla-firefox")
        || dashed.contains("zen-browser")
        || dashed.contains("brave-browser")
        || dashed.contains("google-chrome")
        || dashed.contains("microsoft-edge")
    {
        return true;
    }

    // PWAs de Chromium/Brave/Edge (`brave-<32chars>-default`, `chrome-<32chars>-default`, etc.)
    for prefix in ["brave-", "chrome-", "chromium-", "msedge-", "vivaldi-"] {
        if let Some(rest) = norm.strip_prefix(prefix) {
            if rest.contains("-default") || rest.contains("-profile") {
                return true;
            }
        }
    }

    false
}

/// Comprueba si un identificador MPRIS (`DesktopEntry` o bus normalizado) coincide con `app`
/// mediante `DesktopApp::matches_app_id` o alias conocidos de reproductores populares.
fn matches_player_identifier(app: &DesktopApp, candidate: &str) -> bool {
    let norm = normalize_id(candidate);
    if norm.is_empty() {
        return false;
    }
    if app.matches_app_id(&norm) {
        return true;
    }

    let aliases: &[&str] = match norm.as_str() {
        "spotify" => &["com.spotify.client", "spotify-launcher", "spotify"],
        "vlc" => &["org.videolan.vlc", "vlc"],
        "elisa" => &["org.kde.elisa", "elisa"],
        "deezer" | "deezer-desktop" | "deezer-enhanced" => {
            &["deezer", "deezer-desktop", "deezer-enhanced", "dev.aunetx.deezer"]
        }
        "amberol" => &["io.bassi.amberol", "amberol"],
        "firefox" => &["org.mozilla.firefox", "firefox", "firefox-esr"],
        "brave" | "brave-browser" => &["brave-browser", "com.brave.browser", "brave"],
        "chrome" | "google-chrome" => &["google-chrome", "com.google.chrome", "chrome"],
        "chromium" => &["chromium", "chromium-browser", "org.chromium.chromium"],
        "vivaldi" => &["vivaldi-stable", "vivaldi", "com.vivaldi.vivaldi"],
        "edge" | "microsoft-edge" => &["microsoft-edge", "com.microsoft.edge"],
        "zen" | "zen-browser" => &["app.zen_browser.zen", "zen-browser", "zen"],
        _ => &[],
    };

    aliases.iter().any(|alias| app.matches_app_id(alias))
}

fn is_youtube_music_hint(player: &MprisPlayerState) -> bool {
    let check = |s: &str| {
        let lower = s.to_ascii_lowercase();
        lower.contains("music.youtube.com")
            || lower.contains("ytimg.com")
            || lower.contains("googleusercontent.com")
    };
    player.track_url.as_deref().is_some_and(check)
        || player.art_url.as_deref().is_some_and(check)
}

/// Selecciona el reproductor MPRIS2 elegible que mejor corresponde a `app`,
/// combinando `DesktopEntry`, nombre de bus normalizado, PID/PPID de KWin y pistas de título/PWA.
pub fn match_mpris_player<'a>(
    players: &'a [MprisPlayerState],
    app: &DesktopApp,
    window_pids: &[u32],
    window_titles: &[String],
) -> Option<&'a MprisPlayerState> {
    let mut best: Option<(u32, &'a MprisPlayerState)> = None;
    let app_name_lower = app.name.to_ascii_lowercase();
    let app_id_lower = app.id.to_ascii_lowercase();
    let is_ytm_app = app_name_lower.contains("youtube music")
        || app_name_lower.contains("yt music")
        || app_id_lower.contains("youtube-music")
        || app_id_lower.contains("youtubemusic");

    for player in players {
        if !player.should_show_preview(Some(app)) {
            continue;
        }

        let mut score: u32 = 0;

        if let Some(ref de) = player.desktop_entry {
            if matches_player_identifier(app, de) {
                score = score.max(100);
            }
        }

        let bus_norm = player.normalized_bus_app();
        if matches_player_identifier(app, &bus_norm) {
            score = score.max(75);
        }

        let pid_matches = player.pid.is_some_and(|p| window_pids.contains(&p))
            || player.ppid.is_some_and(|pp| window_pids.contains(&pp));
        if pid_matches {
            score = score.max(50);
        }

        if score == 0 {
            continue;
        }

        // Bonificación si el título de alguna ventana del ícono coincide con la pista (útil en PWAs)
        let track_title = player.title.trim();
        if !track_title.is_empty() {
            let title_lower = track_title.to_ascii_lowercase();
            if window_titles
                .iter()
                .any(|wt| wt.to_ascii_lowercase().contains(&title_lower))
            {
                score = score.saturating_add(30);
            }
        }

        if is_ytm_app && is_youtube_music_hint(player) {
            score = score.saturating_add(25);
        }

        if player.status == PlaybackStatus::Playing {
            score = score.saturating_add(10);
        }
        if !track_title.is_empty() {
            score = score.saturating_add(5);
        }

        let replace = match best {
            None => true,
            Some((best_score, best_player)) => {
                score > best_score
                    || (score == best_score && player.bus_name < best_player.bus_name)
            }
        };
        if replace {
            best = Some((score, player));
        }
    }

    best.map(|(_, p)| p)
}

/// Formatea microsegundos como `m:ss` o `h:mm:ss`.
pub fn format_duration_us(us: i64) -> String {
    let total_secs = (us.max(0) / 1_000_000) as u64;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

/// Formatea el tiempo restante como `-m:ss` o `-h:mm:ss`.
pub fn format_remaining_us(position_us: i64, length_us: i64) -> String {
    let remaining = length_us.max(0).saturating_sub(position_us.max(0));
    format!("-{}", format_duration_us(remaining))
}

/// Convierte una coordenada X sobre la barra de progreso en microsegundos objetivo para *seek*.
pub fn seek_position_from_x(
    bar_rect: [f32; 4],
    x: f32,
    length_us: i64,
    can_seek: bool,
) -> Option<i64> {
    if !can_seek || length_us <= 0 || bar_rect[2] <= 0.0 || !x.is_finite() {
        return None;
    }
    let frac = ((x - bar_rect[0]) / bar_rect[2]).clamp(0.0, 1.0);
    let target = ((length_us as f64) * f64::from(frac)).round();
    if !target.is_finite() {
        return None;
    }
    Some((target as i64).clamp(0, length_us))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaPreviewHit {
    Shuffle,
    Previous,
    PlayPause,
    Next,
    Loop,
    SeekBar(f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaPreviewLayout {
    pub box_rect: [f32; 4],
    pub art_rect: [f32; 4],
    pub title_rect: [f32; 4],
    pub artist_rect: [f32; 4],
    pub album_rect: [f32; 4],
    pub elapsed_rect: Option<[f32; 4]>,
    pub remaining_rect: Option<[f32; 4]>,
    pub progress_bar_rect: Option<[f32; 4]>,
    pub progress_hit_rect: Option<[f32; 4]>,
    pub shuffle_rect: Option<[f32; 4]>,
    pub prev_rect: [f32; 4],
    pub play_pause_rect: [f32; 4],
    pub next_rect: [f32; 4],
    pub loop_rect: Option<[f32; 4]>,
}

fn rect_contains(rect: [f32; 4], x: f32, y: f32) -> bool {
    x >= rect[0] && x <= rect[0] + rect[2] && y >= rect[1] && y <= rect[1] + rect[3]
}

impl MediaPreviewLayout {
    pub fn compute(
        anchor_axis: f32,
        pill_rect: [f32; 4],
        canvas_size: (u32, u32),
        position: DockPosition,
        has_progress: bool,
        has_shuffle: bool,
        has_loop: bool,
    ) -> Self {
        let cw = canvas_size.0 as f32;
        let ch = canvas_size.1 as f32;
        let box_w = MEDIA_CARD_W.min((cw - 24.0).max(240.0));
        let bar_block_h = if has_progress {
            MEDIA_ROW_GAP + MEDIA_BAR_ROW_H
        } else {
            0.0
        };
        let box_h = MEDIA_CARD_PAD
            + MEDIA_ART_SIZE
            + bar_block_h
            + MEDIA_ROW_GAP
            + MEDIA_CONTROLS_H
            + (MEDIA_CARD_PAD - 2.0);

        let [px, py, pw, ph] = pill_rect;
        let (bx, by) = match position {
            DockPosition::Bottom => {
                let x = (anchor_axis - box_w * 0.5).clamp(12.0, (cw - box_w - 12.0).max(12.0));
                let y = (py - PREVIEW_GAP_FROM_PILL - box_h).max(8.0);
                (x, y)
            }
            DockPosition::Top => {
                let x = (anchor_axis - box_w * 0.5).clamp(12.0, (cw - box_w - 12.0).max(12.0));
                let y = (py + ph + PREVIEW_GAP_FROM_PILL).min((ch - box_h - 8.0).max(8.0));
                (x, y)
            }
            DockPosition::Left => {
                let x = (px + pw + PREVIEW_GAP_FROM_PILL).min((cw - box_w - 8.0).max(8.0));
                let y = (anchor_axis - box_h * 0.5).clamp(12.0, (ch - box_h - 12.0).max(12.0));
                (x, y)
            }
            DockPosition::Right => {
                let x = (px - PREVIEW_GAP_FROM_PILL - box_w).max(8.0);
                let y = (anchor_axis - box_h * 0.5).clamp(12.0, (ch - box_h - 12.0).max(12.0));
                (x, y)
            }
        };

        let art_x = bx + MEDIA_CARD_PAD;
        let art_y = by + MEDIA_CARD_PAD;
        let art_rect = [art_x, art_y, MEDIA_ART_SIZE, MEDIA_ART_SIZE];

        let meta_x = art_x + MEDIA_ART_SIZE + MEDIA_ART_GAP;
        let meta_w = (bx + box_w - MEDIA_CARD_PAD - meta_x).max(60.0);
        let title_rect = [meta_x, art_y + 6.0, meta_w, 20.0];
        let artist_rect = [meta_x, art_y + 29.0, meta_w, 18.0];
        let album_rect = [meta_x, art_y + 49.0, meta_w, 16.0];

        let mut cursor_y = art_y + MEDIA_ART_SIZE;

        let (elapsed_rect, remaining_rect, progress_bar_rect, progress_hit_rect) = if has_progress {
            let row_y = cursor_y + MEDIA_ROW_GAP;
            cursor_y = row_y + MEDIA_BAR_ROW_H;
            let inner_x = bx + MEDIA_CARD_PAD;
            let inner_w = (box_w - MEDIA_CARD_PAD * 2.0).max(120.0);
            let time_gap = 8.0;
            let el_rect = [inner_x, row_y + 2.0, MEDIA_TIME_COL_W, 16.0];
            let rem_rect = [
                inner_x + inner_w - MEDIA_TIME_COL_W,
                row_y + 2.0,
                MEDIA_TIME_COL_W,
                16.0,
            ];
            let bar_x = inner_x + MEDIA_TIME_COL_W + time_gap;
            let bar_w = (inner_w - MEDIA_TIME_COL_W * 2.0 - time_gap * 2.0).max(40.0);
            let bar_y = row_y + (MEDIA_BAR_ROW_H - MEDIA_BAR_HEIGHT) * 0.5;
            let hit_y = row_y + (MEDIA_BAR_ROW_H - MEDIA_BAR_HIT_H) * 0.5;
            (
                Some(el_rect),
                Some(rem_rect),
                Some([bar_x, bar_y, bar_w, MEDIA_BAR_HEIGHT]),
                Some([bar_x, hit_y, bar_w, MEDIA_BAR_HIT_H]),
            )
        } else {
            (None, None, None, None)
        };

        let controls_y = cursor_y + MEDIA_ROW_GAP;
        let center_x = bx + box_w * 0.5;
        let center_y = controls_y + MEDIA_CONTROLS_H * 0.5;

        let play_pause_rect = [
            center_x - MEDIA_BTN_MAIN_SIZE * 0.5,
            center_y - MEDIA_BTN_MAIN_SIZE * 0.5,
            MEDIA_BTN_MAIN_SIZE,
            MEDIA_BTN_MAIN_SIZE,
        ];
        let prev_x = play_pause_rect[0] - MEDIA_BTN_GAP - MEDIA_BTN_SIDE_SIZE;
        let prev_rect = [
            prev_x,
            center_y - MEDIA_BTN_SIDE_SIZE * 0.5,
            MEDIA_BTN_SIDE_SIZE,
            MEDIA_BTN_SIDE_SIZE,
        ];
        let next_x = play_pause_rect[0] + play_pause_rect[2] + MEDIA_BTN_GAP;
        let next_rect = [
            next_x,
            center_y - MEDIA_BTN_SIDE_SIZE * 0.5,
            MEDIA_BTN_SIDE_SIZE,
            MEDIA_BTN_SIDE_SIZE,
        ];

        let shuffle_rect = has_shuffle.then_some([
            prev_rect[0] - MEDIA_BTN_GAP - MEDIA_BTN_AUX_SIZE,
            center_y - MEDIA_BTN_AUX_SIZE * 0.5,
            MEDIA_BTN_AUX_SIZE,
            MEDIA_BTN_AUX_SIZE,
        ]);
        let loop_rect = has_loop.then_some([
            next_rect[0] + next_rect[2] + MEDIA_BTN_GAP,
            center_y - MEDIA_BTN_AUX_SIZE * 0.5,
            MEDIA_BTN_AUX_SIZE,
            MEDIA_BTN_AUX_SIZE,
        ]);

        Self {
            box_rect: [bx, by, box_w, box_h],
            art_rect,
            title_rect,
            artist_rect,
            album_rect,
            elapsed_rect,
            remaining_rect,
            progress_bar_rect,
            progress_hit_rect,
            shuffle_rect,
            prev_rect,
            play_pause_rect,
            next_rect,
            loop_rect,
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        rect_contains(self.box_rect, x, y)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<MediaPreviewHit> {
        if !self.contains(x, y) {
            return None;
        }
        if rect_contains(self.play_pause_rect, x, y) {
            return Some(MediaPreviewHit::PlayPause);
        }
        if rect_contains(self.prev_rect, x, y) {
            return Some(MediaPreviewHit::Previous);
        }
        if rect_contains(self.next_rect, x, y) {
            return Some(MediaPreviewHit::Next);
        }
        if self.shuffle_rect.is_some_and(|r| rect_contains(r, x, y)) {
            return Some(MediaPreviewHit::Shuffle);
        }
        if self.loop_rect.is_some_and(|r| rect_contains(r, x, y)) {
            return Some(MediaPreviewHit::Loop);
        }
        if let (Some(hit_rect), Some(bar_rect)) = (self.progress_hit_rect, self.progress_bar_rect) {
            if rect_contains(hit_rect, x, y) && bar_rect[2] > 0.0 {
                let frac = ((x - bar_rect[0]) / bar_rect[2]).clamp(0.0, 1.0);
                return Some(MediaPreviewHit::SeekBar(frac));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sample_app(id: &str, name: &str, bin: Option<&str>, wm: Option<&str>) -> DesktopApp {
        DesktopApp {
            id: id.to_string(),
            name: name.to_string(),
            exec: String::new(),
            exec_binary: bin.map(str::to_string),
            startup_wm_class: wm.map(str::to_string),
            icon_name: String::new(),
            icon_path: None,
            actions: Vec::new(),
        }
    }

    fn sample_player(bus: &str, de: Option<&str>, status: PlaybackStatus) -> MprisPlayerState {
        let mut p = MprisPlayerState::new(bus.to_string());
        p.desktop_entry = de.map(str::to_string);
        p.status = status;
        p.title = "Bohemian Rhapsody".to_string();
        p.artists = vec!["Queen".to_string()];
        p.album = "A Night at the Opera".to_string();
        p.length_us = 354_000_000;
        p.position_us = 84_000_000;
        p.can_play = true;
        p.can_pause = true;
        p.can_go_next = true;
        p.can_go_previous = true;
        p.can_seek = true;
        p
    }

    #[test]
    fn classifies_web_browsers_vs_dedicated_players() {
        for browser in [
            "brave-browser",
            "google-chrome",
            "chromium",
            "org.mozilla.firefox",
            "microsoft-edge",
            "vivaldi-stable",
            "opera",
            "app.zen_browser.zen",
            "librewolf",
            "brave-cinhimbnkkaeohfgghhklpknlkffjgod-Default",
        ] {
            assert!(
                is_web_browser_identifier(browser),
                "esperado navegador para `{browser}`"
            );
        }

        for dedicated in [
            "spotify",
            "com.spotify.Client",
            "deezer-desktop",
            "vlc",
            "org.videolan.VLC",
            "org.kde.elisa",
            "io.bassi.Amberol",
            "strawberry",
            "mpv",
        ] {
            assert!(
                !is_web_browser_identifier(dedicated),
                "esperado reproductor dedicado para `{dedicated}`"
            );
        }
    }

    #[test]
    fn visibility_rule_differentiates_dedicated_and_browser_players() {
        let spotify = sample_player("org.mpris.MediaPlayer2.spotify", Some("spotify"), PlaybackStatus::Playing);
        assert!(spotify.should_show_preview(None));

        let spotify_paused = sample_player("org.mpris.MediaPlayer2.spotify", Some("spotify"), PlaybackStatus::Paused);
        assert!(spotify_paused.should_show_preview(None));

        let spotify_stopped = sample_player("org.mpris.MediaPlayer2.spotify", Some("spotify"), PlaybackStatus::Stopped);
        assert!(!spotify_stopped.should_show_preview(None));

        let mut spotify_empty = MprisPlayerState::new("org.mpris.MediaPlayer2.spotify".to_string());
        spotify_empty.desktop_entry = Some("spotify".to_string());
        spotify_empty.status = PlaybackStatus::Playing;
        assert!(!spotify_empty.should_show_preview(None));

        let brave_playing = sample_player(
            "org.mpris.MediaPlayer2.chromium.instance1234",
            Some("brave-browser"),
            PlaybackStatus::Playing,
        );
        assert!(brave_playing.should_show_preview(None));

        let brave_paused = sample_player(
            "org.mpris.MediaPlayer2.chromium.instance1234",
            Some("brave-browser"),
            PlaybackStatus::Paused,
        );
        assert!(!brave_paused.should_show_preview(None));

        // PWA de YouTube Music sobre bus Chromium sigue regla de navegador (solo Playing)
        let ytm_app = sample_app(
            "brave-cinhimbnkkaeohfgghhklpknlkffjgod-Default",
            "YouTube Music",
            Some("brave-browser"),
            None,
        );
        assert!(brave_playing.should_show_preview(Some(&ytm_app)));
        assert!(!brave_paused.should_show_preview(Some(&ytm_app)));
    }

    #[test]
    fn normalizes_mpris_bus_names() {
        assert_eq!(
            normalize_mpris_bus_name("org.mpris.MediaPlayer2.spotify"),
            "spotify"
        );
        assert_eq!(
            normalize_mpris_bus_name("org.mpris.MediaPlayer2.chromium.instance4821"),
            "chromium"
        );
        assert_eq!(
            normalize_mpris_bus_name("org.mpris.MediaPlayer2.firefox.instance_1_99"),
            "firefox"
        );
        assert_eq!(
            normalize_mpris_bus_name("org.mpris.MediaPlayer2.deezer-desktop"),
            "deezer-desktop"
        );
        assert_eq!(
            normalize_mpris_bus_name("org.mpris.MediaPlayer2.vlc.instance42"),
            "vlc"
        );
    }

    #[test]
    fn matches_players_by_desktop_entry_bus_pid_and_pwa_title() {
        let deezer = sample_app("deezer-desktop", "Deezer", Some("deezer-desktop"), Some("Deezer"));
        let p_deezer = sample_player(
            "org.mpris.MediaPlayer2.chromium.instance999",
            None,
            PlaybackStatus::Paused,
        );
        // Sin DesktopEntry pero con PID coincidente -> debe emparejar por PID solo si es dedicado,
        // probemos con bus deezer-desktop sin DesktopEntry y con PID:
        let mut p_deezer_pid = sample_player(
            "org.mpris.MediaPlayer2.electron.instance55",
            None,
            PlaybackStatus::Paused,
        );
        p_deezer_pid.pid = Some(7777);
        let players = vec![p_deezer, p_deezer_pid];
        let matched = match_mpris_player(&players, &deezer, &[7777], &["Deezer".to_string()])
            .expect("debe emparejar Deezer por PID");
        assert_eq!(matched.bus_name, "org.mpris.MediaPlayer2.electron.instance55");

        // Emparejamiento por DesktopEntry / alias de Elisa
        let elisa = sample_app("org.kde.elisa", "Elisa", Some("elisa"), None);
        let p_elisa = sample_player("org.mpris.MediaPlayer2.elisa", Some("org.kde.elisa"), PlaybackStatus::Paused);
        assert_eq!(
            match_mpris_player(&[p_elisa], &elisa, &[], &[]).map(|p| p.bus_name.as_str()),
            Some("org.mpris.MediaPlayer2.elisa")
        );

        // PWA YouTube Music emparejada por PID + título cuando está en Playing
        let ytm = sample_app(
            "brave-cinhimbnkkaeohfgghhklpknlkffjgod-Default",
            "YouTube Music",
            Some("brave-browser"),
            None,
        );
        let mut p_ytm = sample_player(
            "org.mpris.MediaPlayer2.chromium.instance3333",
            Some("brave-browser"),
            PlaybackStatus::Playing,
        );
        p_ytm.pid = Some(3333);
        p_ytm.art_url = Some("https://lh3.googleusercontent.com/cover".to_string());
        let ytm_players = [p_ytm];
        let matched_ytm = match_mpris_player(
            &ytm_players,
            &ytm,
            &[3333],
            &["Bohemian Rhapsody - YouTube Music".to_string()],
        );
        assert!(matched_ytm.is_some());
    }

    #[test]
    fn formats_times_interpolates_position_and_calculates_seek() {
        assert_eq!(format_duration_us(0), "0:00");
        assert_eq!(format_duration_us(65_000_000), "1:05");
        assert_eq!(format_duration_us(3_661_000_000), "1:01:01");
        assert_eq!(format_remaining_us(84_000_000, 225_000_000), "-2:21");

        let base = Instant::now();
        let mut p = sample_player("org.mpris.MediaPlayer2.vlc", Some("vlc"), PlaybackStatus::Playing);
        p.position_us = 10_000_000;
        p.length_us = 60_000_000;
        p.position_updated_at = base;
        p.rate = 1.0;

        let later = base + Duration::from_secs(5);
        assert_eq!(p.estimated_position_us(later), 15_000_000);

        let way_later = base + Duration::from_secs(500);
        assert_eq!(p.estimated_position_us(way_later), 60_000_000);

        p.status = PlaybackStatus::Paused;
        assert_eq!(p.estimated_position_us(later), 10_000_000);

        let bar = [100.0, 50.0, 200.0, 4.0];
        assert_eq!(seek_position_from_x(bar, 100.0, 200_000_000, true), Some(0));
        assert_eq!(
            seek_position_from_x(bar, 200.0, 200_000_000, true),
            Some(100_000_000)
        );
        assert_eq!(
            seek_position_from_x(bar, 350.0, 200_000_000, true),
            Some(200_000_000)
        );
        assert_eq!(seek_position_from_x(bar, 200.0, 200_000_000, false), None);
        assert_eq!(seek_position_from_x(bar, 200.0, 0, true), None);
    }

    #[test]
    fn layout_positions_and_hit_tests_controls_and_seek_bar() {
        let bottom = MediaPreviewLayout::compute(
            600.0,
            [400.0, 900.0, 400.0, 64.0],
            (1280, 1000),
            DockPosition::Bottom,
            true,
            true,
            true,
        );
        assert!(bottom.box_rect[1] + bottom.box_rect[3] <= 900.0);
        assert!(bottom.shuffle_rect.is_some());
        assert!(bottom.loop_rect.is_some());
        assert!(bottom.progress_bar_rect.is_some());

        let center = |r: [f32; 4]| (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);

        let (px, py) = center(bottom.play_pause_rect);
        assert_eq!(bottom.hit_test(px, py), Some(MediaPreviewHit::PlayPause));

        let (bx, by) = center(bottom.prev_rect);
        assert_eq!(bottom.hit_test(bx, by), Some(MediaPreviewHit::Previous));

        let (nx, ny) = center(bottom.next_rect);
        assert_eq!(bottom.hit_test(nx, ny), Some(MediaPreviewHit::Next));

        let (sx, sy) = center(bottom.shuffle_rect.expect("shuffle"));
        assert_eq!(bottom.hit_test(sx, sy), Some(MediaPreviewHit::Shuffle));

        let (lx, ly) = center(bottom.loop_rect.expect("loop"));
        assert_eq!(bottom.hit_test(lx, ly), Some(MediaPreviewHit::Loop));

        let bar = bottom.progress_bar_rect.expect("bar");
        let mid_bar = center(bar);
        match bottom.hit_test(mid_bar.0, mid_bar.1) {
            Some(MediaPreviewHit::SeekBar(frac)) => assert!((frac - 0.5).abs() < 0.01),
            other => panic!("esperado SeekBar(0.5), obtenido {other:?}"),
        }

        // Fuera de la tarjeta -> None
        assert_eq!(bottom.hit_test(0.0, 0.0), None);
        assert!(!bottom.contains(0.0, 0.0));

        // Sin shuffle/loop/progreso -> opcionales ausentes y caja más compacta
        let compact = MediaPreviewLayout::compute(
            600.0,
            [400.0, 900.0, 400.0, 64.0],
            (1280, 1000),
            DockPosition::Bottom,
            false,
            false,
            false,
        );
        assert!(compact.shuffle_rect.is_none());
        assert!(compact.loop_rect.is_none());
        assert!(compact.progress_bar_rect.is_none());
        assert!(compact.box_rect[3] < bottom.box_rect[3]);

        // Posiciones Top, Left, Right
        let top = MediaPreviewLayout::compute(
            600.0,
            [400.0, 12.0, 400.0, 64.0],
            (1280, 1000),
            DockPosition::Top,
            true,
            false,
            false,
        );
        assert!(top.box_rect[1] >= 12.0 + 64.0);

        let left = MediaPreviewLayout::compute(
            500.0,
            [12.0, 300.0, 64.0, 400.0],
            (1280, 1000),
            DockPosition::Left,
            true,
            false,
            false,
        );
        assert!(left.box_rect[0] >= 12.0 + 64.0);

        let right = MediaPreviewLayout::compute(
            500.0,
            [1200.0, 300.0, 64.0, 400.0],
            (1280, 1000),
            DockPosition::Right,
            true,
            false,
            false,
        );
        assert!(right.box_rect[0] + right.box_rect[2] <= 1200.0);
    }
}
