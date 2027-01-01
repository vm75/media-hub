//! Separate bearer audiences. Callers must never log secrets or digests.
use media_hub_library::RemoteDevice;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub(crate) fn secret() -> Result<String, &'static str> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "entropy_unavailable")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn digest(audience: &str, token: &str) -> Option<[u8; 32]> {
    if !crate::config::valid_token(token) {
        return None;
    }
    let mut h = Sha256::new();
    h.update(b"media-hub-remote-v1\0");
    h.update(audience.as_bytes());
    h.update(b"\0");
    h.update(token.as_bytes());
    Some(h.finalize().into())
}

pub(crate) fn device_match(devices: Vec<RemoteDevice>, token: &str) -> Option<RemoteDevice> {
    let digest = digest("device", token)?;
    let mut found = None;
    for d in devices {
        if bool::from(d.credential_digest.ct_eq(&digest)) {
            found = Some(d);
        }
    }
    found
}

pub(crate) fn agent_match(
    agents: Vec<(String, [u8; 32], i64)>,
    token: &str,
) -> Option<(String, i64)> {
    let digest = digest("agent", token)?;
    let mut found = None;
    for (id, stored, generation) in agents {
        if bool::from(stored.ct_eq(&digest)) {
            found = Some((id, generation));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn different_audiences_and_invalid_tokens() {
        let token = secret().unwrap();
        assert!(crate::config::valid_token(&token));
        let agent = digest("agent", &token).unwrap();
        let device = digest("device", &token).unwrap();
        assert_ne!(agent, device);
        assert!(agent_match(vec![("a".into(), device, 1)], &token).is_none());
        assert_eq!(
            agent_match(vec![("a".into(), agent, 2)], &token),
            Some(("a".into(), 2))
        );
        assert!(digest("agent", "short").is_none());
    }
}
