//! Saved portal accounts. The selected portal remains in portal.json so GTK
//! and existing installations keep using the same settings and keyring format.
use super::{forget_secret, valid_uuid, KeyringReference, PortalSettings};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPortal {
    pub id: String,
    pub title: String,
    pub active: bool,
}

#[derive(Clone)]
pub struct PortalAccounts {
    active: PathBuf,
    directory: PathBuf,
}

impl PortalAccounts {
    pub fn new(active: PathBuf) -> Self {
        let directory = active.with_file_name("saved-portals");
        Self { active, directory }
    }

    fn identity(settings: &PortalSettings) -> Result<(String, String), String> {
        let config = settings
            .config()
            .map_err(|_| "Invalid portal URL".to_owned())?;
        // Validate provider configuration without making a network request.
        let endpoint = config
            .portal_endpoint()
            .map_err(|_| "Invalid portal endpoint".to_owned())?;
        let mac = config.mac.as_bytes();
        if mac.len() != 17
            || !mac.iter().enumerate().all(|(i, value)| {
                if i % 3 == 2 {
                    *value == b':'
                } else {
                    value.is_ascii_hexdigit()
                }
            })
        {
            return Err("Invalid MAC address; use six colon-separated hexadecimal pairs.".into());
        }
        let key = media_hub_library::portal_account_key(endpoint.as_str(), &config.mac);
        let id = key
            .strip_prefix("stalker:")
            .ok_or("Invalid account identity")?
            .to_owned();
        let title = format!(
            "{} · …{}",
            endpoint.host_str().unwrap_or("Portal"),
            &config.mac[12..]
        );
        Ok((id, title))
    }

    fn archive_path(&self, id: &str) -> Result<PathBuf, String> {
        if id.len() != 64
            || !id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err("Invalid saved account ID".into());
        }
        Ok(self.directory.join(format!("{id}.json")))
    }

    pub fn list(&self) -> Result<Vec<SavedPortal>, String> {
        let mut rows = Vec::new();
        if let Some(settings) = PortalSettings::load(&self.active)? {
            if let Ok((id, title)) = Self::identity(&settings) {
                rows.push(SavedPortal {
                    id,
                    title,
                    active: true,
                });
            }
        }
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(rows),
            Err(error) => return Err(error.to_string()),
        };
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if self.archive_path(id).is_err() || rows.iter().any(|row| row.id == id) {
                continue;
            }
            // A damaged/inaccessible saved account remains removable, rather than
            // preventing all other accounts from being used.
            let title = match PortalSettings::load(&path).and_then(|settings| {
                let settings = settings.ok_or("Saved portal missing")?;
                let (actual, title) = Self::identity(&settings)?;
                if actual != id {
                    return Err("Saved portal identity mismatch".into());
                }
                Ok(title)
            }) {
                Ok(title) => title,
                Err(_) => format!("Unavailable saved portal ({})", &id[..8]),
            };
            rows.push(SavedPortal {
                id: id.to_owned(),
                title,
                active: false,
            });
        }
        rows.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| a.title.cmp(&b.title)));
        Ok(rows)
    }

    pub fn load(&self, id: &str) -> Result<PortalSettings, String> {
        if let Some(settings) = PortalSettings::load(&self.active)? {
            if Self::identity(&settings).is_ok_and(|(active, _)| active == id) {
                return Ok(settings);
            }
        }
        let settings =
            PortalSettings::load(&self.archive_path(id)?)?.ok_or("Saved portal missing")?;
        if Self::identity(&settings)?.0 != id {
            return Err("Saved portal identity mismatch".into());
        }
        Ok(settings)
    }

    /// Preserve the previous account before replacing the GTK-compatible active
    /// file. Each saved credential file gets its own independent keyring entry.
    pub fn activate(&self, settings: &PortalSettings) -> Result<(), String> {
        self.activate_with(settings, |settings, path, protected| {
            settings.save_with_keyring_required(path, protected)
        })
    }

    fn activate_with(
        &self,
        settings: &PortalSettings,
        mut save: impl FnMut(&PortalSettings, &Path, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        let (id, _) = Self::identity(settings)?;
        if let Some(previous) = PortalSettings::load(&self.active)? {
            // Allow replacement of legacy invalid settings, but never overwrite
            // a valid account until its independent archive is durable.
            if let Ok((previous_id, _)) = Self::identity(&previous) {
                if previous_id != id {
                    let protected = uses_keyring(&self.active);
                    fs::create_dir_all(&self.directory).map_err(|e| e.to_string())?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        fs::set_permissions(&self.directory, fs::Permissions::from_mode(0o700))
                            .map_err(|e| e.to_string())?;
                    }
                    save(&previous, &self.archive_path(&previous_id)?, protected)?;
                }
            }
        }
        let require_keyring = uses_keyring(&self.archive_path(&id)?);
        save(
            settings,
            &self.active,
            require_keyring || uses_keyring(&self.active),
        )
    }

    pub fn select(&self, id: &str) -> Result<(), String> {
        self.activate(&self.load(id)?)
    }

    /// Remove only connection credentials. Catalog, watch state and downloads
    /// are intentionally retained. Return true when the active portal was removed.
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        let archive = self.archive_path(id)?;
        let active = PortalSettings::load(&self.active)?
            .and_then(|settings| Self::identity(&settings).ok())
            .is_some_and(|(active, _)| active == id);
        if active {
            // Delete any older archive first, so it cannot reappear in the list.
            remove_settings(&archive)?;
            remove_settings(&self.active)?;
        } else {
            remove_settings(&archive)?;
        }
        Ok(active)
    }
}

fn uses_keyring(path: &Path) -> bool {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<KeyringReference>(&bytes).ok())
        .is_some_and(|reference| valid_uuid(&reference.keyring_ref))
}

fn remove_settings(path: &Path) -> Result<(), String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    let reference = serde_json::from_slice::<KeyringReference>(&bytes)
        .ok()
        .filter(|reference| valid_uuid(&reference.keyring_ref));
    fs::remove_file(path).map_err(|error| error.to_string())?;
    if let Some(reference) = reference {
        forget_secret(&reference.keyring_ref);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Inject a private-file writer so tests never contact the desktop keyring.
    fn write_fixture(settings: &PortalSettings, path: &Path, _: bool) -> Result<(), String> {
        let bytes = serde_json::to_vec(settings).map_err(|error| error.to_string())?;
        super::super::write_private_file(path, &bytes).map_err(|error| error.to_string())
    }

    #[test]
    fn switching_accounts_preserves_both_profiles_and_failed_replacement_keeps_active() {
        let dir =
            std::env::temp_dir().join(format!("media-hub-portal-switch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let active = dir.join("portal.json");
        let accounts = PortalAccounts::new(active.clone());
        let first = PortalSettings {
            endpoint: "https://one.invalid/stalker_portal/c/".into(),
            mac: "00:11:22:33:44:55".into(),
            profile: "First".into(),
            profile_id: Some(10),
            ..Default::default()
        };
        let mut second = PortalSettings {
            endpoint: "https://two.invalid/stalker_portal/c/".into(),
            mac: "00:11:22:33:44:66".into(),
            profile: "Second".into(),
            profile_id: Some(20),
            ..Default::default()
        };
        accounts.activate_with(&first, write_fixture).unwrap();
        let first_id = PortalAccounts::identity(&first).unwrap().0;
        let second_id = PortalAccounts::identity(&second).unwrap().0;
        let failure = accounts.activate_with(&second, |settings, path, protected| {
            if path == active.as_path() {
                Err("simulated failure replacing active settings".into())
            } else {
                write_fixture(settings, path, protected)
            }
        });
        assert!(failure.is_err());
        assert_eq!(
            PortalSettings::load(&active).unwrap().unwrap().profile_id,
            Some(10)
        );
        accounts.activate_with(&second, write_fixture).unwrap();
        second.profile = "Renamed second".into();
        accounts.activate_with(&second, write_fixture).unwrap();
        accounts
            .activate_with(&accounts.load(&first_id).unwrap(), write_fixture)
            .unwrap();
        assert_eq!(
            PortalSettings::load(&active).unwrap().unwrap().profile_id,
            Some(10)
        );
        let saved_second = accounts.load(&second_id).unwrap();
        assert_eq!(saved_second.profile, "Renamed second");
        assert_eq!(saved_second.profile_id, Some(20));
        assert_eq!(accounts.list().unwrap().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_legacy_active_and_saved_accounts_without_exposing_credentials() {
        let dir =
            std::env::temp_dir().join(format!("media-hub-saved-portals-{}", std::process::id()));
        fs::create_dir_all(dir.join("saved-portals")).unwrap();
        let active = dir.join("portal.json");
        let accounts = PortalAccounts::new(active.clone());
        let first = PortalSettings {
            endpoint: "https://one.invalid/stalker_portal/c/".into(),
            mac: "00:11:22:33:44:55".into(),
            profile: "First".into(),
            ..Default::default()
        };
        let second = PortalSettings {
            endpoint: "https://two.invalid/stalker_portal/c/".into(),
            mac: "00:11:22:33:44:66".into(),
            profile: "Second".into(),
            ..Default::default()
        };
        let first_id = PortalAccounts::identity(&first).unwrap().0;
        let second_id = PortalAccounts::identity(&second).unwrap().0;
        fs::write(&active, serde_json::to_vec(&first).unwrap()).unwrap();
        fs::write(
            accounts.archive_path(&second_id).unwrap(),
            serde_json::to_vec(&second).unwrap(),
        )
        .unwrap();
        // Duplicate active archive is not shown.
        fs::write(
            accounts.archive_path(&first_id).unwrap(),
            serde_json::to_vec(&first).unwrap(),
        )
        .unwrap();
        let rows = accounts.list().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].active);
        assert!(!rows[0].title.contains(&first.mac));
        assert_eq!(accounts.load(&second_id).unwrap().profile, "Second");
        assert!(accounts.archive_path("../portal").is_err());
        assert!(!accounts.remove(&second_id).unwrap());
        assert!(accounts.remove(&first_id).unwrap());
        assert!(accounts.list().unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
