//! Local operator interface. Secrets are emitted once and never accepted in
//! process arguments. Run with the same private config and database volume.
use media_hub_library::{Library, RemotePermission};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io::Read, path::Path};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    List,
    CreateAgent {
        label: String,
    },
    RotateAgent {
        agent: String,
    },
    RevokeAgent {
        agent: String,
    },
    RevokeDevice {
        device: String,
    },
    Grant {
        agent: String,
        device: String,
        profile: i64,
        play: bool,
        control: bool,
    },
    RemoveGrant {
        agent: String,
        device: String,
        profile: i64,
    },
}
fn id(value: &str) -> Result<(), String> {
    crate::config::valid_id(value)
        .then_some(())
        .ok_or_else(|| "Invalid remote identifier".into())
}
pub(crate) fn run(path: &Path) -> Result<(), String> {
    let config = crate::config::Config::load(path)?;
    if config.database.as_os_str() == ":memory:" {
        return Err("Remote administration requires persistent storage".into());
    }
    let mut input = String::new();
    std::io::stdin()
        .take(4097)
        .read_to_string(&mut input)
        .map_err(|_| "Cannot read remote operation")?;
    if input.len() > 4096 {
        return Err("Remote operation too large".into());
    }
    let operation: Operation =
        serde_json::from_str(&input).map_err(|_| "Invalid remote operation")?;
    let db = Library::open(config.database).map_err(|_| "Cannot open library")?;
    db.enable_server_wal()
        .map_err(|_| "Cannot initialize library")?;
    let storage = |_: rusqlite::Error| "Remote administration storage error".to_string();
    let changed = |ok: bool| {
        if ok {
            Ok(json!({"ok":true}))
        } else {
            Err("Remote operation rejected".to_string())
        }
    };
    let result: Value = match operation {
        Operation::List => json!({
            "devices":db.remote_devices().map_err(storage)?.into_iter().map(|d|json!({"client_id":d.id,
                "name":d.label,"base_profile":d.base_profile,"last_profile":d.last_profile,"last_seen":d.last_seen})).collect::<Vec<_>>(),
            "agents":db.remote_agent_labels().map_err(storage)?.into_iter().map(|(id,label)|json!({"agent_id":id,"label":label})).collect::<Vec<_>>()
        }),
        Operation::CreateAgent { label } => {
            if label.trim().is_empty() || label.len() > 128 || label.chars().any(char::is_control) {
                return Err("Invalid agent label".into());
            }
            let agent = super::identity::secret()?;
            let token = super::identity::secret()?;
            let digest =
                super::identity::digest("agent", &token).ok_or("Invalid generated credential")?;
            if !db
                .insert_remote_agent(&agent, label.trim(), &digest)
                .map_err(storage)?
            {
                return Err("Agent limit reached".into());
            }
            json!({"agent_id":agent,"token":token})
        }
        Operation::RotateAgent { agent } => {
            id(&agent)?;
            let token = super::identity::secret()?;
            let digest =
                super::identity::digest("agent", &token).ok_or("Invalid generated credential")?;
            if !db.rotate_remote_agent(&agent, &digest).map_err(storage)? {
                return Err("Unknown agent".into());
            }
            json!({"agent_id":agent,"token":token})
        }
        Operation::RevokeAgent { agent } => {
            id(&agent)?;
            changed(db.revoke_remote_agent(&agent).map_err(storage)?)?
        }
        Operation::RevokeDevice { device } => {
            id(&device)?;
            changed(db.revoke_remote_device(&device).map_err(storage)?)?
        }
        Operation::Grant {
            agent,
            device,
            profile,
            play,
            control,
        } => {
            id(&agent)?;
            id(&device)?;
            changed(
                db.set_remote_permission(
                    &agent,
                    &device,
                    profile,
                    RemotePermission { play, control },
                )
                .map_err(storage)?,
            )?
        }
        Operation::RemoveGrant {
            agent,
            device,
            profile,
        } => {
            id(&agent)?;
            id(&device)?;
            changed(
                db.remove_remote_permission(&agent, &device, profile)
                    .map_err(storage)?,
            )?
        }
    };
    println!("{result}");
    Ok(())
}
