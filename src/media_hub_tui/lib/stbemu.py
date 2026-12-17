"""STBEmu MAG520 request profile for the observed Stalker portal."""

from __future__ import annotations

from dataclasses import dataclass
from html.parser import HTMLParser
import json
import logging
import re
from threading import RLock
import time
from urllib.parse import parse_qs, quote, urljoin, urlsplit

import requests

from media_hub_tui.lib.stalker import StalkerPortal, StalkerPortalError, StreamCreationError, enabled_flag

logger = logging.getLogger(__name__)

MODE = "stbemu_mag520"
TIMEZONE = "America/Los_Angeles"
MEDIA_USER_AGENT = "Lavf53.32.100"
API_USER_AGENT = (
    "Mozilla/5.0 (QtEmbedded; U; Linux; C) AppleWebKit/533.3 "
    "(KHTML, like Gecko) MAG200 stbapp ver: 2 rev: 250 Safari/533.3"
)
DEFAULT_HW_VERSION = "1.7-BD-00"
DEFAULT_IMAGE_VERSION = "220"
DEFAULT_PORTAL_VERSION = "5.6.10"
VERSION = (
    "ImageDescription: 2.20.02-pub-520; ImageDate: Thu Apr 29 15:17:55 EEST 2021; "
    "PORTAL version: {portal_version}; API Version: JS API version: 343; STB API version: 146; "
    "Player Engine version: 0x588"
)
HTML_ACCEPT = (
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/jxl,image/avif,"
    "image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7"
)
PROFILE_FIELDS = {
    "sn": "Serial number",
    "device_id": "Device ID",
    "device_id2": "Device ID 2",
    "signature": "Signature",
    "hw_version_2": "Hardware version 2",
    "prehash": "Prehash",
}
INVALID_PORTAL = "Enter an HTTP or HTTPS portal URL without embedded credentials."


@dataclass(frozen=True)
class PlaybackLink:
    url: str
    command: str
    video_id: str | None = None
    file_id: str | None = None
    series: str = ""
    subtitles: tuple[dict, ...] = ()
    raw: dict | None = None


class PortalScripts(HTMLParser):
    def __init__(self):
        super().__init__()
        self.sources: list[str] = []

    def handle_starttag(self, tag, attrs):
        if tag == "script":
            source = dict(attrs).get("src")
            if source:
                self.sources.append(source)


class StbEmuMag520Portal(StalkerPortal):
    def __init__(self, portal_url: str, mac: str, config: dict):
        missing = [label for key, label in PROFILE_FIELDS.items() if not str(config.get(key) or "").strip()]
        if missing:
            raise ValueError("STBEmu MAG520 requires " + ", ".join(missing) + ".")
        if not re.fullmatch(r"(?:[0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}", mac):
            raise ValueError("Enter the registered MAC address with colons.")
        for key, pattern in {
            "sn": r"[A-Za-z0-9]{13}",
            "device_id": r"[0-9A-Fa-f]{64}",
            "prehash": r"[0-9A-Fa-f]{40}",
        }.items():
            if not re.fullmatch(pattern, config[key]):
                raise ValueError(f"Check the format of {PROFILE_FIELDS[key]}.")

        address = urlsplit(portal_url)
        if address.scheme not in {"http", "https"} or not address.hostname or address.username is not None:
            raise ValueError(INVALID_PORTAL)
        try:
            address.port
        except ValueError:
            raise ValueError(INVALID_PORTAL) from None
        super().__init__(
            portal_url,
            mac,
            serial=config["sn"].upper(),
            device_id=config["device_id"],
            user_agent=config.get("user_agent") or API_USER_AGENT,
            timezone=config.get("timezone") or TIMEZONE,
            timeout=15,
            retries=2,
        )
        # The legacy constructor normalizes identifiers. This profile preserves their wire case.
        self.serial = config["sn"]
        self.device_id1 = config["device_id"]
        self.device_id2 = config["device_id2"]
        self.signature = config["signature"]
        self.hw_version = config.get("hw_version") or DEFAULT_HW_VERSION
        self.hw_version_2 = config["hw_version_2"]
        self.image_version = config.get("image_version") or DEFAULT_IMAGE_VERSION
        self.portal_version = config.get("portal_version") or DEFAULT_PORTAL_VERSION
        self.media_user_agent = config.get("media_user_agent") or MEDIA_USER_AGENT
        if any(c in self.user_agent + self.media_user_agent for c in "\r\n"):
            raise ValueError("HTTP User-Agent values must be on a single line.")
        self.prehash = config["prehash"]
        self.adid = config.get("adid", "")
        self.origin = f"{address.scheme}://{address.netloc}"
        path = address.path.rstrip("/")
        if path.endswith("/server/load.php"):
            root = path.removesuffix("/server/load.php")
            self.entry_url = f"{self.origin}{root}/c/index.html"
        elif "/c/" in path or path.endswith("/c"):
            root = path.rsplit("/c", 1)[0] if path.endswith("/c") else path.rsplit("/c/", 1)[0]
            self.entry_url = portal_url if "/c/" in path else f"{self.origin}{root}/c/"
        else:
            root = path or "/stalker_portal"
            self.entry_url = portal_url if not path else f"{self.origin}{root}/c/"
        self._set_paths(root)
        self._lock = RLock()
        self._bootstrapped = False
        self._initialized = False
        self._account_loaded = False
        self._profile = None
        self._channels: list[dict] | None = None
        self._favorites: list[dict] = []
        self._favorite_ids: set[str] = set()
        self._favorites_mode: bool | None = None

    def _set_paths(self, root):
        self.api_url = f"{self.origin}{root}/server/load.php"
        self.referer = f"{self.origin}{root}/c/index.html"
        self.bootstrap_script = f"{self.origin}{root}/server/api/load_js.php"

    def generate_headers(self, include_auth=False, include_token=True, custom_headers=None):
        headers = self._web_headers()
        headers["Cookie"] = self.generate_cookies()
        headers["X-User-Agent"] = "Model: MAG520; Link: WiFi"
        if include_auth and self.bearer_token:
            headers["Authorization"] = f"Bearer {self.bearer_token}"
        headers.update(custom_headers or {})
        return headers

    def generate_cookies(self, include_token=True):
        return (
            f"mac={quote(self.mac, safe='')}; stb_lang=en; "
            f"timezone={quote(str(self.timezone), safe='')}; adid={quote(self.adid, safe='')}"
        )

    def _web_headers(self, navigation=False):
        headers = {
            "Cookie": "",
            "User-Agent": self.user_agent,
            "Referer": self.referer,
            "Referrer": self.referer,
            "Accept": "*/*",
            "Cache-Control": "no-cache",
            "Connection": "Keep-Alive",
            "Accept-Encoding": "gzip",
        }
        if navigation:
            headers.pop("Referer")
            headers["Accept"] = HTML_ACCEPT
            headers["Upgrade-Insecure-Requests"] = "1"
        return headers

    def _same_origin(self, url):
        parts = urlsplit(url)
        origin = urlsplit(self.origin)
        default_port = 443 if origin.scheme == "https" else 80
        try:
            return (
                parts.scheme == origin.scheme and parts.hostname == origin.hostname
                and parts.username is None
                and (parts.port or default_port) == (origin.port or default_port)
            )
        except ValueError:
            return False

    def _get(self, url, params, headers):
        if not self._same_origin(url):
            raise StalkerPortalError("The portal requested a different origin.")
        try:
            return self.session.get(url, params=params, headers=headers, timeout=self.timeout, allow_redirects=False)
        except requests.Timeout:
            raise StalkerPortalError("The portal did not respond in time.") from None
        except requests.ConnectionError:
            raise StalkerPortalError("Could not connect to the portal.") from None
        except requests.RequestException:
            raise StalkerPortalError("Portal request failed.") from None

    def _load_shell(self):
        url = self.entry_url
        for _ in range(6):
            response = self._get(url, None, self._web_headers(navigation=True))
            if not response.is_redirect:
                break
            url = urljoin(url, response.headers["Location"])
        else:
            raise StalkerPortalError("Too many redirects from the portal page.")

        if response.status_code == 200:
            path = urlsplit(url).path
            if "/c/" in path:
                self._set_paths(path.rsplit("/c/", 1)[0])
            scripts = PortalScripts()
            scripts.feed(response.text)
            sources = [self.bootstrap_script, *(urljoin(url, ref) for ref in scripts.sources)]
            for source in dict.fromkeys(sources):
                if self._same_origin(source):
                    self._get(source, None, self._web_headers())
        elif response.status_code not in (404, 405):
            raise StalkerPortalError(f"Portal page returned HTTP {response.status_code}.")

        self._call("stb", "get_types_list", headers=self._web_headers(), optional=True)

    @staticmethod
    def _decode_api_response(response, operation):
        if response.status_code != 200:
            raise StalkerPortalError(f"{operation} returned HTTP {response.status_code}.")
        try:
            data = response.json()
        except ValueError:
            preview = response.content[:256].lstrip().lower()
            if not preview:
                reason = "an empty response"
            elif preview.startswith((b"<!doctype html", b"<html", b"<head", b"<body")):
                reason = "an HTML page instead of JSON. Check the portal URL and device profile"
            else:
                reason = "invalid JSON"
            raise StalkerPortalError(f"{operation} returned {reason} (HTTP 200).") from None
        if not isinstance(data, dict) or "js" not in data:
            raise StalkerPortalError(f"{operation} returned an unexpected API response.")
        return data

    def safe_json_parse(self, response):
        if response is None:
            raise StalkerPortalError("The portal sent no response.")
        operation = "Portal API"
        if response.request is not None and response.request.url:
            arguments = parse_qs(urlsplit(response.request.url).query)
            module = arguments.get("type", [""])[0]
            action = arguments.get("action", [""])[0]
            if re.fullmatch(r"[a-z_]+", module) and re.fullmatch(r"[a-z_]+", action):
                operation = f"{module}/{action}"
        return self._decode_api_response(response, operation)

    def safe_json_list(self, response, expected_key="js"):
        data = self.safe_json_parse(response).get(expected_key)
        if isinstance(data, list):
            return data
        if isinstance(data, dict):
            if not data or all(isinstance(item, dict) for item in data.values()):
                return list(data.values())
            if "id" in data or "category_id" in data:
                return [data]
        raise StalkerPortalError("The portal did not return a category list. Check the device profile.")

    def _call(self, module, action, *, headers=None, optional=False, **params):
        query = {"type": module, "action": action, **params, "JsHttpRequest": "1-xml"}
        try:
            if headers is None:
                response = self.make_request_with_retries(self.api_url, params=query, refresh_auth=not optional)
            else:
                response = self._get(self.api_url, query, headers)
            return self._decode_api_response(response, f"{module}/{action}")["js"]
        except StalkerPortalError as error:
            if not optional:
                raise
            logger.debug("%s", error)
            return None

    def handshake(self):
        with self._lock:
            if not self._bootstrapped:
                self._load_shell()
                self._bootstrapped = True
            self._profile = None
            self.token = self.bearer_token = self.random = None
            result = self._call(
                "stb", "handshake", headers=self.generate_headers(), token="", prehash=self.prehash,
            )
            if not isinstance(result, dict) or not all(
                isinstance(result.get(key), str) and result[key] for key in ("token", "random")
            ):
                raise StalkerPortalError("Handshake response is missing its token or challenge.")
            self.token = self.bearer_token = result["token"]
            self.random = result["random"]

    def get_profile(self):
        with self._lock:
            if self._profile is not None:
                return self._profile
            if not self.token:
                self.handshake()
            metrics = json.dumps({
                "mac": self.mac, "sn": self.serial, "model": "MAG520",
                "type": "STB", "uid": self.device_id1, "random": self.random,
            }, separators=(",", ":"))
            try:
                result = self._call(
                    "stb", "get_profile", headers=self.generate_headers(include_auth=True),
                    hd="1", ver=VERSION.format(portal_version=self.portal_version), num_banks="2", sn=self.serial, stb_type="MAG520",
                    client_type="STB", image_version=self.image_version, video_out="hdmi", device_id=self.device_id1,
                    device_id2=self.device_id2, signature=self.signature, auth_second_step="1",
                    hw_version=self.hw_version, not_valid_token="0", metrics=metrics,
                    hw_version_2=self.hw_version_2, timestamp=int(time.time()),
                    api_signature="262", prehash=self.prehash,
                )
                if (
                    not isinstance(result, dict) or not result
                    or result.get("not_valid") in (1, "1")
                ):
                    raise StalkerPortalError("Portal did not return a device profile.")
            except StalkerPortalError:
                self.token = self.bearer_token = None
                raise
            token = result.get("token")
            if isinstance(token, str) and token:
                self.token = self.bearer_token = token
            self._profile = result
            return result

    def ensure_token(self):
        self.get_profile()

    @staticmethod
    def _auth_failed(response):
        if response.status_code in (401, 403):
            return True
        if response.status_code != 200:
            return False
        preview = response.content[:512].strip()
        if preview.rstrip(b".").lower() == b"authorization failed":
            return True
        if len(response.content) > 512 or not preview.startswith(b"{"):
            return False
        try:
            result = response.json()
        except ValueError:
            return False
        js = result.get("js") if isinstance(result, dict) else None
        if isinstance(js, dict):
            js = js.get("error") or js.get("message")
        return isinstance(js, str) and js.strip().rstrip(".").casefold() == "authorization failed"

    def make_request_with_retries(self, url, params=None, headers=None, *, refresh_auth=True):
        with self._lock:
            self.ensure_token()
            if headers is None or headers.get("Authorization"):
                headers = self.generate_headers(include_auth=True)
            query = parse_qs(urlsplit(url).query)
            action = (params or {}).get("action") or query.get("action", [""])[0]
            module = (params or {}).get("type") or query.get("type", ["API"])[0]
            operation = f"{module}/{action}"
            if action == "get_ordered_list" and params and params.get("type") == "vod":
                params = {
                    "movie_id": "0", "season_id": "0", "episode_id": "0", "category": "*",
                    "fav": "0", "sortby": "added", "hd": "0", "not_ended": "0", "p": "1",
                    **params,
                }
            response = self._get(url, params, headers)
            if self._auth_failed(response):
                if not refresh_auth:
                    raise StalkerPortalError(f"{operation} was not authorized.")
                self._profile = None
                self.token = self.bearer_token = None
                if action.startswith("get_") or action == "create_link":
                    self.ensure_token()
                    response = self._get(url, params, self.generate_headers(include_auth=True))
                if self._auth_failed(response):
                    self._profile = None
                    self.token = self.bearer_token = None
                    raise StalkerPortalError(f"{operation} was not authorized. Check the STBEmu MAG520 device profile.")
            if response.status_code != 200:
                raise StalkerPortalError(f"{operation} returned HTTP {response.status_code}.")
            return response

    def initialize(self):
        with self._lock:
            if self._initialized:
                return
            self.ensure_token()
            self._call("stb", "get_localization", optional=True)
            self._call("stb", "get_preload_images", optional=True, gmode="720")
            self._call("itv", "get_epg_info", optional=True, period="5")
            self._call("stb", "get_modules", optional=True)
            channels = self._call("itv", "get_all_channels", optional=True, force_ch_link_check="")
            if isinstance(channels, dict) and isinstance(channels.get("data"), list):
                self._channels = channels["data"]
            self.poll_events(initial=True)
            ids = self._call("itv", "get_fav_ids", optional=True, force_ch_link_check="")
            if isinstance(ids, list):
                self._favorite_ids = {str(channel_id) for channel_id in ids}
            self._call("remote_pvr", "get_active_recordings", optional=True)
            favorites = self._call("itv", "get_all_fav_channels", optional=True, fav="1", force_ch_link_check="")
            if isinstance(favorites, dict) and isinstance(favorites.get("data"), list):
                self._favorites = favorites["data"]
            self._initialized = True

    def poll_events(self, initial=False):
        self._call(
            "watchdog", "get_events", optional=True, cur_play_type="0", event_active_id="0",
            init="1" if initial else "0",
        )

    def get_itv_categories(self):
        self.initialize()
        with self._lock:
            categories = super().get_itv_categories()
            if not self._account_loaded:
                for action in ("get_main_info", "get_payment_info", "get_agreement_info", "get_terms_info"):
                    self._call("account_info", action, optional=True)
                self._account_loaded = True
            return categories

    def toggle_portal_favorite(self, channel_id):
        with self._lock:
            adding, ids = super().toggle_portal_favorite(channel_id)
            self._favorite_ids = set(ids)
            self._favorites = []
            return adding, ids

    def toggle_vod_favorite(self, video_id):
        with self._lock:
            return super().toggle_vod_favorite(video_id)

    def get_channel_by_id(self, channel_id):
        with self._lock:
            for row in self._channels or []:
                if isinstance(row, dict) and str(row.get("channel_id") or row.get("id")) == str(channel_id):
                    if row.get("cmd"):
                        return dict(row, item_type="channel", channel_id=str(channel_id))
        return super().get_channel_by_id(channel_id)

    def get_channels_page(self, category_id, page_number, search_query="", fav=False):
        self.initialize()
        with self._lock:
            if self._favorites_mode != fav:
                # The portal needs a write only when entering or leaving the favorites view.
                if fav or self._favorites_mode:
                    self._call("itv", "set_fav_status", optional=True, fav_itv_on=str(int(fav)))
                self._favorites_mode = fav
        if self._channels is None:
            return super().get_channels_page(category_id, page_number, search_query, fav)
        if fav:
            # STBEmu's first ordered favorites request uses zero as the initial page.
            result = self._call(
                "itv", "get_ordered_list", optional=True, sortby="fav", fav="1", hd="0",
                p=page_number - 1, **({"search": search_query} if search_query else {}),
            )
            if isinstance(result, dict) and isinstance(result.get("data"), list):
                rows = self._channel_items(result["data"])
                try:
                    size = max(int(result.get("max_page_items") or len(rows)), 1)
                    pages = (int(result.get("total_items") or len(rows)) + size - 1) // size
                except (TypeError, ValueError):
                    pages = 1
                return rows, max(page_number, pages)
        rows = (self._favorites or self._channels) if fav else self._channels
        items = []
        for row in self._channel_items(rows):
            if fav and not self._favorites and str(row["channel_id"]) not in self._favorite_ids:
                continue
            genres = {part.strip() for part in str(row.get("tv_genre_id", "")).split(",")}
            if not fav and category_id not in ("", "*") and str(category_id) not in genres:
                continue
            if search_query.casefold() not in str(row.get("name", "")).casefold():
                continue
            items.append(row)
        size = 14
        start = (page_number - 1) * size
        return items[start:start + size], max(1, (len(items) + size - 1) // size)

    @staticmethod
    def _channel_items(rows):
        items = {}
        for row in rows:
            if isinstance(row, dict) and (channel_id := row.get("id") or row.get("channel_id")):
                items.setdefault(str(channel_id), dict(row, item_type="channel", channel_id=channel_id))
        return list(items.values())

    def short_epg(self, channel_id):
        if channel_id is None:
            return []
        rows = self._call("itv", "get_short_epg", optional=True, ch_id=channel_id, size="10")
        return rows if isinstance(rows, list) else []

    def _parse_subtitles(self, raw_subtitles) -> tuple[dict, ...]:
        if not isinstance(raw_subtitles, list):
            return ()
        parsed = []
        for idx, entry in enumerate(raw_subtitles):
            if isinstance(entry, str):
                raw_url, lang, label = entry.strip(), "", ""
            elif isinstance(entry, dict):
                raw_url = str(entry.get("file") or entry.get("url") or entry.get("src") or "").strip()
                raw_lang = entry.get("lang")
                if isinstance(raw_lang, list):
                    lang = next((str(x).strip() for x in raw_lang if str(x).strip()), "")
                else:
                    lang = str(raw_lang or "").strip()
                label = str(entry.get("name") or entry.get("title") or "").strip()
            else:
                continue
            if not raw_url:
                continue
            candidate = urljoin(self.origin + "/", raw_url) if raw_url.startswith("/") else raw_url
            try:
                parts = urlsplit(candidate)
            except ValueError:
                continue
            if parts.scheme not in {"http", "https"} or not parts.hostname or parts.username is not None:
                continue
            parsed.append({
                "url": candidate,
                "lang": lang or "und",
                "label": label or lang or f"sub_{idx + 1}",
            })
        return tuple(parsed)

    def profile_subtitle_settings(self) -> dict:
        profile = self._profile if isinstance(self._profile, dict) else {}
        return {
            key: profile.get(key)
            for key in (
                "always_enabled_subtitles",
                "pri_subtitle_lang",
                "sec_subtitle_lang",
                "subtitle_size",
                "subtitle_color",
            )
            if key in profile
        }

    def resolve_playback(self, item, *, download: bool = False):
        kind = item.get("item_type")
        if kind == "channel":
            channel_id = item.get("channel_id") or item.get("id")
            cmd = item.get("cmd")
            if not isinstance(cmd, str) or not cmd:
                raise StalkerPortalError("Channel has no portal playback command.")
            link = self._create_link("itv", cmd, download=download)
            if channel_id is not None and not download:
                self._call("itv", "set_last_id", optional=True, id=channel_id)
            return link
        if kind not in ("vod", "episode"):
            raise StalkerPortalError("Select a movie, episode or channel to play.")
        video_id = item.get("movie_id") or item.get("video_id") or item.get("id")
        number = item.get("episode_number") or item.get("series_number")
        series = str(number or "1") if kind == "episode" else ""
        cmd = item.get("cmd")
        rows = [item]
        # A movie's catalog command can refer to the title itself. Resolve its file listing first.
        if not enabled_flag(item.get("is_file")) and (
            kind == "vod" or not isinstance(cmd, str) or not cmd.startswith("/media/file_")
        ):
            params = {"movie_id": video_id or "0"}
            if kind == "episode":
                params.update(
                    season_id=item.get("season_id") or "0",
                    episode_id=item.get("episode_id") or item.get("id") or "0",
                )
            result = self._call("vod", "get_ordered_list", p="1", **params)
            rows = result.get("data") if isinstance(result, dict) else None
            if not isinstance(rows, list):
                raise StalkerPortalError("Portal returned an invalid VOD file listing.")
            if not rows and kind == "vod" and isinstance(cmd, str) and cmd.startswith("/media/file_"):
                rows = [item]

        attempted = set()
        last_error = None
        for row in rows:
            if not isinstance(row, dict):
                continue
            cmd = row.get("cmd")
            file_id = row.get("file_id") or row.get("id")
            if isinstance(cmd, str) and (match := re.fullmatch(r"/media/file_([^/]+)\.mpg", cmd)):
                file_id = match[1]
            elif not isinstance(cmd, str) or not cmd:
                if not file_id:
                    continue
                cmd = f"/media/file_{file_id}.mpg"
            commands = [cmd]
            if kind == "episode" and file_id and re.match(r"^(?:(?:ffmpeg|ffrt)\s+)?https?://", cmd, re.I):
                # Some episode file listings advertise a source URL but create_link expects a file reference.
                commands.append(f"/media/file_{file_id}.mpg")
            for command in commands:
                if command in attempted:
                    continue
                attempted.add(command)
                try:
                    return self._create_link(
                        "vod", command, series=series, video_id=video_id, file_id=file_id, download=download,
                    )
                except StreamCreationError as error:
                    last_error = error
        if last_error is not None:
            raise last_error
        raise StreamCreationError("Portal returned no playable VOD file.")

    def _create_link(self, module, cmd, series="", video_id=None, file_id=None, download: bool = False):
        result = self._call(
            module, "create_link", cmd=cmd, series=series, forced_storage="0" if module == "itv" else "",
            disable_ad="0", download="1" if download else "0", force_ch_link_check="0",
        )
        if not isinstance(result, dict) or result.get("error"):
            raise StreamCreationError("Portal did not return a playback URL.")
        subtitles = self._parse_subtitles(result.get("subtitles"))
        for command in (result.get("cmd"), result.get("url")):
            if not isinstance(command, str) or not command:
                continue
            url = re.sub(r"^(?:ffmpeg|ffrt)\s+", "", command.strip(), flags=re.IGNORECASE)
            try:
                parts = urlsplit(url)
            except ValueError:
                continue
            if parts.scheme in {"http", "https"} and parts.hostname and parts.username is None:
                return PlaybackLink(
                    url, command, video_id, file_id, series,
                    subtitles=subtitles,
                    raw={k: v for k, v in result.items() if k != "cmd"},
                )
        raise StreamCreationError("Portal returned an invalid playback URL.")

    def get_stream_link(self, item):
        return self.resolve_playback(item).url

    def get_vod_stream_url(self, movie_id):
        return self.resolve_playback({"item_type": "vod", "movie_id": movie_id}).url

    def create_stream_link(self, stream_id):
        try:
            return self._create_link("vod", f"/media/file_{stream_id}.mpg").url
        except StalkerPortalError as exc:
            raise StreamCreationError(str(exc)) from exc

    def get_episode_stream_url(self, movie_id, season_id, episode_id, episode_number=None):
        return self.resolve_playback({
            "item_type": "episode", "movie_id": movie_id, "season_id": season_id,
            "episode_id": episode_id, "episode_number": episode_number,
        }).url

    def finish_playback(self, link, position=None):
        if link.video_id is None:
            return
        # STBEmu sends the returned command without the e field, plus e as its own parameter.
        command, _, query = link.command.partition("?")
        if query:
            keep = []
            expires = None
            for field in query.split("&"):
                key, _, value = field.partition("=")
                if key == "e":
                    expires = value
                else:
                    keep.append(field)
            if expires:
                item = command + ("?" + "&".join(keep) if keep else "")
                self._call("vod", "del_link", optional=True, item=item, e=expires)
        if position is not None and position > 0 and link.file_id and link.series:
            self._call(
                "vod", "set_not_ended", optional=True, video_id=link.video_id,
                series=link.series, end_time=int(position), file_id=link.file_id,
            )
