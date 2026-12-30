use std::thread;

use calloop::channel::Sender;
use dock_wayland::SystemEvent;
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::message::Type as MessageType;
use zbus::MatchRule;

const ACTIVITY_MANAGER_SERVICE: &str = "org.kde.ActivityManager";
const ACTIVITY_MANAGER_PATH: &str = "/ActivityManager/Activities";
const ACTIVITY_MANAGER_INTERFACE: &str = "org.kde.ActivityManager.Activities";

/// Inicia un hilo en segundo plano orientado a eventos que monitoriza la Actividad actual
/// de KDE Plasma mediante `org.kde.ActivityManager.Activities` (0 % CPU en reposo).
pub fn spawn_activity_monitor(tx: Sender<SystemEvent>) {
    thread::spawn(move || {
        if let Err(err) = run_activity_listener(tx) {
            tracing::warn!("Monitor de Actividades KDE Plasma (D-Bus) detenido: {err}");
        }
    });
}

fn run_activity_listener(tx: Sender<SystemEvent>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::session()?;

    // Suscribirse antes de consultar CurrentActivity evita perder cambios durante el arranque.
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .path(ACTIVITY_MANAGER_PATH)?
        .interface(ACTIVITY_MANAGER_INTERFACE)?
        .member("CurrentActivityChanged")?
        .build();
    let iter = MessageIterator::for_match_rule(rule, &conn, None)?;

    let proxy = Proxy::new(
        &conn,
        ACTIVITY_MANAGER_SERVICE,
        ACTIVITY_MANAGER_PATH,
        ACTIVITY_MANAGER_INTERFACE,
    )?;

    let initial = match proxy.call::<_, _, String>("CurrentActivity", &()) {
        Ok(raw) => normalize_activity_id(&raw),
        Err(err) => {
            tracing::info!(
                "org.kde.ActivityManager no disponible ({err}); el filtrado por actividad quedará inactivo"
            );
            return Ok(());
        }
    };

    let mut last_activity = initial.clone();
    if let Some(ref id) = initial {
        tracing::info!(activity = %id, "Monitor de Actividades KDE Plasma (D-Bus) activo");
        if tx
            .send(SystemEvent::CurrentActivityChanged(Some(id.clone())))
            .is_err()
        {
            return Ok(());
        }
    } else {
        tracing::info!("Monitor de Actividades KDE Plasma (D-Bus) activo (sin actividad inicial)");
    }

    for msg_res in iter {
        let Ok(msg) = msg_res else {
            continue;
        };
        let Ok(raw_id) = msg.body().deserialize::<String>() else {
            continue;
        };

        let next_activity = normalize_activity_id(&raw_id);
        if next_activity != last_activity {
            tracing::debug!(
                activity = ?next_activity,
                "Cambio de Actividad KDE Plasma detectado"
            );
            last_activity = next_activity.clone();
            if tx
                .send(SystemEvent::CurrentActivityChanged(next_activity))
                .is_err()
            {
                break;
            }
        }
    }

    Ok(())
}

fn normalize_activity_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_activity_id_trims_and_rejects_empty() {
        assert_eq!(
            normalize_activity_id(" 123e4567-e89b-12d3-a456-426614174000 \n"),
            Some("123e4567-e89b-12d3-a456-426614174000".to_string())
        );
        assert_eq!(normalize_activity_id(""), None);
        assert_eq!(normalize_activity_id("   \t\n "), None);
    }
}
