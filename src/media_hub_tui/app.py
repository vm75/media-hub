"""Main Textual App class for media-hub-tui."""

from __future__ import annotations

from queue import Queue
from threading import Thread

from textual.app import App, ComposeResult
from textual.message import Message

from media_hub_tui.download_manager import DownloadJob


class StalkerApp(App):
    """Root application. Manages the download job list and global CSS."""

    CSS = """
    App {
        background: $background;
    }
    Header {
        background: $accent-darken-2;
    }
    Footer {
        background: $accent-darken-2;
    }
    """

    TITLE = "Media Hub TUI"
    SUB_TITLE = "IPTV Browser & Downloader"

    class DownloadUpdate(Message):
        """Posted from a download thread when progress changes."""

    def __init__(self) -> None:
        super().__init__()
        self.downloads: list[DownloadJob] = []
        self._download_queue: Queue[DownloadJob] = Queue()
        self._download_worker: Thread | None = None

    def enqueue_downloads(self, jobs: list[DownloadJob]) -> int:
        active = {(job.output_dir, job.dedup_key()) for job in self.downloads if job.status != "error"}
        count = 0
        for job in jobs:
            key = (job.output_dir, job.dedup_key())
            if key in active:
                continue
            active.add(key)
            job._on_update = lambda: self.post_message(self.DownloadUpdate())
            self.downloads.append(job)
            self._download_queue.put(job)
            count += 1
        if count and self._download_worker is None:
            self._download_worker = Thread(target=self._run_downloads, daemon=True)
            self._download_worker.start()
        self.post_message(self.DownloadUpdate())
        return count

    def _run_downloads(self) -> None:
        while True:
            job = self._download_queue.get()
            try:
                job.run()
            except Exception:
                job.status = "error"
                job.error_msg = "Could not run this download."
                self.post_message(self.DownloadUpdate())
            finally:
                self._download_queue.task_done()

    def compose(self) -> ComposeResult:
        # Screens are pushed programmatically from main.py
        return iter([])

    def on_stalker_app_download_update(self, _: "StalkerApp.DownloadUpdate") -> None:
        """Refresh download screen if it's active."""
        from media_hub_tui.screens.downloads_screen import DownloadsScreen  # noqa: PLC0415
        for screen in self.screen_stack:
            if isinstance(screen, DownloadsScreen):
                screen.refresh_downloads()
                break
