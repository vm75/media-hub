"""Tests for Media Hub dev config loading and configurable subtitle download testing."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import IsolatedAsyncioTestCase, TestCase
from unittest.mock import Mock, patch

import requests
from textual.app import App
from textual.widgets import Button, Input, Select, Static, Switch

from media_hub_tui import config as tui_config
from media_hub_tui.app import StalkerApp
from media_hub_tui.download_manager import (
    DownloadJob,
    build_ffmpeg_command,
    build_ytdlp_command,
    options_tag,
    probe_stream,
)
from media_hub_tui.lib.stbemu import MODE, PlaybackLink, StbEmuMag520Portal
from media_hub_tui.screens.detail_screen import DetailScreen
from media_hub_tui.screens.download_options_screen import DownloadOptionsScreen
from media_hub_tui.screens.downloads_screen import DownloadsScreen


MAC = "02:00:00:00:00:01"
ORIGIN = "https://portal.example.invalid"
SAMPLE_PORTAL_JSON = {
    "endpoint": ORIGIN + "/stalker_portal/c/",
    "mac": MAC,
    "serial": "AbC1234567890",
    "device_id": "a" * 64,
    "device_id2": "b" * 64,
    "signature": "fixture-signature",
    "prehash": "3" * 40,
    "hw_version_2": "short-hw2",
    "adid": "example-adid",
    "mag520": True,
    "timezone": "America/Los_Angeles",
    "media_user_agent": "Lavf-Test",
}


class DevConfigTests(TestCase):
    def test_loads_dotenv_and_default_xdg_portal_json(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            xdg_data = root / "xdg_data"
            portal_path = xdg_data / "media-hub" / "portal.json"
            portal_path.parent.mkdir(parents=True)
            portal_path.write_text(json.dumps(SAMPLE_PORTAL_JSON), encoding="utf-8")

            dl_dir = root / "dev-downloads"
            (root / ".env").write_text(
                f"# comment\nMEDIA_HUB_DOWNLOAD_DIR='{dl_dir}'\n",
                encoding="utf-8",
            )
            tui_dir = root / "tui-cfg"
            tui_file = tui_dir / "config.json"

            clean_env = {k: v for k, v in os.environ.items() if not k.startswith("MEDIA_HUB_") and k != "XDG_DATA_HOME"}
            clean_env["XDG_DATA_HOME"] = str(xdg_data)

            with (
                patch.object(tui_config, "CONFIG_DIR", tui_dir),
                patch.object(tui_config, "CONFIG_FILE", tui_file),
                patch.object(Path, "cwd", return_value=root),
                patch.dict(os.environ, clean_env, clear=True),
            ):
                loaded = tui_config.load_config()
                self.assertEqual(loaded["portal_url"], SAMPLE_PORTAL_JSON["endpoint"])
                self.assertEqual(loaded["mac"], MAC)
                self.assertEqual(loaded["portal_mode"], MODE)
                self.assertEqual(loaded["sn"], SAMPLE_PORTAL_JSON["serial"])
                self.assertEqual(loaded["hw_version_2"], "short-hw2")
                self.assertEqual(loaded["media_user_agent"], "Lavf-Test")
                self.assertEqual(loaded["download_dir"], str(dl_dir))

                saved_opts = tui_config.save_download_options({
                    "downloader": "ffmpeg",
                    "subtitle_mode": "embed",
                    "container": "mkv",
                    "portal_download_flag": True,
                })
                self.assertEqual(saved_opts["downloader"], "ffmpeg")
                raw_tui = json.loads(tui_file.read_text(encoding="utf-8"))
                # Portal secrets from portal.json are not duplicated into TUI config.json.
                self.assertNotIn("portal_url", raw_tui)
                self.assertNotIn("prehash", raw_tui)
                self.assertEqual(tui_file.stat().st_mode & 0o777, 0o600)

                reloaded = tui_config.load_config()
                self.assertEqual(reloaded["portal_url"], SAMPLE_PORTAL_JSON["endpoint"])
                self.assertEqual(reloaded["download_options"]["downloader"], "ffmpeg")
                self.assertEqual(reloaded["download_options"]["subtitle_mode"], "embed")
                self.assertTrue(reloaded["download_options"]["portal_download_flag"])

                portal = tui_config.make_portal(reloaded["portal_url"], reloaded["mac"], reloaded)
                self.assertIsInstance(portal, StbEmuMag520Portal)
                self.assertEqual(portal.hw_version_2, "short-hw2")

    def test_loads_portal_from_media_hub_config_server_json(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "alt-portal.json").write_text(json.dumps(SAMPLE_PORTAL_JSON), encoding="utf-8")
            server_json = root / "server.json"
            server_json.write_text(json.dumps({
                "listen": "127.0.0.1:8080",
                "database": "library.sqlite",
                "accounts": [{"id": "home", "label": "Home", "settings": "alt-portal.json"}],
                "clients": [],
            }), encoding="utf-8")
            tui_file = root / "tui" / "config.json"
            tui_file.parent.mkdir(parents=True)
            tui_file.write_text(json.dumps({
                "portal_url": "https://other.invalid",
                "mac": "00:11:22:33:44:55",
            }), encoding="utf-8")

            clean_env = {k: v for k, v in os.environ.items() if not k.startswith("MEDIA_HUB_")}
            clean_env["MEDIA_HUB_CONFIG"] = str(server_json)

            with (
                patch.object(tui_config, "CONFIG_DIR", tui_file.parent),
                patch.object(tui_config, "CONFIG_FILE", tui_file),
                patch.dict(os.environ, clean_env, clear=True),
            ):
                loaded = tui_config.load_config()
                self.assertEqual(loaded["portal_url"], SAMPLE_PORTAL_JSON["endpoint"])
                self.assertEqual(loaded["mac"], MAC)


class PortalSubtitlesAndFlagTests(TestCase):
    def test_create_link_preserves_subtitles_and_download_flag(self):
        portal = StbEmuMag520Portal(ORIGIN, MAC, {
            "sn": SAMPLE_PORTAL_JSON["serial"],
            "device_id": SAMPLE_PORTAL_JSON["device_id"],
            "device_id2": SAMPLE_PORTAL_JSON["device_id2"],
            "signature": SAMPLE_PORTAL_JSON["signature"],
            "hw_version_2": "short-hw2",
            "prehash": SAMPLE_PORTAL_JSON["prehash"],
        })
        portal._bootstrapped = True
        calls = []

        def fake_get(url, *, params=None, headers=None, timeout=15, allow_redirects=False):
            calls.append(dict(params or {}))
            action = (params or {}).get("action")
            if action == "handshake":
                js = {"token": "tok", "random": "rand"}
            elif action == "get_profile":
                js = {"id": "1", "always_enabled_subtitles": "1", "pri_subtitle_lang": "eng"}
            elif action == "create_link":
                js = {
                    "cmd": "ffmpeg https://media.example.invalid/movie.mp4?st=1",
                    "error": "",
                    "subtitles": [
                        {"file": "/subs/en.srt", "lang": "en", "name": "English"},
                        {"url": "https://subs.example.invalid/hi.vtt", "lang": ["hi"]},
                    ],
                }
            else:
                js = []
            resp = requests.Response()
            resp.status_code = 200
            resp._content = json.dumps({"js": js}).encode()
            return resp

        portal.session.get = Mock(side_effect=fake_get)
        link = portal.resolve_playback({"item_type": "vod", "movie_id": "10", "is_file": True, "cmd": "/media/file_10.mpg"}, download=True)
        create = next(c for c in calls if c.get("action") == "create_link")
        self.assertEqual(create["download"], "1")
        self.assertEqual(len(link.subtitles), 2)
        self.assertEqual(link.subtitles[0], {"url": ORIGIN + "/subs/en.srt", "lang": "en", "label": "English"})
        self.assertEqual(link.subtitles[1]["lang"], "hi")
        self.assertEqual(portal.profile_subtitle_settings()["pri_subtitle_lang"], "eng")


class DownloadCommandAndMediaTests(TestCase):
    def test_command_builders_cover_subtitles_containers_and_live(self):
        url = "https://media.example.invalid/live/index.m3u8?token=abc"
        cmd_sep = build_ytdlp_command(url, "out.%(ext)s", "UA", {
            "downloader": "yt-dlp",
            "subtitle_mode": "separate",
            "sub_langs": "en,hi",
            "sub_format": "srt",
            "container": "original",
            "hls_mpegts": True,
            "live_duration_sec": 15,
        }, is_live=True)
        self.assertIn("--write-subs", cmd_sep)
        self.assertIn("--no-embed-subs", cmd_sep)
        self.assertIn("--convert-subs", cmd_sep)
        self.assertIn("--hls-use-mpegts", cmd_sep)
        self.assertIn("--downloader", cmd_sep)
        self.assertEqual(cmd_sep[-1], url)

        cmd_embed = build_ytdlp_command(url, "out.%(ext)s", "UA", {
            "downloader": "yt-dlp",
            "subtitle_mode": "embed",
            "container": "mp4",
            "hls_mpegts": True,
        })
        self.assertIn("--embed-subs", cmd_embed)
        self.assertIn("--no-hls-use-mpegts", cmd_embed)
        self.assertIn("--remux-video", cmd_embed)

        cmd_none = build_ffmpeg_command(url, Path("out.mkv"), "UA", {
            "downloader": "ffmpeg",
            "subtitle_mode": "none",
            "live_duration_sec": 12,
        }, is_live=True)
        self.assertIn("-sn", cmd_none)
        self.assertIn("-t", cmd_none)

    def test_app_dedup_allows_different_subtitle_variants_of_same_title(self):
        with TemporaryDirectory() as tmp:
            app = StalkerApp()
            j1 = DownloadJob("Movie", "https://example.invalid/m.mp4", Path(tmp),
                             options={"downloader": "yt-dlp", "subtitle_mode": "none"},
                             variant_tag="ytdlp_subs-none")
            j2 = DownloadJob("Movie", "https://example.invalid/m.mp4", Path(tmp),
                             options={"downloader": "yt-dlp", "subtitle_mode": "separate"},
                             variant_tag="ytdlp_subs-separate")
            with patch.object(app, "_run_downloads"):
                self.assertEqual(app.enqueue_downloads([j1, j1, j2]), 2)

    def test_ffmpeg_separate_and_none_on_real_synthetic_mkv(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            srt = root / "in.srt"
            srt.write_text("1\n00:00:00,000 --> 00:00:00,500\nHello test\n", encoding="utf-8")
            src = root / "source.mkv"
            subprocess.run([
                "ffmpeg", "-v", "error", "-y",
                "-f", "lavfi", "-i", "testsrc=duration=0.6:size=160x90:rate=10",
                "-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo",
                "-i", str(srt),
                "-t", "0.6", "-map", "0:v", "-map", "1:a", "-map", "2:s",
                "-c:v", "libx264", "-c:a", "aac", "-c:s", "srt",
                "-metadata:s:s:0", "language=eng", str(src),
            ], check=True)

            probed = probe_stream(str(src))
            self.assertTrue(probed["has_embedded_subs"])

            out_sep = root / "out_sep"
            out_none = root / "out_none"
            with patch("media_hub_tui.download_manager.Path.cwd", return_value=root), patch(
                "media_hub_tui.download_manager.load_config", return_value={},
            ):
                job_sep = DownloadJob(
                    "Sample", str(src), out_sep,
                    options={"downloader": "ffmpeg", "subtitle_mode": "separate", "container": "mkv", "sub_format": "srt"},
                    variant_tag="sep",
                )
                job_sep.run()
                self.assertEqual(job_sep.status, "done", job_sep.error_msg)
                sep_video = out_sep / "Sample [sep].mkv"
                sep_srt = out_sep / "Sample [sep].track0.eng.srt"
                self.assertTrue(sep_video.is_file())
                self.assertTrue(sep_srt.is_file())
                self.assertIn("Hello test", sep_srt.read_text(encoding="utf-8"))
                self.assertFalse(probe_stream(str(sep_video))["has_embedded_subs"])

                job_none = DownloadJob(
                    "Sample", str(src), out_none,
                    options={"downloader": "ffmpeg", "subtitle_mode": "none", "container": "mkv"},
                    variant_tag="none",
                )
                job_none.run()
                self.assertEqual(job_none.status, "done", job_none.error_msg)
                none_video = out_none / "Sample [none].mkv"
                self.assertFalse(probe_stream(str(none_video))["has_embedded_subs"])
                self.assertEqual(list(out_none.glob("*.srt")), [])

    def test_external_portal_subtitles_saved_in_separate_and_skipped_in_none(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            fake_sub_resp = SimpleNamespace(status_code=200, content=b"1\n00:00:00,000 --> 00:00:01,000\nSub line\n")

            class _PopenCtx:
                def __init__(self, proc):
                    self.proc = proc

                def __enter__(self):
                    return self.proc

                def __exit__(self, *args):
                    return False

            def fake_popen(cmd, **kwargs):
                out_arg = cmd[cmd.index("-o") + 1]
                Path(out_arg.replace("%(ext)s", "mp4")).write_bytes(b"video")
                return _PopenCtx(Mock(returncode=0, stdout=[]))

            with (
                patch("media_hub_tui.download_manager.Path.cwd", return_value=root),
                patch("media_hub_tui.download_manager.load_config", return_value={}),
                patch("media_hub_tui.download_manager.subprocess.Popen", side_effect=fake_popen),
                patch("media_hub_tui.download_manager.probe_stream", return_value={"streams": [], "has_embedded_subs": False, "has_closed_captions": False}),
                patch("media_hub_tui.download_manager.requests.get", return_value=fake_sub_resp),
            ):
                subs = ({"url": "https://cdn.example.invalid/en.srt", "lang": "en", "label": "English"},)
                j_sep = DownloadJob(
                    "Movie", "https://cdn.example.invalid/movie.mp4", root / "d1",
                    options={"downloader": "yt-dlp", "subtitle_mode": "separate"},
                    subtitles=subs, variant_tag="sep",
                )
                j_sep.run()
                self.assertEqual(j_sep.status, "done")
                self.assertTrue((root / "d1" / "Movie [sep].portal.1.en.srt").is_file())

                j_none = DownloadJob(
                    "Movie", "https://cdn.example.invalid/movie.mp4", root / "d2",
                    options={"downloader": "yt-dlp", "subtitle_mode": "none"},
                    subtitles=subs, variant_tag="none",
                )
                j_none.run()
                self.assertEqual(j_none.status, "done")
                self.assertEqual(list((root / "d2").glob("*.srt")), [])


class DownloadOptionsUITests(IsolatedAsyncioTestCase):
    async def test_detail_screen_configures_options_and_enables_live_download(self):
        channel = {"id": "42", "channel_id": "42", "name": "Live News", "item_type": "channel", "cmd": "ffrt http:///ch/42"}
        portal = Mock(media_user_agent="UA-Test")
        portal.get_stream_link.return_value = "https://media.example.invalid/live.m3u8"
        app = StalkerApp()
        app.enqueue_downloads = Mock(return_value=1)

        with TemporaryDirectory() as tmp, patch(
            "media_hub_tui.screens.detail_screen.load_download_options",
            return_value=dict(tui_config.DEFAULT_DOWNLOAD_OPTIONS),
        ), patch("media_hub_tui.screens.detail_screen.load_config", return_value={"media_player": "mpv", "download_dir": tmp}):
            async with app.run_test(size=(110, 48)) as pilot:
                detail = DetailScreen(channel, ORIGIN, MAC, portal=portal)
                await app.push_screen(detail)
                await pilot.pause()
                self.assertTrue(detail.query_one("#btn-download", Button).display)
                detail._set_stream_url("https://media.example.invalid/live.m3u8")
                detail.action_configure_download()
                await pilot.pause()
                opts_screen = app.screen
                self.assertIsInstance(opts_screen, DownloadOptionsScreen)
                opts_screen.query_one("#dl-downloader", Select).value = "ffmpeg"
                opts_screen.query_one("#dl-subtitle-mode", Select).value = "none"
                opts_screen.query_one("#dl-container", Select).value = "mkv"
                opts_screen.query_one("#dl-portal-flag", Switch).value = True
                opts_screen.query_one("#dl-live-duration", Input).value = "10"
                opts_screen.on_use_once()
                await pilot.pause()
                self.assertIn("ffmpeg", str(detail.query_one("#dl-options-summary", Static).content))
                detail.on_download_pressed()
                await pilot.pause()
                detail.query_one("#format-list").index = 0
                detail.on_start_download()
                job, = app.enqueue_downloads.call_args.args[0]
                self.assertTrue(job.is_live)
                self.assertEqual(job.options["downloader"], "ffmpeg")
                self.assertEqual(job.options["subtitle_mode"], "none")
                self.assertEqual(job.variant_tag, options_tag(job.options))

                await app.push_screen(DownloadsScreen())
                await pilot.pause()

    async def test_detail_screen_probe_tracks_displays_streams_and_portal_subs(self):
        vod = {"id": "99", "movie_id": "99", "name": "Test Movie", "item_type": "vod"}
        portal = Mock(media_user_agent="UA-Test")
        portal.profile_subtitle_settings.return_value = {"always_enabled_subtitles": "1"}
        app = StalkerApp()
        probe_payload = {
            "format_name": "mov,mp4",
            "has_embedded_subs": True,
            "has_closed_captions": True,
            "hls": None,
            "error": "",
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "h264", "language": "und", "title": "", "closed_captions": True},
                {"index": 1, "codec_type": "subtitle", "codec_name": "mov_text", "language": "eng", "title": "English", "closed_captions": False},
            ],
        }
        with patch(
            "media_hub_tui.screens.detail_screen.load_download_options",
            return_value=dict(tui_config.DEFAULT_DOWNLOAD_OPTIONS),
        ), patch("media_hub_tui.screens.detail_screen.load_config", return_value={"media_player": "mpv", "download_dir": "./downloads"}), patch.object(
            DetailScreen, "resolve_stream",
        ):
            async with app.run_test(size=(110, 48)) as pilot:
                detail = DetailScreen(vod, ORIGIN, MAC, portal=portal)
                await app.push_screen(detail)
                await pilot.pause()
                link = PlaybackLink(
                    "https://media.example.invalid/m.mp4", "ffmpeg https://media.example.invalid/m.mp4",
                    subtitles=({"url": "https://cdn.example.invalid/en.srt", "lang": "en", "label": "English"},),
                )
                detail._set_stream_url(link.url, playback_link=link)
                detail._show_probe_result(probe_payload)
                await pilot.pause()
                text = str(detail.query_one("#probe-output", Static).content)
                self.assertIn("Portal create_link subtitles (1): en", text)
                self.assertIn("mov_text [eng] (English)", text)
                self.assertIn("[CEA-608/708 CC]", text)
