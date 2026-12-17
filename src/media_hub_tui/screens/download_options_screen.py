"""Modal screen to configure download and subtitle testing options."""

from __future__ import annotations

from textual import on
from textual.app import ComposeResult
from textual.binding import Binding
from textual.containers import Center, Horizontal, VerticalScroll
from textual.screen import ModalScreen
from textual.widgets import Button, Input, Label, Select, Static, Switch

from media_hub_tui.config import (
    DEFAULT_DOWNLOAD_OPTIONS,
    load_download_options,
    normalize_download_options,
    save_download_options,
)


class DownloadOptionsScreen(ModalScreen[dict | None]):
    """Configure download backend, subtitle mode, container, and probe flags."""

    BINDINGS = [Binding("escape", "cancel", "Cancel")]

    CSS = """
    DownloadOptionsScreen {
        align: center middle;
        background: $background 60%;
    }
    #dl-opts-panel {
        width: 78;
        max-height: 90%;
        border: round $accent;
        background: $surface;
        padding: 1 3;
    }
    #dl-opts-title {
        text-style: bold;
        color: $accent;
        margin-bottom: 1;
    }
    .row-switch {
        height: auto;
        margin-top: 1;
    }
    .row-switch Label {
        width: 1fr;
        padding-top: 1;
    }
    #dl-opts-actions {
        height: auto;
        margin-top: 2;
    }
    #dl-opts-actions Button {
        margin-right: 1;
    }
    #dl-opts-error {
        color: $error;
        margin-top: 1;
        height: auto;
    }
    """

    def __init__(self, options: dict | None = None) -> None:
        super().__init__()
        self._initial = normalize_download_options(options) if options is not None else load_download_options()

    def compose(self) -> ComposeResult:
        opts = self._initial
        with Center():
            with VerticalScroll(id="dl-opts-panel"):
                yield Static("⚙  Download & Subtitle Test Options", id="dl-opts-title")

                yield Label("Downloader backend")
                yield Select(
                    [
                        ("yt-dlp (HLS/VOD + subtitle flags)", "yt-dlp"),
                        ("ffmpeg (stream copy / extract)", "ffmpeg"),
                        ("Direct HTTP (raw progressive file)", "direct"),
                    ],
                    allow_blank=False,
                    value=opts["downloader"],
                    id="dl-downloader",
                )

                yield Label("Subtitle mode")
                yield Select(
                    [
                        ("Separate sidecar files (with subtitles)", "separate"),
                        ("Embed into container (with subtitles)", "embed"),
                        ("Without subtitles (strip/omit)", "none"),
                        ("Extract CEA-608/708 closed captions", "extract_cc"),
                    ],
                    allow_blank=False,
                    value=opts["subtitle_mode"],
                    id="dl-subtitle-mode",
                )

                yield Label("Subtitle languages (yt-dlp --sub-langs)")
                yield Input(value=opts["sub_langs"], placeholder="all", id="dl-sub-langs")

                yield Label("Subtitle format")
                yield Select(
                    [
                        ("Best / original", "best"),
                        ("SRT (.srt)", "srt"),
                        ("WebVTT (.vtt)", "vtt"),
                        ("ASS (.ass)", "ass"),
                    ],
                    allow_blank=False,
                    value=opts["sub_format"],
                    id="dl-sub-format",
                )

                yield Label("Output container / remux")
                yield Select(
                    [
                        ("Original", "original"),
                        ("MP4 (.mp4)", "mp4"),
                        ("Matroska (.mkv)", "mkv"),
                        ("MPEG-TS (.ts)", "ts"),
                    ],
                    allow_blank=False,
                    value=opts["container"],
                    id="dl-container",
                )

                with Horizontal(classes="row-switch"):
                    yield Label("yt-dlp: --hls-use-mpegts")
                    yield Switch(value=bool(opts["hls_mpegts"]), id="dl-hls-mpegts")

                with Horizontal(classes="row-switch"):
                    yield Label("Stalker create_link: download=1")
                    yield Switch(value=bool(opts["portal_download_flag"]), id="dl-portal-flag")

                yield Label("Live channel capture seconds (0 = unlimited)")
                yield Input(value=str(opts["live_duration_sec"]), placeholder="20", id="dl-live-duration")

                yield Label("Extra CLI args (optional)")
                yield Input(value=opts["extra_args"], placeholder="e.g. --verbose", id="dl-extra-args")

                with Horizontal(id="dl-opts-actions"):
                    yield Button("Save & Apply", variant="primary", id="btn-save-dl-opts")
                    yield Button("Use Once", variant="default", id="btn-once-dl-opts")
                    yield Button("Reset", variant="default", id="btn-reset-dl-opts")
                    yield Button("Cancel", variant="default", id="btn-cancel-dl-opts")
                yield Static("", id="dl-opts-error", markup=False)

    def _collect(self) -> dict:
        live_raw = self.query_one("#dl-live-duration", Input).value.strip() or "0"
        if not live_raw.isdigit():
            raise ValueError("Live capture seconds must be a non-negative integer.")
        return normalize_download_options({
            "downloader": self.query_one("#dl-downloader", Select).value,
            "subtitle_mode": self.query_one("#dl-subtitle-mode", Select).value,
            "sub_langs": self.query_one("#dl-sub-langs", Input).value.strip() or "all",
            "sub_format": self.query_one("#dl-sub-format", Select).value,
            "container": self.query_one("#dl-container", Select).value,
            "hls_mpegts": self.query_one("#dl-hls-mpegts", Switch).value,
            "portal_download_flag": self.query_one("#dl-portal-flag", Switch).value,
            "live_duration_sec": int(live_raw),
            "extra_args": self.query_one("#dl-extra-args", Input).value.strip(),
        })

    def action_cancel(self) -> None:
        self.dismiss(None)

    @on(Button.Pressed, "#btn-cancel-dl-opts")
    def on_cancel(self) -> None:
        self.dismiss(None)

    @on(Button.Pressed, "#btn-reset-dl-opts")
    def on_reset(self) -> None:
        d = DEFAULT_DOWNLOAD_OPTIONS
        self.query_one("#dl-downloader", Select).value = d["downloader"]
        self.query_one("#dl-subtitle-mode", Select).value = d["subtitle_mode"]
        self.query_one("#dl-sub-langs", Input).value = d["sub_langs"]
        self.query_one("#dl-sub-format", Select).value = d["sub_format"]
        self.query_one("#dl-container", Select).value = d["container"]
        self.query_one("#dl-hls-mpegts", Switch).value = bool(d["hls_mpegts"])
        self.query_one("#dl-portal-flag", Switch).value = bool(d["portal_download_flag"])
        self.query_one("#dl-live-duration", Input).value = str(d["live_duration_sec"])
        self.query_one("#dl-extra-args", Input).value = d["extra_args"]
        self.query_one("#dl-opts-error", Static).update("")

    @on(Button.Pressed, "#btn-once-dl-opts")
    def on_use_once(self) -> None:
        try:
            opts = self._collect()
        except ValueError as exc:
            self.query_one("#dl-opts-error", Static).update(str(exc))
            return
        self.dismiss(opts)

    @on(Button.Pressed, "#btn-save-dl-opts")
    def on_save(self) -> None:
        try:
            opts = self._collect()
            saved = save_download_options(opts)
        except (ValueError, OSError) as exc:
            self.query_one("#dl-opts-error", Static).update(str(exc))
            return
        self.dismiss(saved)
