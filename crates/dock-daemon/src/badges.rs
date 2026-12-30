use std::collections::HashMap;
use std::thread;

use calloop::channel::Sender;
use dock_core::desktop::normalize_id;
use dock_wayland::{LauncherEntryPatch, SystemEvent};
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type as MessageType;
use zbus::zvariant::OwnedValue;
use zbus::MatchRule;

/// Inicia un hilo en segundo plano que escucha señales `com.canonical.Unity.LauncherEntry.Update`.
pub fn spawn_badge_monitor(tx: Sender<SystemEvent>) {
    thread::spawn(move || {
        if let Err(err) = run_badge_listener(tx) {
            tracing::warn!("Monitor de badges D-Bus detenido: {err}");
        }
    });
}

fn run_badge_listener(tx: Sender<SystemEvent>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::session()?;
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .interface("com.canonical.Unity.LauncherEntry")?
        .member("Update")?
        .build();

    let iter = MessageIterator::for_match_rule(rule, &conn, None)?;
    tracing::info!("Monitor de badges y progreso D-Bus (Unity.LauncherEntry) activo");

    for msg_res in iter {
        let Ok(msg) = msg_res else {
            continue;
        };
        let Ok((app_uri, props)) = msg
            .body()
            .deserialize::<(String, HashMap<String, OwnedValue>)>()
        else {
            continue;
        };

        let app_id = parse_launcher_uri(&app_uri);
        if app_id.is_empty() {
            continue;
        }

        let patch = parse_launcher_properties(&props);
        if patch.is_empty() {
            continue;
        }

        tracing::debug!(%app_id, ?patch, "Actualización LauncherEntry D-Bus recibida");
        if tx
            .send(SystemEvent::LauncherEntryUpdate { app_id, patch })
            .is_err()
        {
            break;
        }
    }

    Ok(())
}

fn parse_launcher_uri(uri: &str) -> String {
    let trimmed = uri
        .trim()
        .strip_prefix("application://")
        .unwrap_or(uri.trim());
    let without_ext = trimmed.strip_suffix(".desktop").unwrap_or(trimmed);
    normalize_id(without_ext)
}

fn parse_launcher_properties(props: &HashMap<String, OwnedValue>) -> LauncherEntryPatch {
    LauncherEntryPatch {
        count: props.get("count").and_then(extract_count),
        count_visible: props
            .get("count-visible")
            .and_then(|v| bool::try_from(v).ok()),
        progress: props.get("progress").and_then(extract_progress),
        progress_visible: props
            .get("progress-visible")
            .and_then(|v| bool::try_from(v).ok()),
    }
}

fn extract_count(val: &OwnedValue) -> Option<u64> {
    if let Ok(n) = i64::try_from(val) {
        return Some(n.max(0) as u64);
    }
    if let Ok(n) = u64::try_from(val) {
        return Some(n);
    }
    if let Ok(n) = i32::try_from(val) {
        return Some(n.max(0) as u64);
    }
    if let Ok(n) = u32::try_from(val) {
        return Some(n as u64);
    }
    None
}

fn extract_progress(val: &OwnedValue) -> Option<f64> {
    let raw = if let Ok(v) = f64::try_from(val) {
        v
    } else if let Ok(v) = i64::try_from(val) {
        v as f64
    } else if let Ok(v) = u64::try_from(val) {
        v as f64
    } else if let Ok(v) = i32::try_from(val) {
        f64::from(v)
    } else if let Ok(v) = u32::try_from(val) {
        f64::from(v)
    } else {
        return None;
    };

    raw.is_finite().then(|| raw.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    fn val(v: Value<'_>) -> OwnedValue {
        OwnedValue::try_from(v).expect("valor zvariant válido")
    }

    #[test]
    fn parse_launcher_uri_normalizes_desktop_ids() {
        assert_eq!(
            parse_launcher_uri("application://org.kde.dolphin.desktop"),
            "org.kde.dolphin"
        );
        assert_eq!(parse_launcher_uri("  firefox.desktop "), "firefox");
        assert_eq!(parse_launcher_uri("application://"), "");
    }

    #[test]
    fn parse_launcher_properties_handles_partial_and_combined_signals() {
        let mut only_progress = HashMap::new();
        only_progress.insert("progress".to_string(), val(Value::F64(0.65)));
        only_progress.insert("progress-visible".to_string(), val(Value::Bool(true)));
        let patch = parse_launcher_properties(&only_progress);
        assert_eq!(patch.count, None);
        assert_eq!(patch.count_visible, None);
        assert_eq!(patch.progress, Some(0.65));
        assert_eq!(patch.progress_visible, Some(true));
        assert!(!patch.is_empty());

        let mut only_count = HashMap::new();
        only_count.insert("count".to_string(), val(Value::I64(7)));
        let patch_count = parse_launcher_properties(&only_count);
        assert_eq!(patch_count.count, Some(7));
        assert_eq!(patch_count.count_visible, None);
        assert_eq!(patch_count.progress, None);
        assert_eq!(patch_count.progress_visible, None);

        let mut unrelated = HashMap::new();
        unrelated.insert("urgent".to_string(), val(Value::Bool(true)));
        assert!(parse_launcher_properties(&unrelated).is_empty());
    }

    #[test]
    fn extract_progress_clamps_bounds_and_rejects_non_finite() {
        assert_eq!(extract_progress(&val(Value::F64(-0.4))), Some(0.0));
        assert_eq!(extract_progress(&val(Value::F64(1.8))), Some(1.0));
        assert_eq!(extract_progress(&val(Value::F64(0.25))), Some(0.25));
        assert_eq!(extract_progress(&val(Value::F64(f64::NAN))), None);
        assert_eq!(extract_progress(&val(Value::F64(f64::INFINITY))), None);
        assert_eq!(extract_progress(&val(Value::F64(f64::NEG_INFINITY))), None);
    }
}
