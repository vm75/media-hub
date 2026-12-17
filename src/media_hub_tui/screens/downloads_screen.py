"""Downloads screen: shows active download jobs with progress bars."""

from __future__ import annotations

from textual.app import ComposeResult
from textual.binding import Binding
from textual.containers import ScrollableContainer
from textual.screen import Screen
from textual.widgets import Footer, Header, Label, ProgressBar, Static

from media_hub_tui.screens.download_options_screen import DownloadOptionsScreen


class DownloadJobWidget(Static):
    """One row per download job."""

    DEFAULT_CSS = """
    DownloadJobWidget {
        height: auto;
        border: solid $accent;
        padding: 0 1;
        margin-bottom: 1;
    }
    DownloadJobWidget Label {
        text-style: bold;
    }
    DownloadJobWidget ProgressBar {
        margin-top: 0;
    }
    """

    def __init__(self, job) -> None:
        super().__init__()
        self.job = job
        self._last_state = None

    def compose(self) -> ComposeResult:
        yield Label(self.job.title, markup=False)
        yield Static(self.job.summary_label(), id="meta-label", markup=False)
        yield ProgressBar(total=100, show_eta=False, id="pb")
        yield Static("queued", id="status-label", markup=False)

    def on_mount(self) -> None:
        self.refresh_job()

    def refresh_job(self) -> None:
        state = (self.job.status, self.job.progress, self.job.error_msg, self.job.result_note)
        if not self.is_mounted or state == self._last_state:
            return
        self._last_state = state
        pb = self.query_one("#pb", ProgressBar)
        pb.progress = self.job.progress
        status = self.query_one("#status-label", Static)
        icons = {"queued": "⏳", "downloading": "⬇ ", "done": "✅", "error": "❌"}
        icon = icons.get(self.job.status, "")
        msg = f"{icon} {self.job.status}"
        if self.job.status == "downloading":
            msg += f"  {self.job.progress:.1f}%"
        if self.job.result_note:
            msg += f"  ({self.job.result_note})"
        if self.job.error_msg:
            msg += f"  — {self.job.error_msg}"
        status.update(msg)


class DownloadsScreen(Screen):
    """Shows all active/completed download jobs."""

    BINDINGS = [
        Binding("escape", "app.pop_screen", "Back"),
        Binding("o", "configure_download", "Download opts"),
        Binding("r", "refresh_downloads", "Refresh"),
    ]

    CSS = """
    DownloadsScreen {
        layout: vertical;
    }
    #dl-title {
        background: $accent;
        color: $background;
        padding: 0 1;
        text-style: bold;
    }
    #dl-container {
        height: 1fr;
    }
    #empty-msg {
        color: $text-muted;
        margin: 2 4;
    }
    """

    def __init__(self):
        super().__init__()
        self._job_rows: list[DownloadJobWidget] = []

    def compose(self) -> ComposeResult:
        yield Header()
        yield Static("⬇  Downloads", id="dl-title")
        with ScrollableContainer(id="dl-container"):
            yield Static("No downloads yet.", id="empty-msg")
        yield Footer()

    def on_mount(self) -> None:
        self.refresh_downloads()
        self.set_interval(1.0, self.refresh_downloads)

    def action_refresh_downloads(self) -> None:
        self.refresh_downloads()

    def action_configure_download(self) -> None:
        self.app.push_screen(DownloadOptionsScreen())

    def refresh_downloads(self) -> None:
        container = self.query_one("#dl-container", ScrollableContainer)
        jobs = self.app.downloads  # type: ignore[attr-defined]
        if not jobs:
            return
        self.query_one("#empty-msg").display = False
        new_rows = [DownloadJobWidget(job) for job in jobs[len(self._job_rows):]]
        if new_rows:
            container.mount(*new_rows)
            self._job_rows.extend(new_rows)
        for row in self._job_rows:
            row.refresh_job()
