"""Configuration management for media-hub-tui.

Loads Media Hub dev configuration (.env and portal.json / server.json) and
local TUI overrides (~/.config/media-hub-tui/config.json).
"""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

CONFIG_DIR = Path.home() / ".config" / "media-hub-tui"
CONFIG_FILE = CONFIG_DIR / "config.json"
DEFAULT_USER_AGENT = (
    "Mozilla/5.0 (QtEmbedded; U; Linux; C) AppleWebKit/533.3 "
    "(KHTML, like Gecko) MAG200 stbapp ver: 2 rev: 250 Safari/533.3"
)
DEFAULT_DOWNLOAD_OPTIONS = {
    "downloader": "yt-dlp",
    "subtitle_mode": "separate",
    "sub_langs": "all",
    "sub_format": "best",
    "container": "original",
    "hls_mpegts": True,
    "portal_download_flag": False,
    "live_duration_sec": 20,
    "extra_args": "",
}
_PORTAL_OPTIONAL_FIELDS = (
    "device_id2",
    "signature",
    "prehash",
    "hw_version_2",
    "adid",
    "timezone",
    "user_agent",
    "hw_version",
    "image_version",
    "portal_version",
    "media_user_agent",
)
_UUID_RE = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")


def normalize_download_options(raw: dict | None) -> dict:
    """Return validated download test options merged with defaults."""
    opts = dict(DEFAULT_DOWNLOAD_OPTIONS)
    if not isinstance(raw, dict):
        return opts
    downloader = raw.get("downloader")
    if downloader in ("yt-dlp", "ffmpeg", "direct"):
        opts["downloader"] = downloader
    subtitle_mode = raw.get("subtitle_mode")
    if subtitle_mode in ("none", "separate", "embed", "extract_cc"):
        opts["subtitle_mode"] = subtitle_mode
    sub_langs = raw.get("sub_langs")
    if isinstance(sub_langs, str) and sub_langs.strip():
        opts["sub_langs"] = sub_langs.strip()
    sub_format = raw.get("sub_format")
    if sub_format in ("best", "srt", "vtt", "ass"):
        opts["sub_format"] = sub_format
    container = raw.get("container")
    if container in ("original", "mp4", "mkv", "ts"):
        opts["container"] = container
    if "hls_mpegts" in raw:
        opts["hls_mpegts"] = bool(raw["hls_mpegts"])
    if "portal_download_flag" in raw:
        opts["portal_download_flag"] = bool(raw["portal_download_flag"])
    if "live_duration_sec" in raw:
        try:
            opts["live_duration_sec"] = max(0, int(raw["live_duration_sec"]))
        except (TypeError, ValueError):
            pass
    if isinstance(raw.get("extra_args"), str):
        opts["extra_args"] = raw["extra_args"].strip()
    return opts


def _find_dotenv(start: Path | None = None) -> Path | None:
    current = (start or Path.cwd()).resolve()
    for directory in (current, *current.parents):
        candidate = directory / ".env"
        if candidate.is_file():
            return candidate
    return None


def _parse_dotenv(path: Path | None) -> dict[str, str]:
    if path is None or not path.is_file():
        return {}
    values: dict[str, str] = {}
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except OSError:
        return {}
    for raw_line in lines:
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("export "):
            line = line[len("export "):].lstrip()
        key, sep, value = line.partition("=")
        key = key.strip()
        if not sep or not key or not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", key):
            continue
        value = value.strip()
        if len(value) >= 2 and value[0] == value[-1] and value[0] in ("'", '"'):
            quote_char = value[0]
            value = value[1:-1]
            if quote_char == '"':
                value = value.replace(r'\"', '"').replace(r"\\", "\\")
        elif "#" in value:
            # Strip trailing inline comments only for unquoted values.
            value = re.split(r"\s+#", value, maxsplit=1)[0].strip()
        values[key] = value
    return values


def _dev_env(start: Path | None = None) -> dict[str, str]:
    env = _parse_dotenv(_find_dotenv(start))
    for key, value in os.environ.items():
        env[key] = value
    return env


def _resolve_keyring_ref(data: dict) -> dict | None:
    ref = data.get("keyring_ref")
    if not isinstance(ref, str) or not _UUID_RE.fullmatch(ref):
        return data
    try:
        proc = subprocess.run(
            ["secret-tool", "lookup", "application", "org.iptvplayer.desktop", "settings-id", ref],
            capture_output=True,
            text=True,
            timeout=5,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if proc.returncode != 0 or not proc.stdout:
        return None
    try:
        loaded = json.loads(proc.stdout)
    except ValueError:
        return None
    return loaded if isinstance(loaded, dict) else None


def _portal_settings_to_tui(data: dict) -> dict:
    resolved = _resolve_keyring_ref(data)
    if not isinstance(resolved, dict):
        return {}
    endpoint = str(resolved.get("endpoint") or "").strip()
    mac = str(resolved.get("mac") or "").strip()
    if not endpoint or not mac:
        return {}
    mapped = {
        "portal_url": endpoint,
        "mac": mac,
        "portal_mode": "stbemu_mag520" if resolved.get("mag520") else "legacy",
        "sn": str(resolved.get("serial") or ""),
        "device_id": str(resolved.get("device_id") or ""),
    }
    for key in _PORTAL_OPTIONAL_FIELDS:
        val = resolved.get(key)
        if isinstance(val, str) and val:
            mapped[key] = val
    return mapped


def default_media_hub_portal_path(env: dict[str, str] | None = None) -> Path:
    source = env if env is not None else os.environ
    xdg_data = source.get("XDG_DATA_HOME") or str(Path.home() / ".local" / "share")
    return Path(xdg_data).expanduser() / "media-hub" / "portal.json"


def _load_json_dict(path: Path) -> dict | None:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return data if isinstance(data, dict) else None


def _load_media_hub_portal(env: dict[str, str]) -> tuple[dict, str | None]:
    portal_override = env.get("MEDIA_HUB_PORTAL_JSON", "").strip()
    if portal_override:
        portal_path = Path(portal_override).expanduser()
        raw = _load_json_dict(portal_path)
        mapped = _portal_settings_to_tui(raw) if raw else {}
        return mapped, str(portal_path) if mapped else None

    server_cfg_path = env.get("MEDIA_HUB_CONFIG", "").strip()
    if server_cfg_path:
        cfg_path = Path(server_cfg_path).expanduser()
        server_cfg = _load_json_dict(cfg_path)
        accounts = server_cfg.get("accounts") if isinstance(server_cfg, dict) else None
        if isinstance(accounts, list) and accounts:
            wanted = env.get("MEDIA_HUB_ACCOUNT", "").strip()
            account = next(
                (a for a in accounts if isinstance(a, dict) and wanted and a.get("id") == wanted),
                accounts[0] if isinstance(accounts[0], dict) else None,
            )
            if isinstance(account, dict) and isinstance(account.get("settings"), str):
                portal_path = (cfg_path.parent / account["settings"]).expanduser()
                raw = _load_json_dict(portal_path)
                mapped = _portal_settings_to_tui(raw) if raw else {}
                return mapped, str(portal_path) if mapped else None

    default_portal = default_media_hub_portal_path(env)
    if default_portal.is_file():
        raw = _load_json_dict(default_portal)
        mapped = _portal_settings_to_tui(raw) if raw else {}
        return mapped, str(default_portal) if mapped else None
    return {}, None


def load_config() -> dict:
    """Return config dict layered from defaults, Media Hub dev config/.env, and TUI overrides."""
    defaults = {
        "media_player": "mpv",
        "download_dir": "./downloads",
        "user_agent": DEFAULT_USER_AGENT,
        "sn": "",
        "device_id": "",
        "timezone": "",
        "portal_mode": "legacy",
        "download_options": dict(DEFAULT_DOWNLOAD_OPTIONS),
    }
    tui_cfg = _load_json_dict(CONFIG_FILE) if CONFIG_FILE.exists() else None
    if tui_cfg:
        for key, value in tui_cfg.items():
            if key == "download_options":
                defaults["download_options"] = normalize_download_options(value)
            else:
                defaults[key] = value

    env = _dev_env()
    dev_portal, dev_source = _load_media_hub_portal(env)
    explicit_dev_portal = bool(env.get("MEDIA_HUB_PORTAL_JSON", "").strip() or env.get("MEDIA_HUB_CONFIG", "").strip())
    has_tui_portal = bool(tui_cfg and tui_cfg.get("portal_url") and tui_cfg.get("mac"))

    if dev_portal and (explicit_dev_portal or not has_tui_portal):
        defaults.update(dev_portal)
        defaults["_portal_source"] = dev_source

    env_dl_dir = env.get("MEDIA_HUB_DOWNLOAD_DIR", "").strip()
    if env_dl_dir and (
        explicit_dev_portal
        or not tui_cfg
        or tui_cfg.get("download_dir") in (None, "", "./downloads")
    ):
        defaults["download_dir"] = env_dl_dir

    return defaults


def save_config(data: dict) -> None:
    """Persist config dict to disk (owner-only permissions)."""
    CONFIG_DIR.mkdir(parents=True, exist_ok=True)
    payload = {k: v for k, v in data.items() if not k.startswith("_")}
    if "download_options" in payload:
        payload["download_options"] = normalize_download_options(payload["download_options"])
    # The file can include provisioned device credentials.
    with tempfile.NamedTemporaryFile(mode="w", dir=CONFIG_DIR, delete=False, encoding="utf-8") as handle:
        pending = Path(handle.name)
        try:
            json.dump(payload, handle, indent=2)
            handle.flush()
            pending.replace(CONFIG_FILE)
            os.chmod(CONFIG_FILE, 0o600)
        finally:
            pending.unlink(missing_ok=True)


def load_download_options() -> dict:
    """Return normalized download testing options from active config."""
    return normalize_download_options(load_config().get("download_options"))


def save_download_options(options: dict) -> dict:
    """Persist only download_options to ~/.config/media-hub-tui/config.json."""
    normalized = normalize_download_options(options)
    existing = _load_json_dict(CONFIG_FILE) if CONFIG_FILE.exists() else {}
    if existing is None:
        existing = {}
    existing["download_options"] = normalized
    save_config(existing)
    return normalized


def has_config() -> bool:
    """Return True if a usable config (portal_url + mac) is available."""
    cfg = load_config()
    return bool(cfg.get("portal_url") and cfg.get("mac"))


def make_portal(portal_url: str, mac: str, config: dict):
    """Create the portal client selected in setup."""
    from media_hub_tui.lib.stalker import StalkerPortal
    from media_hub_tui.lib.stbemu import MODE, StbEmuMag520Portal

    if config.get("portal_mode") == MODE:
        return StbEmuMag520Portal(portal_url, mac, config)
    return StalkerPortal(
        portal_url=portal_url,
        mac=mac,
        serial=config.get("sn") or None,
        user_agent=config.get("user_agent") or None,
        device_id=config.get("device_id") or None,
        timezone=config.get("timezone") or "Europe/Paris",
        retries=2,
        timeout=15,
    )
