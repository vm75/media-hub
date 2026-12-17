"""Download manager: configurable yt-dlp / ffmpeg / direct downloads and stream probing."""

from __future__ import annotations

import json
import logging
import re
import shlex
import shutil
import subprocess
import tempfile
import threading
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Optional
from urllib.parse import urlsplit

import requests

from media_hub_tui.config import DEFAULT_DOWNLOAD_OPTIONS, DEFAULT_USER_AGENT, load_config, normalize_download_options

logger = logging.getLogger(__name__)
_SUBTITLE_EXTS = {".srt", ".vtt", ".ass", ".ssa", ".sub", ".ttml", ".dfxp"}
_MEDIA_EXTS = {".mp4", ".mkv", ".ts", ".m4v", ".webm", ".avi", ".mov", ".mpg", ".mpeg"}


def safe_filename(value, fallback="download"):
    return "".join(c if c.isalnum() or c in " ._-" else "_" for c in str(value)).strip(" .")[:140] or fallback


def redact_urls(text: str) -> str:
    return re.sub(r"https?://[^\s'\"]+", "[media URL]", text)


def options_tag(options: dict | None) -> str:
    """Return a concise filename-safe tag describing download test options."""
    opts = normalize_download_options(options)
    parts = [opts["downloader"].replace("-", ""), f"subs-{opts['subtitle_mode']}"]
    if opts["subtitle_mode"] in ("separate", "embed") and opts["sub_format"] != "best":
        parts.append(opts["sub_format"])
    if opts["container"] != "original":
        parts.append(opts["container"])
    elif opts["downloader"] == "yt-dlp" and not opts["hls_mpegts"]:
        parts.append("nompegts")
    if opts["portal_download_flag"]:
        parts.append("dl1")
    return safe_filename("_".join(parts), "test")


def _url_ext(url: str, default: str = ".mp4") -> str:
    suffix = Path(urlsplit(url).path).suffix.lower()
    if suffix in _MEDIA_EXTS or suffix in _SUBTITLE_EXTS:
        return suffix
    return default


def _is_http_url(url: str) -> bool:
    return urlsplit(url).scheme.lower() in ("http", "https")


def _is_hls_url(url: str) -> bool:
    return Path(urlsplit(url).path).suffix.lower() == ".m3u8" or ".m3u8" in urlsplit(url).path.lower()


def _ffprobe_headers(is_vod: bool, url: str) -> list[str]:
    if _is_http_url(url) and is_vod and not _is_hls_url(url):
        return ["-headers", "Icy-MetaData: 1\r\nAccept-Encoding: identity\r\n"]
    return []


def probe_stream(
    url: str,
    user_agent: str | None = None,
    *,
    is_vod: bool = False,
) -> dict[str, Any]:
    """Probe streams, embedded captions, and HLS subtitle declarations for a resolved URL."""
    ua = user_agent or DEFAULT_USER_AGENT
    info: dict[str, Any] = {
        "format_name": "",
        "streams": [],
        "has_embedded_subs": False,
        "has_closed_captions": False,
        "hls": None,
        "error": "",
    }
    if _is_hls_url(url):
        try:
            resp = requests.get(url, headers={"User-Agent": ua}, timeout=12)
            if resp.status_code == 200 and "#EXTM3U" in resp.text[:512]:
                lines = resp.text.splitlines()
                media_subs = [redact_urls(line) for line in lines if line.startswith("#EXT-X-MEDIA:") and "SUBTITLES" in line]
                stream_infs = [line for line in lines if line.startswith("#EXT-X-STREAM-INF:")]
                cc_attrs = []
                for line in stream_infs:
                    match = re.search(r"CLOSED-CAPTIONS=([^,\s]+)", line)
                    if match:
                        cc_attrs.append(match.group(1))
                info["hls"] = {
                    "is_master": bool(stream_infs),
                    "variants": len(stream_infs),
                    "closed_captions": cc_attrs,
                    "media_subtitles": media_subs,
                }
        except Exception as exc:
            logger.debug("HLS playlist inspect failed: %s", redact_urls(str(exc)))

    cmd = [
        "ffprobe",
        "-v", "quiet",
        "-print_format", "json",
        "-show_streams",
        "-show_format",
        *(["-user_agent", ua] if _is_http_url(url) else []),
        *_ffprobe_headers(is_vod, url),
        url,
    ]
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=25)
        if proc.returncode != 0 or not proc.stdout.strip():
            info["error"] = f"ffprobe exited with code {proc.returncode}"
            return info
        parsed = json.loads(proc.stdout)
    except Exception as exc:
        info["error"] = redact_urls(str(exc))
        return info

    fmt = parsed.get("format") or {}
    info["format_name"] = str(fmt.get("format_name") or "")
    streams = []
    for s in parsed.get("streams") or []:
        tags = s.get("tags") or {}
        cc = bool(s.get("closed_captions"))
        streams.append({
            "index": s.get("index"),
            "codec_type": s.get("codec_type") or "unknown",
            "codec_name": s.get("codec_name") or "unknown",
            "language": tags.get("language") or "",
            "title": tags.get("title") or tags.get("handler_name") or "",
            "closed_captions": cc,
        })
    info["streams"] = streams
    info["has_embedded_subs"] = any(s["codec_type"] == "subtitle" for s in streams)
    info["has_closed_captions"] = any(s["closed_captions"] for s in streams)
    return info


def build_ytdlp_command(
    url: str,
    output_template: str,
    user_agent: str,
    options: dict | None = None,
    *,
    format_id: str | None = None,
    is_live: bool = False,
    is_vod: bool = False,
) -> list[str]:
    """Construct yt-dlp CLI arguments for the selected test options."""
    opts = normalize_download_options(options)
    cmd = [
        "yt-dlp",
        "--no-playlist",
        "--newline",
        "--user-agent", user_agent,
    ]
    if is_vod and not _is_hls_url(url):
        cmd += ["--add-header", "Icy-MetaData:1", "--add-header", "Accept-Encoding:identity"]

    use_mpegts = opts["hls_mpegts"] and opts["container"] not in ("mp4", "mkv") and opts["subtitle_mode"] != "embed"
    cmd.append("--hls-use-mpegts" if use_mpegts else "--no-hls-use-mpegts")

    cmd += [
        "--concurrent-fragments", "4",
        "--retries", "10",
        "--fragment-retries", "10",
        "--buffer-size", "16K",
    ]

    sub_mode = opts["subtitle_mode"]
    if sub_mode == "separate":
        cmd += ["--write-subs", "--write-auto-subs", "--no-embed-subs", "--sub-langs", opts["sub_langs"]]
        if opts["sub_format"] != "best":
            cmd += ["--sub-format", opts["sub_format"], "--convert-subs", opts["sub_format"]]
    elif sub_mode == "embed":
        cmd += ["--write-subs", "--write-auto-subs", "--embed-subs", "--sub-langs", opts["sub_langs"]]
        if opts["sub_format"] != "best":
            cmd += ["--sub-format", opts["sub_format"]]
    else:
        cmd += ["--no-write-subs", "--no-write-auto-subs", "--no-embed-subs"]

    if opts["container"] in ("mp4", "mkv"):
        cmd += ["--remux-video", opts["container"]]

    if is_live and opts["live_duration_sec"] > 0:
        cmd += ["--downloader", "ffmpeg", "--downloader-args", f"ffmpeg_i:-t {opts['live_duration_sec']}"]

    if format_id and format_id not in ("best", "original"):
        cmd += ["-f", format_id]

    if opts["extra_args"]:
        try:
            cmd += shlex.split(opts["extra_args"])
        except ValueError:
            cmd += opts["extra_args"].split()

    cmd += ["-o", output_template, "--", url]
    return cmd


def build_ffmpeg_command(
    url: str,
    output_file: Path,
    user_agent: str,
    options: dict | None = None,
    *,
    is_live: bool = False,
    is_vod: bool = False,
) -> list[str]:
    """Construct ffmpeg CLI arguments for direct stream copy and subtitle testing."""
    opts = normalize_download_options(options)
    cmd = [
        "ffmpeg",
        "-y",
        "-hide_banner",
        "-loglevel", "info",
        *(["-user_agent", user_agent] if _is_http_url(url) else []),
    ]
    cmd += _ffprobe_headers(is_vod, url)
    if is_live and opts["live_duration_sec"] > 0:
        cmd += ["-t", str(opts["live_duration_sec"])]
    cmd += ["-i", url]

    sub_mode = opts["subtitle_mode"]
    if sub_mode == "none":
        cmd += ["-map", "0:v?", "-map", "0:a?", "-sn", "-c", "copy"]
    elif sub_mode == "embed":
        cmd += ["-map", "0", "-c:v", "copy", "-c:a", "copy"]
        cmd += ["-c:s", "mov_text"] if output_file.suffix.lower() == ".mp4" else ["-c:s", "copy"]
    else:
        # separate / extract_cc copy all streams locally once so tracks can be split post-fetch.
        cmd += ["-map", "0", "-c", "copy"]

    if opts["extra_args"]:
        try:
            cmd += shlex.split(opts["extra_args"])
        except ValueError:
            cmd += opts["extra_args"].split()

    cmd.append(str(output_file))
    return cmd


@dataclass
class DownloadJob:
    title: str
    url: Optional[str]
    output_dir: Path
    format_id: Optional[str] = None          # yt-dlp format selector (e.g. "best", "137+140")
    progress: float = 0.0                    # 0–100
    status: str = "queued"                   # queued | downloading | done | error
    error_msg: str = ""
    _on_update: Optional[Callable[[], None]] = field(default=None, repr=False)
    user_agent: Optional[str] = None
    resolve_url: Optional[Callable[[], Optional[str]]] = field(default=None, repr=False)
    options: dict = field(default_factory=lambda: dict(DEFAULT_DOWNLOAD_OPTIONS))
    subtitles: tuple[dict, ...] = ()
    resolve_link: Optional[Callable[[bool], Any]] = field(default=None, repr=False)
    is_live: bool = False
    is_vod: bool = False
    variant_tag: str = ""
    result_note: str = ""

    def dedup_key(self) -> tuple[str, str, str]:
        return (self.title, self.variant_tag, self.format_id or "")

    def summary_label(self) -> str:
        opts = normalize_download_options(self.options)
        parts = [opts["downloader"], f"subs={opts['subtitle_mode']}"]
        if opts["container"] != "original":
            parts.append(opts["container"])
        if opts["portal_download_flag"]:
            parts.append("dl=1")
        if self.is_live and opts["live_duration_sec"] > 0:
            parts.append(f"{opts['live_duration_sec']}s")
        return " · ".join(parts)

    def _resolve_target(self, opts: dict) -> tuple[Optional[str], tuple[dict, ...]]:
        if self.resolve_link is not None:
            link = self.resolve_link(bool(opts["portal_download_flag"]))
            if isinstance(link, str):
                return link, self.subtitles
            url = getattr(link, "url", None)
            subs = tuple(getattr(link, "subtitles", ()) or ()) or self.subtitles
            return url, subs
        if self.resolve_url is not None:
            return self.resolve_url(), self.subtitles
        return self.url, self.subtitles

    def run(self) -> None:
        self.status = "downloading"
        self.error_msg = ""
        self.result_note = ""
        self._notify()

        opts = normalize_download_options(self.options)
        safe_title = safe_filename(self.title)
        stem = f"{safe_title} [{safe_filename(self.variant_tag)}]" if self.variant_tag else safe_title

        try:
            url, portal_subs = self._resolve_target(opts)
        except Exception:
            self.status = "error"
            self.error_msg = "Could not resolve the playback URL."
            self._notify()
            return
        if not url:
            self.status = "error"
            self.error_msg = "The portal returned no download URL."
            self._notify()
            return

        cfg = load_config()
        user_agent = (
            self.user_agent
            or cfg.get("media_user_agent")
            or cfg.get("user_agent")
            or DEFAULT_USER_AGENT
        )

        log_path = Path.cwd() / "logs" / f"download_{stem}.log"
        try:
            self.output_dir.mkdir(parents=True, exist_ok=True)
            log_path.parent.mkdir(parents=True, exist_ok=True)
            with open(log_path, "w", encoding="utf-8") as log_file:
                log_file.write(f"Options: {json.dumps(opts, sort_keys=True)}\n")
                log_file.write(f"Portal subtitles returned: {len(portal_subs)}\n")
                if opts["downloader"] == "ffmpeg":
                    media_file = self._run_ffmpeg(url, stem, user_agent, opts, log_file)
                elif opts["downloader"] == "direct":
                    media_file = self._run_direct(url, stem, user_agent, opts, log_file)
                else:
                    media_file = self._run_ytdlp(url, stem, user_agent, opts, log_file)

                notes = self._handle_subtitles_and_report(media_file, portal_subs, stem, user_agent, opts, log_file)
                self.result_note = "; ".join(notes)
            self.progress = 100.0
            self.status = "done"
            logger.info("Download finished: %s (%s)", stem, self.result_note or "ok")
        except Exception as exc:
            self.status = "error"
            self.error_msg = redact_urls(str(exc))
            logger.error("Download failed (%s): %s", stem, self.error_msg)
        finally:
            self._notify()

    def _run_subprocess(self, cmd: list[str], log_file) -> int:
        redacted_cmd = [redact_urls(part) for part in cmd]
        log_file.write("Command: " + " ".join(shlex.quote(p) for p in redacted_cmd) + "\n")
        log_file.flush()
        with subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            start_new_session=True,
            text=True,
            errors="replace",
        ) as proc:
            assert proc.stdout is not None
            for line in proc.stdout:
                clean_line = redact_urls(line)
                log_file.write(clean_line)
                log_file.flush()
                self._parse_progress(clean_line)
        return proc.returncode

    def _find_output_media(self, stem: str) -> Optional[Path]:
        candidates = [
            p for p in sorted(self.output_dir.glob(f"{stem}.*"))
            if p.is_file() and p.suffix.lower() not in _SUBTITLE_EXTS and not p.name.endswith(".part")
        ]
        return candidates[0] if candidates else None

    def _run_ytdlp(self, url: str, stem: str, user_agent: str, opts: dict, log_file) -> Optional[Path]:
        output_template = str(self.output_dir / f"{stem}.%(ext)s")
        cmd = build_ytdlp_command(
            url, output_template, user_agent, opts,
            format_id=self.format_id, is_live=self.is_live, is_vod=self.is_vod,
        )
        rc = self._run_subprocess(cmd, log_file)
        if rc != 0:
            raise RuntimeError(f"yt-dlp exited with code {rc} (see {log_path_name(stem)})")
        return self._find_output_media(stem)

    def _run_ffmpeg(self, url: str, stem: str, user_agent: str, opts: dict, log_file) -> Path:
        if opts["container"] != "original":
            ext = f".{opts['container']}"
        elif _is_hls_url(url):
            ext = ".ts"
        else:
            ext = _url_ext(url, ".mp4")
        output_file = self.output_dir / f"{stem}{ext}"
        cmd = build_ffmpeg_command(
            url, output_file, user_agent, opts,
            is_live=self.is_live, is_vod=self.is_vod,
        )
        rc = self._run_subprocess(cmd, log_file)
        if rc != 0 or not output_file.is_file():
            raise RuntimeError(f"ffmpeg exited with code {rc} (see {log_path_name(stem)})")
        return output_file

    def _run_direct(self, url: str, stem: str, user_agent: str, opts: dict, log_file) -> Path:
        if _is_hls_url(url):
            raise RuntimeError("Direct HTTP mode is for progressive files; choose yt-dlp or ffmpeg for HLS.")
        ext = _url_ext(url, ".mp4")
        output_file = self.output_dir / f"{stem}{ext}"
        headers = {"User-Agent": user_agent}
        if self.is_vod:
            headers.update({"Icy-MetaData": "1", "Accept-Encoding": "identity"})
        with requests.get(url, headers=headers, stream=True, timeout=30) as resp:
            if resp.status_code not in (200, 206):
                raise RuntimeError(f"Direct download returned HTTP {resp.status_code}")
            total = int(resp.headers.get("Content-Length") or 0)
            downloaded = 0
            with open(output_file, "wb") as handle:
                for chunk in resp.iter_content(chunk_size=65536):
                    if not chunk:
                        continue
                    handle.write(chunk)
                    downloaded += len(chunk)
                    if total > 0:
                        self.progress = min(99.0, downloaded * 100.0 / total)
                        self._notify()
        log_file.write(f"Direct HTTP wrote {output_file.name} ({output_file.stat().st_size} bytes)\n")
        return output_file

    def _handle_subtitles_and_report(
        self,
        media_file: Optional[Path],
        portal_subs: tuple[dict, ...],
        stem: str,
        user_agent: str,
        opts: dict,
        log_file,
    ) -> list[str]:
        notes: list[str] = []
        sub_mode = opts["subtitle_mode"]
        if media_file is not None:
            notes.append(media_file.name)

        # 1. Inspect / split embedded subtitle streams if we downloaded locally via ffmpeg or direct
        embedded_sub_streams: list[dict] = []
        if media_file is not None and media_file.is_file():
            local_probe = probe_stream(str(media_file), user_agent=user_agent)
            embedded_sub_streams = [s for s in local_probe["streams"] if s["codec_type"] == "subtitle"]
            notes.append(f"embedded_subs={len(embedded_sub_streams)}")

            if sub_mode == "none" and embedded_sub_streams:
                self._strip_embedded_subtitles(media_file, log_file)
                notes.append("stripped=1")

            if sub_mode == "separate" and embedded_sub_streams:
                extracted = self._extract_embedded_subtitles(media_file, embedded_sub_streams, stem, opts, log_file)
                if extracted:
                    notes.append(f"extracted={len(extracted)}")
                self._strip_embedded_subtitles(media_file, log_file)

            if sub_mode == "extract_cc":
                cc_path = self.output_dir / f"{stem}.cc.srt"
                if self._extract_cc_subtitles(media_file, cc_path, log_file):
                    notes.append("cc=extracted")
                else:
                    notes.append("cc=none")

        # 2. Handle external portal subtitles returned in vod/create_link js.subtitles
        if portal_subs and sub_mode != "none":
            if sub_mode == "embed" and media_file is not None and media_file.suffix.lower() in (".mp4", ".mkv"):
                muxed = self._embed_external_subtitles(media_file, portal_subs, user_agent, log_file)
                notes.append(f"portal_subs_embedded={muxed}")
            else:
                saved = self._download_external_subtitles(portal_subs, stem, user_agent, log_file)
                notes.append(f"portal_subs_saved={len(saved)}")
        elif portal_subs:
            notes.append(f"portal_subs_skipped={len(portal_subs)}")

        sidecars = [
            p.name for p in sorted(self.output_dir.glob(f"{stem}*"))
            if p.is_file() and p.suffix.lower() in _SUBTITLE_EXTS
        ]
        if sidecars:
            notes.append(f"sidecars={len(sidecars)}")
        return notes

    @staticmethod
    def _fetch_subtitle_bytes(url: str, user_agent: str) -> bytes | None:
        resp = requests.get(url, headers={"User-Agent": user_agent}, timeout=20)
        if resp.status_code == 200 and resp.content:
            return resp.content
        return None

    def _download_external_subtitles(
        self, portal_subs: tuple[dict, ...], stem: str, user_agent: str, log_file,
    ) -> list[Path]:
        saved: list[Path] = []
        for idx, sub in enumerate(portal_subs, 1):
            url = sub.get("url")
            if not url:
                continue
            ext = _url_ext(url, ".srt")
            lang = safe_filename(sub.get("lang") or f"sub{idx}", f"sub{idx}")
            dest = self.output_dir / f"{stem}.portal.{idx}.{lang}{ext}"
            try:
                content = self._fetch_subtitle_bytes(url, user_agent)
                if content:
                    dest.write_bytes(content)
                    saved.append(dest)
                    log_file.write(f"Saved portal subtitle {dest.name} ({len(content)} bytes)\n")
            except Exception as exc:
                log_file.write(f"Portal subtitle download failed ({lang}): {redact_urls(str(exc))}\n")
        return saved

    def _embed_external_subtitles(
        self, media_file: Path, portal_subs: tuple[dict, ...], user_agent: str, log_file,
    ) -> int:
        with tempfile.TemporaryDirectory(prefix="media-hub-subs-") as tmpdir:
            tmp = Path(tmpdir)
            sub_files: list[tuple[Path, str]] = []
            for idx, sub in enumerate(portal_subs, 1):
                url = sub.get("url")
                if not url:
                    continue
                ext = _url_ext(url, ".srt")
                lang = str(sub.get("lang") or "und")
                sub_path = tmp / f"sub_{idx}{ext}"
                try:
                    content = self._fetch_subtitle_bytes(url, user_agent)
                    if content:
                        sub_path.write_bytes(content)
                        sub_files.append((sub_path, lang))
                except Exception:
                    continue
            if not sub_files:
                return 0
            staged = media_file.with_name(f".mux_{media_file.name}")
            cmd = ["ffmpeg", "-y", "-hide_banner", "-loglevel", "error", "-i", str(media_file)]
            for sub_path, _ in sub_files:
                cmd += ["-i", str(sub_path)]
            cmd += ["-map", "0"]
            for i in range(1, len(sub_files) + 1):
                cmd += ["-map", str(i)]
            cmd += ["-c:v", "copy", "-c:a", "copy"]
            cmd += ["-c:s", "mov_text"] if media_file.suffix.lower() == ".mp4" else ["-c:s", "copy"]
            for idx, (_, lang) in enumerate(sub_files):
                cmd += [f"-metadata:s:s:{idx}", f"language={lang}"]
            cmd.append(str(staged))
            rc = self._run_subprocess(cmd, log_file)
            if rc == 0 and staged.is_file():
                staged.replace(media_file)
                return len(sub_files)
            staged.unlink(missing_ok=True)
            return 0

    def _extract_embedded_subtitles(
        self, media_file: Path, sub_streams: list[dict], stem: str, opts: dict, log_file,
    ) -> list[Path]:
        extracted: list[Path] = []
        sub_fmt = opts["sub_format"] if opts["sub_format"] != "best" else "srt"
        for sub_pos, stream in enumerate(sub_streams):
            lang = safe_filename(stream.get("language") or f"s{sub_pos}", f"s{sub_pos}")
            codec = str(stream.get("codec_name") or "").lower()
            if codec in ("dvb_subtitle", "hdmv_pgs_subtitle", "dvd_subtitle"):
                out_path = self.output_dir / f"{stem}.track{sub_pos}.{lang}.mkv"
                cmd = [
                    "ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
                    "-i", str(media_file), "-map", f"0:s:{sub_pos}", "-c:s", "copy", str(out_path),
                ]
            else:
                out_path = self.output_dir / f"{stem}.track{sub_pos}.{lang}.{sub_fmt}"
                cmd = [
                    "ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
                    "-i", str(media_file), "-map", f"0:s:{sub_pos}", str(out_path),
                ]
            rc = self._run_subprocess(cmd, log_file)
            if rc == 0 and out_path.is_file() and out_path.stat().st_size > 0:
                extracted.append(out_path)
            else:
                out_path.unlink(missing_ok=True)
        return extracted

    def _strip_embedded_subtitles(self, media_file: Path, log_file) -> None:
        staged = media_file.with_name(f".nosub_{media_file.name}")
        cmd = [
            "ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
            "-i", str(media_file), "-map", "0:v?", "-map", "0:a?", "-sn", "-c", "copy", str(staged),
        ]
        rc = self._run_subprocess(cmd, log_file)
        if rc == 0 and staged.is_file():
            staged.replace(media_file)
        else:
            staged.unlink(missing_ok=True)

    def _extract_cc_subtitles(self, media_file: Path, cc_path: Path, log_file) -> bool:
        escaped = str(media_file).replace("\\", "\\\\").replace(":", "\\:").replace("'", "\\'")
        cmd = [
            "ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
            "-f", "lavfi", "-i", f"movie='{escaped}':s=v[out0+subcc]",
            "-map", "0:1", "-c:s", "srt", str(cc_path),
        ]
        rc = self._run_subprocess(cmd, log_file)
        if rc == 0 and cc_path.is_file() and cc_path.stat().st_size > 0:
            return True
        cc_path.unlink(missing_ok=True)
        return False

    def _parse_progress(self, line: str) -> None:
        line = line.rstrip()
        if line:
            logger.debug("[download] %s", line)
        if "[download]" in line and "%" in line:
            try:
                pts = line.split("%")[0].split()
                if pts:
                    self.progress = float(pts[-1])
                    self._notify()
            except (ValueError, IndexError):
                pass

    def _notify(self) -> None:
        if self._on_update:
            self._on_update()

    def start(self) -> None:
        t = threading.Thread(target=self.run, daemon=True)
        t.start()


def log_path_name(stem: str) -> str:
    return f"logs/download_{stem}.log"


def episode_download_job(portal, episode, output_dir, format_id=None, options=None, variant_tag=""):
    """Queue a series episode with its own output and a just-in-time link."""
    from media_hub_tui.lib.stbemu import StbEmuMag520Portal

    series = safe_filename(episode.get("series_title") or "Series", "Series")
    season = safe_filename(episode.get("season_title") or "Season", "Season")
    movie_id = safe_filename(episode["movie_id"])
    season_id = safe_filename(episode["season_id"])
    episode_id = safe_filename(episode["episode_id"])[:32]
    title = episode.get("name") or episode.get("title") or "Episode"
    number = episode.get("episode_number")
    if number is not None:
        title = f"E{str(number).zfill(2)} {title}"
    opts = dict(DEFAULT_DOWNLOAD_OPTIONS) if options is None else normalize_download_options(options)
    if isinstance(portal, StbEmuMag520Portal):
        resolve_link = lambda dl=False: portal.resolve_playback(episode, download=dl)
    else:
        resolve_link = None
    return DownloadJob(
        title=f"{safe_filename(title)[:100]} [{episode_id}]",
        url=None,
        output_dir=output_dir / f"{series} [{movie_id}]" / f"{season} [{season_id}]",
        format_id=format_id,
        user_agent=getattr(portal, "media_user_agent", None),
        resolve_url=lambda: portal.resolve_episode(episode),
        options=opts,
        resolve_link=resolve_link,
        is_vod=True,
        variant_tag=variant_tag,
    )


def list_formats(url: str, user_agent: str | None = None) -> list[dict]:
    """
    Run yt-dlp --dump-json to get available formats.
    Returns a list of dicts with keys: id, ext, resolution, note.
    Falls back to parsing --list-formats table if JSON fails.
    """
    cfg = load_config()
    user_agent = user_agent or cfg.get("media_user_agent") or cfg.get("user_agent") or DEFAULT_USER_AGENT

    try:
        result = subprocess.run(
            ["yt-dlp", "--user-agent", user_agent, "--dump-json", "--no-playlist", url],
            capture_output=True,
            text=True,
            timeout=30,
        )
        if result.returncode == 0 and result.stdout.strip():
            info = json.loads(result.stdout)
            formats_data = info.get("formats", [])
            if not formats_data and "url" in info:
                formats_data = [info]

            video_formats: list[dict] = []
            for f in formats_data:
                if f.get("vcodec") == "none" and len(formats_data) > 1:
                    continue

                f_id = f.get("format_id") or "original"
                ext = f.get("ext") or "mp4"
                res = f.get("resolution") or f"{f.get('width', '?')}x{f.get('height', '?')}"
                if "None" in res or "?x?" in res:
                    res = "unknown"

                note = f.get("format_note") or f.get("format") or ""

                video_formats.append({
                    "id": str(f_id),
                    "ext": str(ext),
                    "resolution": str(res),
                    "note": str(note),
                })

            if video_formats:
                return video_formats
    except Exception as exc:
        logger.warning("yt-dlp --dump-json failed: %s", redact_urls(str(exc)))

    try:
        result = subprocess.run(
            ["yt-dlp", "--user-agent", user_agent, "--list-formats", "--no-playlist", url],
            capture_output=True,
            text=True,
            timeout=30,
        )
        formats: list[dict] = []
        in_table = False
        for line in result.stdout.splitlines():
            if line.strip().startswith("ID") and ("EXT" in line or "RESOLUTION" in line):
                in_table = True
                continue
            if in_table and (line.startswith("-") or line.startswith("─")):
                continue
            if in_table and line.strip():
                parts = line.split()
                if len(parts) >= 3:
                    if parts[0] == "ID":
                        continue
                    formats.append(
                        {
                            "id": parts[0],
                            "ext": parts[1],
                            "resolution": parts[2],
                            "note": " ".join(parts[3:]),
                        }
                    )

        video_formats = [
            f for f in formats
            if f["resolution"] not in ("audio", "only") and f["id"] not in ("b", "w", "ID")
        ]
        if video_formats:
            return video_formats
    except Exception as exc:
        logger.error("yt-dlp --list-formats failed: %s", redact_urls(str(exc)))

    return [{"id": "best", "ext": "?", "resolution": "original", "note": "Direct stream"}]
