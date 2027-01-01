//! Recheck the authenticated principal and locked scope on every use,
use super::{
    broker::{Action, Selection, Target},
    identity, lookup,
    transport::{self, Live},
};
/// including dispatch, execution approval and normal playback lease starts.
use crate::state::{Grant, Shared};
use media_hub_library::{RemoteDevice, RemotePermission};
use std::time::{Duration, Instant};

pub(crate) type Result<T> = std::result::Result<T, &'static str>;
#[derive(Clone)]
pub(crate) struct Agent {
    pub id: String,
    pub generation: i64,
}
impl Agent {
    pub fn principal(&self) -> String {
        format!("{}:{}", self.id, self.generation)
    }
    pub fn parse(value: &str) -> Option<Self> {
        let (id, generation) = value.split_once(':')?;
        Some(Self {
            id: id.into(),
            generation: generation.parse().ok()?,
        })
    }
}
pub(crate) async fn authenticate(app: &Shared, token: &str) -> Result<Agent> {
    let rows = app
        .reads
        .run(|db| db.remote_agents())
        .await
        .map_err(|_| "storage_error")?;
    let (id, generation) = identity::agent_match(rows, token).ok_or("unauthorized")?;
    Ok(Agent { id, generation })
}
pub(crate) async fn permission(
    app: &Shared,
    agent: &Agent,
    device: &str,
    profile: i64,
) -> Result<RemotePermission> {
    let (agent, generation, device) = (agent.id.clone(), agent.generation, device.to_owned());
    app.reads
        .run(move |db| {
            if !db.remote_agent_current(&agent, generation)? {
                return Ok::<_, rusqlite::Error>(None);
            }
            db.remote_permission(&agent, &device, profile)
        })
        .await
        .map_err(|_| "storage_error")?
        .ok_or("forbidden")
}
pub(crate) async fn offline_allowed(
    app: &Shared,
    agent: &Agent,
    device: &RemoteDevice,
    profile: i64,
) -> Result<RemotePermission> {
    let p = permission(app, agent, &device.id, profile).await?;
    app.remote_owner_grant(device, profile)
        .await
        .ok_or("forbidden")?;
    Ok(p)
}
pub(crate) async fn scoped(
    app: &Shared,
    agent: &Agent,
    target: &Target,
) -> Result<(Live, RemotePermission)> {
    let l = transport::get_live(app, &target.device).ok_or("device_offline")?;
    if l.target != *target {
        return Err("profile_changed");
    }
    let p = permission(app, agent, &target.device, target.profile).await?;
    if !transport::live_current(app, &l).await {
        return Err("profile_changed");
    }
    Ok((l, p))
}
pub(crate) async fn action_current(
    app: &Shared,
    target: &Target,
    principal: &str,
    action: &Action,
) -> Result<Live> {
    let agent = Agent::parse(principal).ok_or("forbidden")?;
    let (live, p) = scoped(app, &agent, target).await?;
    let name = match action {
        Action::Play { .. } => "play",
        Action::Pause { .. } => "pause",
        Action::Resume { .. } => "resume",
        Action::Stop { .. } => "stop",
        Action::Mute { .. } => "mute",
        Action::Unmute { .. } => "unmute",
        Action::Seek { .. } => "seek",
    };
    if !live.capabilities.iter().any(|c| c == name) {
        return Err("unsupported_action");
    }
    match action {
        Action::Play {
            selection,
            next_series,
        } => {
            if !p.play {
                return Err("forbidden");
            }
            lookup::validate_selection(app, &live, selection, next_series.as_deref()).await?;
        }
        _ => {
            if !p.control {
                return Err("forbidden");
            }
            let (playback, seen) = live.playback.as_ref().ok_or("no_active_player")?;
            if seen.elapsed() > Duration::from_secs(35)
                || matches!(
                    playback.state.as_str(),
                    "idle" | "unavailable" | "error" | "ended"
                )
            {
                return Err("no_active_player");
            }
            let media = playback.media.as_ref().ok_or("no_active_player")?;
            lookup::validate_media(app, &live, media).await?;
            let generation = match action {
                Action::Pause { generation }
                | Action::Resume { generation }
                | Action::Stop { generation }
                | Action::Mute { generation }
                | Action::Unmute { generation }
                | Action::Seek { generation, .. } => *generation,
                _ => unreachable!(),
            };
            if generation != playback.playback_generation {
                return Err("stale_selection");
            }
            if let Action::Seek { position_ms, .. } = action {
                if playback.duration_ms == 0 || *position_ms > playback.duration_ms {
                    return Err("invalid_request");
                }
            }
        }
    }
    Ok(live)
}

/// A remote command's ID is not itself authority. This is called with the
/// TV's normal authenticated grant before and during lease creation.
pub(crate) async fn validate_lease(
    app: &Shared,
    grant: &Grant,
    request: &str,
    kind: &str,
    id: &str,
    season: Option<&str>,
    episode: Option<&str>,
) -> Result<bool> {
    let (principal, target, action) = app
        .remote
        .registry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .broker
        .executing(request, Instant::now())
        .ok_or("stale_selection")?;
    let live = action_current(app, &target, &principal, &action).await?;
    if grant.client != live.grant.client
        || grant.account != live.grant.account
        || grant.profile != live.grant.profile
        || grant.session_key != live.grant.session_key
        || grant.adult_session.is_some()
    {
        return Err("forbidden");
    }
    match action {
        Action::Play {
            selection:
                Selection::Movie {
                    id: expected,
                    beginning,
                },
            ..
        } if kind == "movie" && id == expected && season.is_none() && episode.is_none() => {
            Ok(beginning)
        }
        Action::Play {
            selection:
                Selection::Episode {
                    id: expected,
                    season: s,
                    episode: e,
                    beginning,
                },
            ..
        } if kind == "series"
            && id == expected
            && season == Some(s.as_str())
            && episode == Some(e.as_str()) =>
        {
            Ok(beginning)
        }
        _ => Err("forbidden"),
    }
}
