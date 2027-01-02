use serde::Deserialize;
use std::{
    fs::File,
    io::Read,
    net::SocketAddr,
    path::{Path, PathBuf},
};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub listen: SocketAddr,
    pub database: PathBuf,
    pub web_ui: Option<PathBuf>,
    pub accounts: Vec<Account>,
    pub clients: Vec<Client>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub settings: PathBuf,
    #[serde(default)]
    pub browser_media_origins: Vec<String>,
    #[serde(default)]
    pub local_libraries: Vec<LocalLibraryRoot>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalLibraryRoot {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub path: PathBuf,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LocalLibraryAccess {
    #[default]
    None,
    Read,
    Manage,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Client {
    pub id: String,
    pub token: String,
    pub account: String,
    pub profile: String,
    pub profile_id: Option<i64>,
    #[serde(default)]
    pub local_library: Option<LocalLibraryAccess>,
}

pub(crate) fn private_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let file = File::open(path).map_err(|_| "Cannot open configuration file")?;
    let metadata = file
        .metadata()
        .map_err(|_| "Cannot inspect configuration file")?;
    if !metadata.is_file() || metadata.len() > 1024 * 1024 {
        return Err("Invalid configuration file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("Configuration files must be owner-only (chmod 600)".into());
        }
    }
    let mut bytes = Vec::new();
    file.take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read configuration file")?;
    if bytes.len() > 1024 * 1024 {
        return Err("Configuration file exceeds size limit".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid configuration JSON".into())
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let mut config: Self = private_json(path)?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        config.database = base.join(&config.database);
        config.web_ui = config.web_ui.map(|path| base.join(path));
        for account in &mut config.accounts {
            account.settings = base.join(&account.settings);
        }
        Ok(config)
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}
