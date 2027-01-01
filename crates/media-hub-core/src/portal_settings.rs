mod accounts;
pub use accounts::{PortalAccounts, SavedPortal};

use media_hub_providers::stalker::{ClientOptions, Config, Device, API_USER_AGENT};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

#[derive(Deserialize, Serialize)]
struct KeyringReference {
    keyring_ref: String,
}

fn lookup_secret(key: &str) -> Result<Vec<u8>, String> {
    let output = Command::new("secret-tool")
        .args([
            "lookup",
            "application",
            "org.iptvplayer.desktop",
            "settings-id",
            key,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "Desktop keyring unavailable".to_owned())?;
    if !output.status.success() {
        return Err("Could not load portal settings from the desktop keyring".into());
    }
    Ok(output.stdout)
}

fn store_secret(key: &str, data: &[u8]) -> bool {
    let Ok(mut child) = Command::new("secret-tool")
        .args([
            "store",
            "--label=IPTV Player portal settings",
            "application",
            "org.iptvplayer.desktop",
            "settings-id",
            key,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let written = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(data).is_ok());
    child.wait().is_ok_and(|status| status.success()) && written
}

fn forget_secret(key: &str) {
    let _ = Command::new("secret-tool")
        .args([
            "clear",
            "application",
            "org.iptvplayer.desktop",
            "settings-id",
            key,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn valid_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && [8, 13, 18, 23].iter().all(|&i| bytes[i] == b'-')
        && bytes
            .iter()
            .enumerate()
            .all(|(i, byte)| [8, 13, 18, 23].contains(&i) || byte.is_ascii_hexdigit())
}

fn new_uuid() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let value = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &value[..8],
        &value[8..12],
        &value[12..16],
        &value[16..20],
        &value[20..]
    ))
}

/// Portal connection settings shared by desktop frontends.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct PortalSettings {
    pub endpoint: String,
    pub mac: String,
    pub serial: String,
    pub device_id: String,
    pub device_id2: String,
    pub signature: String,
    pub prehash: String,
    pub hw_version_2: String,
    pub adid: String,
    pub profile: String,
    /// Stable local profile selection; legacy GTK settings omit this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<i64>,
    pub mag520: bool,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub hw_version: Option<String>,
    #[serde(default)]
    pub image_version: Option<String>,
    #[serde(default)]
    pub portal_version: Option<String>,
    #[serde(default)]
    pub media_user_agent: Option<String>,
    #[serde(default)]
    pub allow_http_media: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_multiple_streams: Option<bool>,
}

impl PortalSettings {
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read(path) {
            Ok(bytes) => {
                if let Ok(reference) = serde_json::from_slice::<KeyringReference>(&bytes) {
                    if !valid_uuid(&reference.keyring_ref) {
                        return Err("Invalid desktop keyring reference".into());
                    }
                    let secret = lookup_secret(&reference.keyring_ref)?;
                    return serde_json::from_slice(&secret)
                        .map(Some)
                        .map_err(|_| "Invalid portal settings in the desktop keyring".into());
                }
                serde_json::from_slice(&bytes)
                    .map(Some)
                    .map_err(|_| "Invalid portal settings file".into())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Persist settings directly as owner-only JSON without consulting the desktop keyring.
    pub fn save_plain(&self, path: &Path) -> Result<(), String> {
        let data = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        write_private_file(path, &data).map_err(|error| error.to_string())
    }

    /// Save settings using the desktop keyring when available. Existing keyring
    /// references are never replaced by plaintext when keyring writes fail.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.save_with_keyring_required(path, false)
    }

    fn save_with_keyring_required(&self, path: &Path, require_keyring: bool) -> Result<(), String> {
        let data = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        let previous = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<KeyringReference>(&bytes).ok())
            .filter(|reference| valid_uuid(&reference.keyring_ref));
        let key = new_uuid().map_err(|error| error.to_string())?;
        if store_secret(&key, &data) {
            let marker = serde_json::to_vec(&KeyringReference {
                keyring_ref: key.clone(),
            })
            .map_err(|error| error.to_string())?;
            if let Err(error) = write_private_file(path, &marker) {
                forget_secret(&key);
                return Err(error.to_string());
            }
            if let Some(previous) = previous {
                forget_secret(&previous.keyring_ref);
            }
            return Ok(());
        }
        if require_keyring || previous.is_some() {
            return Err("Could not update portal settings in the desktop keyring".into());
        }
        write_private_file(path, &data).map_err(|error| error.to_string())
    }

    pub fn config(&self) -> Result<Config, url::ParseError> {
        Ok(Config {
            endpoint: url::Url::parse(self.endpoint.trim())?,
            mac: self.mac.clone(),
            serial: self.serial.clone(),
            device_id: self.device_id.clone(),
            device_id2: self.device_id2.clone(),
            timezone: self
                .timezone
                .clone()
                .unwrap_or_else(|| "Europe/Paris".into()),
            user_agent: self
                .user_agent
                .clone()
                .unwrap_or_else(|| API_USER_AGENT.into()),
            device: if self.mag520 {
                Device::Mag520 {
                    signature: self.signature.clone(),
                    prehash: self.prehash.clone(),
                    hw_version_2: self.hw_version_2.clone(),
                    adid: self.adid.clone(),
                }
            } else {
                Device::Generic
            },
            options: ClientOptions {
                hw_version: self.hw_version.clone(),
                image_version: self.image_version.clone(),
                portal_version: self.portal_version.clone(),
                media_user_agent: self.media_user_agent.clone(),
            },
        })
    }
}

pub fn write_private_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".portal-{}.tmp", new_uuid()?));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options.open(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_keyring_ids_without_accepting_malformed_references() {
        assert!(valid_uuid("550e8400-e29b-41d4-a716-446655440000"));
        assert!(!valid_uuid("not-a-uuid"));
        assert!(!valid_uuid("550e8400-e29b-41d4-a716-44665544000g"));
    }

    #[test]
    fn generates_v4_keyring_ids_and_replaces_private_settings() {
        let first = new_uuid().unwrap();
        let second = new_uuid().unwrap();
        assert!(valid_uuid(&first));
        assert_ne!(first, second);
        assert_eq!(&first[14..15], "4");
        assert!(matches!(&first[19..20], "8" | "9" | "a" | "b"));
        let dir = std::env::temp_dir().join(format!("media-hub-settings-{first}"));
        let path = dir.join("portal.json");
        write_private_file(&path, b"first").unwrap();
        write_private_file(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_legacy_plain_json_settings() {
        let dir = std::env::temp_dir().join(format!("media-hub-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("portal.json");
        let settings = PortalSettings {
            endpoint: "https://portal.invalid".into(),
            mac: "00:11:22:33:44:55".into(),
            profile: "Default".into(),
            ..PortalSettings::default()
        };
        std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
        let loaded = PortalSettings::load(&path).unwrap().unwrap();
        assert_eq!(loaded.endpoint, settings.endpoint);
        assert_eq!(loaded.profile, settings.profile);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_settings_write_uses_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("media-hub-settings-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("portal.json");
        write_private_file(&path, b"{}").unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
