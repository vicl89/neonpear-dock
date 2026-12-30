use std::collections::HashMap;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use calloop::channel::Sender;
use dock_core::media::{LoopStatus, MprisCommand, MprisPlayerState, PlaybackStatus};
use dock_wayland::SystemEvent;
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::message::Type as MessageType;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const DBUS_SERVICE: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const DBUS_INTERFACE: &str = "org.freedesktop.DBus";
const PROPS_INTERFACE: &str = "org.freedesktop.DBus.Properties";

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const MPRIS_ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const MPRIS_PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

/// Inicia el monitor D-Bus MPRIS2 orientado a eventos (0 % CPU en reposo) y el hilo
/// ejecutor de comandos de control multimedia. Devuelve el canal para enviar comandos
/// desde `dock-wayland` sin bloquear la interfaz.
pub fn spawn_mpris_monitor(tx: Sender<SystemEvent>) -> mpsc::Sender<MprisCommand> {
    let (cmd_tx, cmd_rx) = mpsc::channel::<MprisCommand>();

    let watch_tx = tx.clone();
    let _ = thread::Builder::new()
        .name("neonpear-mpris-watch".into())
        .spawn(move || {
            if let Err(err) = run_mpris_watcher(watch_tx) {
                tracing::warn!("Monitor MPRIS2 (D-Bus) detenido: {err}");
            }
        });

    let _ = thread::Builder::new()
        .name("neonpear-mpris-cmd".into())
        .spawn(move || {
            run_mpris_command_worker(cmd_rx, tx);
        });

    cmd_tx
}

fn run_mpris_watcher(tx: Sender<SystemEvent>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::session()?;
    let dbus = Proxy::new(&conn, DBUS_SERVICE, DBUS_PATH, DBUS_INTERFACE)?;

    // Suscribirse primero para no perder cambios durante el escaneo inicial.
    for rule in [
        "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'",
        "type='signal',path='/org/mpris/MediaPlayer2',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged'",
        "type='signal',path='/org/mpris/MediaPlayer2',interface='org.mpris.MediaPlayer2.Player',member='Seeked'",
    ] {
        dbus.call::<_, _, ()>("AddMatch", &(rule,))?;
    }

    let iter = MessageIterator::from(&conn);

    let mut players: HashMap<String, MprisPlayerState> = HashMap::new();
    let mut bus_to_owner: HashMap<String, String> = HashMap::new();

    // Descubrimiento inicial de reproductores MPRIS2 ya activos.
    if let Ok(names) = dbus.call::<_, _, Vec<String>>("ListNames", &()) {
        for bus_name in names
            .into_iter()
            .filter(|n| n.starts_with(MPRIS_PREFIX))
        {
            if let Ok(owner) = dbus.call::<_, _, String>("GetNameOwner", &(bus_name.as_str(),)) {
                if !owner.is_empty() {
                    bus_to_owner.insert(bus_name.clone(), owner);
                    if let Some(state) = introspect_player(&conn, &dbus, &bus_name) {
                        players.insert(bus_name, state.clone());
                        if tx.send(SystemEvent::MprisPlayerUpdated(state)).is_err() {
                            return Ok(());
                        }
                    }
                }
            }
        }
    }

    tracing::info!(
        initial_players = players.len(),
        "Monitor MPRIS2 (D-Bus) activo"
    );

    for msg_res in iter {
        let Ok(msg) = msg_res else {
            continue;
        };
        if msg.message_type() != MessageType::Signal {
            continue;
        }
        let header = msg.header();
        let Some(iface) = header.interface().map(|i| i.as_str()) else {
            continue;
        };
        let Some(member) = header.member().map(|m| m.as_str()) else {
            continue;
        };

        match (iface, member) {
            (DBUS_INTERFACE, "NameOwnerChanged") => {
                let Ok((name, _old_owner, new_owner)) =
                    msg.body().deserialize::<(String, String, String)>()
                else {
                    continue;
                };
                if !name.starts_with(MPRIS_PREFIX) {
                    continue;
                }
                if new_owner.is_empty() {
                    bus_to_owner.remove(&name);
                    if players.remove(&name).is_some() {
                        tracing::debug!(bus = %name, "Reproductor MPRIS2 desconectado");
                        if tx.send(SystemEvent::MprisPlayerRemoved(name)).is_err() {
                            break;
                        }
                    }
                } else {
                    bus_to_owner.insert(name.clone(), new_owner);
                    if let Some(state) = introspect_player(&conn, &dbus, &name) {
                        tracing::debug!(
                            bus = %name,
                            identity = %state.identity,
                            desktop = ?state.desktop_entry,
                            status = ?state.status,
                            "Reproductor MPRIS2 registrado"
                        );
                        players.insert(name, state.clone());
                        if tx.send(SystemEvent::MprisPlayerUpdated(state)).is_err() {
                            break;
                        }
                    }
                }
            }
            (PROPS_INTERFACE, "PropertiesChanged") => {
                let Some(sender) = header.sender().map(|s| s.as_str().to_string()) else {
                    continue;
                };
                let matching_buses: Vec<String> = bus_to_owner
                    .iter()
                    .filter(|(_, owner)| *owner == &sender)
                    .map(|(bus, _)| bus.clone())
                    .collect();
                if matching_buses.is_empty() {
                    continue;
                }
                let Ok((changed_iface, changed_props, invalidated_props)) = msg
                    .body()
                    .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                else {
                    continue;
                };
                if changed_iface != MPRIS_ROOT_IFACE && changed_iface != MPRIS_PLAYER_IFACE {
                    continue;
                }

                for bus in matching_buses {
                    let Some(state) = players.get_mut(&bus) else {
                        continue;
                    };
                    let mut changed = false;
                    let mut needs_position_refresh = false;

                    if changed_iface == MPRIS_ROOT_IFACE {
                        changed |= apply_root_properties(state, &changed_props);
                    } else if changed_iface == MPRIS_PLAYER_IFACE {
                        let (props_changed, pos_dirty) =
                            apply_player_properties(state, &changed_props, Instant::now());
                        changed |= props_changed;
                        needs_position_refresh |= pos_dirty;

                        if invalidated_props
                            .iter()
                            .any(|k| k == "Metadata" || k == "PlaybackStatus")
                        {
                            if let Ok(all) = get_all_properties(&conn, &bus, MPRIS_PLAYER_IFACE) {
                                let (c2, p2) = apply_player_properties(state, &all, Instant::now());
                                changed |= c2;
                                needs_position_refresh |= p2;
                            }
                        }
                    }

                    if needs_position_refresh {
                        if let Some(pos) = query_position_us(&conn, &bus) {
                            state.position_us = pos;
                            state.position_updated_at = Instant::now();
                            changed = true;
                        }
                    }

                    if changed
                        && tx
                            .send(SystemEvent::MprisPlayerUpdated(state.clone()))
                            .is_err()
                    {
                        return Ok(());
                    }
                }
            }
            (MPRIS_PLAYER_IFACE, "Seeked") => {
                let Some(sender) = header.sender().map(|s| s.as_str().to_string()) else {
                    continue;
                };
                let Ok(position_us) = msg.body().deserialize::<i64>() else {
                    continue;
                };
                let now = Instant::now();
                let matching_buses: Vec<String> = bus_to_owner
                    .iter()
                    .filter(|(_, owner)| *owner == &sender)
                    .map(|(bus, _)| bus.clone())
                    .collect();
                for bus in matching_buses {
                    if let Some(state) = players.get_mut(&bus) {
                        state.position_us = position_us.max(0);
                        state.position_updated_at = now;
                        if tx
                            .send(SystemEvent::MprisPositionSynced {
                                bus_name: bus,
                                position_us: state.position_us,
                                captured_at: now,
                            })
                            .is_err()
                        {
                            return Ok(());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    Ok(())
}

fn run_mpris_command_worker(rx: mpsc::Receiver<MprisCommand>, tx: Sender<SystemEvent>) {
    let mut conn: Option<Connection> = None;

    while let Ok(cmd) = rx.recv() {
        if conn.is_none() {
            match Connection::session() {
                Ok(c) => conn = Some(c),
                Err(err) => {
                    tracing::warn!("No se pudo abrir sesión D-Bus para comandos MPRIS2: {err}");
                    continue;
                }
            }
        }
        let Some(ref c) = conn else {
            continue;
        };

        let result = match cmd {
            MprisCommand::PlayPause { bus_name } => call_player_method(c, &bus_name, "PlayPause"),
            MprisCommand::Previous { bus_name } => call_player_method(c, &bus_name, "Previous"),
            MprisCommand::Next { bus_name } => call_player_method(c, &bus_name, "Next"),
            MprisCommand::SetPosition {
                bus_name,
                track_id,
                target_us,
                current_us,
            } => execute_seek(c, &bus_name, track_id.as_deref(), target_us, current_us),
            MprisCommand::SetShuffle { bus_name, enabled } => {
                set_player_property(c, &bus_name, "Shuffle", Value::Bool(enabled))
            }
            MprisCommand::SetLoopStatus { bus_name, status } => {
                set_player_property(c, &bus_name, "LoopStatus", Value::from(status.as_dbus_str()))
            }
            MprisCommand::RefreshPosition { bus_name } => {
                if let Some(pos) = query_position_us(c, &bus_name) {
                    let _ = tx.send(SystemEvent::MprisPositionSynced {
                        bus_name,
                        position_us: pos,
                        captured_at: Instant::now(),
                    });
                }
                Ok(())
            }
        };

        if let Err(err) = result {
            tracing::debug!("Comando MPRIS2 rechazado o fallido: {err}");
        }
    }
}

fn call_player_method(conn: &Connection, bus_name: &str, method: &str) -> zbus::Result<()> {
    let proxy = Proxy::new(conn, bus_name, MPRIS_PATH, MPRIS_PLAYER_IFACE)?;
    proxy.call::<_, _, ()>(method, &())
}

fn set_player_property(
    conn: &Connection,
    bus_name: &str,
    prop: &str,
    value: Value<'_>,
) -> zbus::Result<()> {
    let proxy = Proxy::new(conn, bus_name, MPRIS_PATH, PROPS_INTERFACE)?;
    proxy.call::<_, _, ()>("Set", &(MPRIS_PLAYER_IFACE, prop, value))
}

fn execute_seek(
    conn: &Connection,
    bus_name: &str,
    track_id: Option<&str>,
    target_us: i64,
    current_us: i64,
) -> zbus::Result<()> {
    let proxy = Proxy::new(conn, bus_name, MPRIS_PATH, MPRIS_PLAYER_IFACE)?;
    let clamped_target = target_us.max(0);
    if let Some(tid) = track_id {
        if let Ok(obj_path) = ObjectPath::try_from(tid) {
            if proxy
                .call::<_, _, ()>("SetPosition", &(obj_path, clamped_target))
                .is_ok()
            {
                return Ok(());
            }
        }
    }
    let delta = clamped_target.saturating_sub(current_us.max(0));
    proxy.call::<_, _, ()>("Seek", &(delta,))
}

fn introspect_player(
    conn: &Connection,
    dbus: &Proxy<'_>,
    bus_name: &str,
) -> Option<MprisPlayerState> {
    let mut state = MprisPlayerState::new(bus_name.to_string());

    if let Ok(pid) = dbus.call::<_, _, u32>("GetConnectionUnixProcessID", &(bus_name,)) {
        if pid > 0 {
            state.pid = Some(pid);
            state.ppid = read_parent_pid(pid);
        }
    }

    if let Ok(root_props) = get_all_properties(conn, bus_name, MPRIS_ROOT_IFACE) {
        apply_root_properties(&mut state, &root_props);
    }

    let player_props = get_all_properties(conn, bus_name, MPRIS_PLAYER_IFACE).ok()?;
    let now = Instant::now();
    apply_player_properties(&mut state, &player_props, now);

    if let Some(pos) = query_position_us(conn, bus_name) {
        state.position_us = pos;
        state.position_updated_at = Instant::now();
    }

    Some(state)
}

fn get_all_properties(
    conn: &Connection,
    bus_name: &str,
    interface: &str,
) -> zbus::Result<HashMap<String, OwnedValue>> {
    let proxy = Proxy::new(conn, bus_name, MPRIS_PATH, PROPS_INTERFACE)?;
    proxy.call("GetAll", &(interface,))
}

fn query_position_us(conn: &Connection, bus_name: &str) -> Option<i64> {
    let proxy = Proxy::new(conn, bus_name, MPRIS_PATH, PROPS_INTERFACE).ok()?;
    let val: OwnedValue = proxy
        .call("Get", &(MPRIS_PLAYER_IFACE, "Position"))
        .ok()?;
    extract_i64(&val).map(|v| v.max(0))
}

fn read_parent_pid(pid: u32) -> Option<u32> {
    let content = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_ppid_from_proc_status(&content)
}

fn parse_ppid_from_proc_status(status_text: &str) -> Option<u32> {
    for line in status_text.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            let ppid = rest.trim().parse::<u32>().ok()?;
            return (ppid > 1).then_some(ppid);
        }
    }
    None
}

fn apply_root_properties(
    state: &mut MprisPlayerState,
    props: &HashMap<String, OwnedValue>,
) -> bool {
    let mut changed = false;
    if let Some(val) = props.get("DesktopEntry") {
        let next = extract_string(val).filter(|s| !s.trim().is_empty());
        if state.desktop_entry != next {
            state.desktop_entry = next;
            changed = true;
        }
    }
    if let Some(val) = props.get("Identity") {
        if let Some(id) = extract_string(val) {
            if state.identity != id {
                state.identity = id;
                changed = true;
            }
        }
    }
    changed
}

/// Aplica propiedades de `org.mpris.MediaPlayer2.Player` sin sobrescribir campos ausentes.
/// Devuelve `(estado_cambio, necesita_consultar_position)`.
fn apply_player_properties(
    state: &mut MprisPlayerState,
    props: &HashMap<String, OwnedValue>,
    now: Instant,
) -> (bool, bool) {
    let mut changed = false;
    let mut needs_position = false;
    let mut position_was_provided = false;

    if let Some(val) = props.get("PlaybackStatus") {
        if let Some(raw) = extract_string(val) {
            let next = PlaybackStatus::parse(&raw);
            if state.status != next {
                // Antes de cambiar de estado, congelar estimación actual si pasa de Playing a Paused.
                if state.status == PlaybackStatus::Playing && next != PlaybackStatus::Playing {
                    state.position_us = state.estimated_position_us(now);
                    state.position_updated_at = now;
                }
                state.status = next;
                changed = true;
                needs_position = true;
            }
        }
    }

    if let Some(val) = props.get("Metadata") {
        if let Ok(meta) = HashMap::<String, OwnedValue>::try_from(val.clone()) {
            let prev_track_id = state.track_id.clone();
            let prev_title = state.title.clone();
            let prev_art = state.art_url.clone();
            let prev_len = state.length_us;
            let prev_artists = state.artists.clone();
            let prev_album = state.album.clone();

            state.title = meta
                .get("xesam:title")
                .and_then(extract_string)
                .unwrap_or_default();
            state.artists = meta
                .get("xesam:artist")
                .map(extract_string_list)
                .unwrap_or_default();
            state.album = meta
                .get("xesam:album")
                .and_then(extract_string)
                .unwrap_or_default();
            state.art_url = meta
                .get("mpris:artUrl")
                .and_then(extract_string)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            state.track_url = meta
                .get("xesam:url")
                .and_then(extract_string)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            state.track_id = meta.get("mpris:trackid").and_then(extract_track_id);
            state.length_us = meta
                .get("mpris:length")
                .and_then(extract_i64)
                .map_or(0, |v| v.max(0));

            let track_changed = state.track_id != prev_track_id || state.title != prev_title;
            if track_changed {
                state.position_us = 0;
                state.position_updated_at = now;
                needs_position = true;
            }

            if track_changed
                || state.art_url != prev_art
                || state.length_us != prev_len
                || state.artists != prev_artists
                || state.album != prev_album
            {
                changed = true;
            }
        }
    }

    if let Some(val) = props.get("Position") {
        if let Some(pos) = extract_i64(val) {
            state.position_us = pos.max(0);
            state.position_updated_at = now;
            position_was_provided = true;
            changed = true;
        }
    }

    if let Some(val) = props.get("Rate") {
        if let Some(rate) = extract_f64(val) {
            if rate.is_finite() && rate > 0.0 && (state.rate - rate).abs() > 1e-4 {
                state.position_us = state.estimated_position_us(now);
                state.position_updated_at = now;
                state.rate = rate;
                changed = true;
            }
        }
    }

    if let Some(v) = props.get("CanGoPrevious").and_then(extract_bool) {
        if state.can_go_previous != v {
            state.can_go_previous = v;
            changed = true;
        }
    }
    if let Some(v) = props.get("CanGoNext").and_then(extract_bool) {
        if state.can_go_next != v {
            state.can_go_next = v;
            changed = true;
        }
    }
    if let Some(v) = props.get("CanPlay").and_then(extract_bool) {
        if state.can_play != v {
            state.can_play = v;
            changed = true;
        }
    }
    if let Some(v) = props.get("CanPause").and_then(extract_bool) {
        if state.can_pause != v {
            state.can_pause = v;
            changed = true;
        }
    }
    if let Some(v) = props.get("CanSeek").and_then(extract_bool) {
        if state.can_seek != v {
            state.can_seek = v;
            changed = true;
        }
    }
    if let Some(v) = props.get("Shuffle").and_then(extract_bool) {
        if state.shuffle != Some(v) {
            state.shuffle = Some(v);
            changed = true;
        }
    }
    if let Some(raw) = props.get("LoopStatus").and_then(extract_string) {
        let parsed = LoopStatus::parse(&raw);
        if parsed.is_some() && state.loop_status != parsed {
            state.loop_status = parsed;
            changed = true;
        }
    }

    (changed, needs_position && !position_was_provided)
}

fn extract_bool(val: &OwnedValue) -> Option<bool> {
    bool::try_from(val).ok()
}

fn extract_string(val: &OwnedValue) -> Option<String> {
    String::try_from(val.clone()).ok()
}

fn extract_track_id(val: &OwnedValue) -> Option<String> {
    if let Ok(path) = OwnedObjectPath::try_from(val.clone()) {
        return Some(path.as_str().to_string());
    }
    extract_string(val).filter(|s| !s.trim().is_empty())
}

fn extract_string_list(val: &OwnedValue) -> Vec<String> {
    if let Ok(list) = Vec::<String>::try_from(val.clone()) {
        return list;
    }
    if let Some(single) = extract_string(val) {
        if !single.trim().is_empty() {
            return vec![single];
        }
    }
    Vec::new()
}

fn extract_i64(val: &OwnedValue) -> Option<i64> {
    if let Ok(v) = i64::try_from(val) {
        return Some(v);
    }
    if let Ok(v) = u64::try_from(val) {
        return Some(v.min(i64::MAX as u64) as i64);
    }
    if let Ok(v) = i32::try_from(val) {
        return Some(i64::from(v));
    }
    if let Ok(v) = u32::try_from(val) {
        return Some(i64::from(v));
    }
    if let Ok(v) = f64::try_from(val) {
        if v.is_finite() {
            return Some(v.round() as i64);
        }
    }
    None
}

fn extract_f64(val: &OwnedValue) -> Option<f64> {
    if let Ok(v) = f64::try_from(val) {
        return Some(v);
    }
    if let Ok(v) = i64::try_from(val) {
        return Some(v as f64);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(v: Value<'_>) -> OwnedValue {
        OwnedValue::try_from(v).expect("valor zvariant válido")
    }

    #[test]
    fn parses_metadata_and_partial_player_property_patches() {
        let mut state = MprisPlayerState::new("org.mpris.MediaPlayer2.spotify".to_string());
        let now = Instant::now();

        let mut meta: HashMap<String, OwnedValue> = HashMap::new();
        meta.insert("xesam:title".to_string(), owned(Value::from("Time")));
        meta.insert(
            "xesam:artist".to_string(),
            owned(Value::from(vec!["Pink Floyd".to_string()])),
        );
        meta.insert(
            "xesam:album".to_string(),
            owned(Value::from("The Dark Side of the Moon")),
        );
        meta.insert(
            "mpris:artUrl".to_string(),
            owned(Value::from("https://i.scdn.co/image/abc123")),
        );
        meta.insert("mpris:length".to_string(), owned(Value::U64(413_000_000)));
        meta.insert(
            "mpris:trackid".to_string(),
            owned(Value::from(
                ObjectPath::try_from("/com/spotify/track/1").expect("path válido"),
            )),
        );

        let mut props = HashMap::new();
        props.insert("PlaybackStatus".to_string(), owned(Value::from("Playing")));
        props.insert("Metadata".to_string(), OwnedValue::from(meta));
        props.insert("CanGoPrevious".to_string(), owned(Value::Bool(true)));
        props.insert("CanGoNext".to_string(), owned(Value::Bool(true)));
        props.insert("CanPlay".to_string(), owned(Value::Bool(true)));
        props.insert("CanPause".to_string(), owned(Value::Bool(true)));
        props.insert("CanSeek".to_string(), owned(Value::Bool(true)));
        props.insert("Shuffle".to_string(), owned(Value::Bool(true)));
        props.insert("LoopStatus".to_string(), owned(Value::from("Playlist")));

        let (changed, needs_pos) = apply_player_properties(&mut state, &props, now);
        assert!(changed);
        assert!(needs_pos);
        assert_eq!(state.status, PlaybackStatus::Playing);
        assert_eq!(state.title, "Time");
        assert_eq!(state.artist_line(), "Pink Floyd");
        assert_eq!(state.album, "The Dark Side of the Moon");
        assert_eq!(
            state.art_url.as_deref(),
            Some("https://i.scdn.co/image/abc123")
        );
        assert_eq!(state.length_us, 413_000_000);
        assert_eq!(state.track_id.as_deref(), Some("/com/spotify/track/1"));
        assert_eq!(state.shuffle, Some(true));
        assert_eq!(state.loop_status, Some(LoopStatus::Playlist));

        // Parche parcial solo de Shuffle no debe borrar metadatos ni estado
        let mut partial = HashMap::new();
        partial.insert("Shuffle".to_string(), owned(Value::Bool(false)));
        let (changed2, needs_pos2) = apply_player_properties(&mut state, &partial, now);
        assert!(changed2);
        assert!(!needs_pos2);
        assert_eq!(state.shuffle, Some(false));
        assert_eq!(state.title, "Time");
        assert_eq!(state.status, PlaybackStatus::Playing);
    }

    #[test]
    fn parses_ppid_from_proc_status() {
        let sample = "Name:\tchromium\nPid:\t4210\nPPid:\t4100\n";
        assert_eq!(parse_ppid_from_proc_status(sample), Some(4100));
        assert_eq!(parse_ppid_from_proc_status("PPid:\t1\n"), None);
        assert_eq!(parse_ppid_from_proc_status("Pid:\t10\n"), None);
    }
}
