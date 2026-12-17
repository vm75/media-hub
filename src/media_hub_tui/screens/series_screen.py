"""Season and episode navigation for a portal series."""

from pathlib import Path

from textual import on, work
from textual.app import ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal
from textual.screen import Screen
from textual.widgets import Button, Footer, Header, Label, ListItem, ListView, Static

from media_hub_tui.catalog_cache import catalog_rows, item_key
from media_hub_tui.config import load_config, load_download_options
from media_hub_tui.download_manager import episode_download_job, options_tag
from media_hub_tui.lib.stalker import StalkerPortalError
from media_hub_tui.screens.detail_screen import DetailScreen
from media_hub_tui.screens.download_options_screen import DownloadOptionsScreen
from media_hub_tui.screens.downloads_screen import DownloadsScreen


class SeriesEntry(ListItem):
    def __init__(self, item):
        super().__init__(Label(str(item["name"]), markup=False))
        self.item = item


class SeriesScreen(Screen):
    BINDINGS = [
        Binding("escape", "app.pop_screen", "Back"),
        Binding("d", "downloads", "Downloads"),
        Binding("o", "configure_download", "Download opts"),
        Binding("r", "reload", "Reload list"),
    ]

    CSS = """
    SeriesScreen #series-heading {
        padding: 1 2;
        text-style: bold;
    }
    SeriesScreen #series-items {
        height: 1fr;
        margin: 0 2;
    }
    SeriesScreen #series-actions {
        height: auto;
        padding: 0 2;
    }
    SeriesScreen #series-status {
        padding: 0 2;
        height: auto;
        color: $text-muted;
    }
    """

    def __init__(self, portal, series, season=None, cache=None):
        super().__init__()
        self.portal = portal
        self.movie_id = series.get("movie_id") or series.get("video_id") or series.get("id")
        self.series = series
        self.season = season
        self.cache = cache
        self.cache_key = (
            ("episodes", str(self.movie_id), str(season["season_id"]))
            if season else ("seasons", str(self.movie_id))
        )
        self.entries = []
        self.has_snapshot = False
        self.loading = False
        self.preparing = False

    def compose(self) -> ComposeResult:
        series_title = self.series.get("name") or self.series.get("title") or "Series"
        heading = f"{series_title} · {self.season['name']}" if self.season else str(series_title)
        yield Header()
        yield Static(heading, id="series-heading", markup=False)
        yield ListView(id="series-items")
        with Horizontal(id="series-actions"):
            yield Button(
                "Download season" if self.season else "Download whole series",
                id="download-group", variant="primary", disabled=True,
            )
            yield Button("⚙ Download Opts", id="btn-dl-opts")
        yield Static("", id="series-status", markup=False)
        yield Footer()

    def on_mount(self) -> None:
        if self.cache is not None:
            cached = self.cache.read(self.cache_key)
            if isinstance(cached, list):
                valid = [item for item in cached if isinstance(item, dict) and item.get("name")]
                self._show_entries(valid, cached=True)
        self.call_after_refresh(self.action_reload)

    def action_reload(self) -> None:
        if self.loading or self.preparing:
            return
        self.loading = True
        self.query_one("#download-group", Button).disabled = True
        noun = "episodes" if self.season else "seasons"
        self._status(f"Showing cached {noun} while refreshing…" if self.has_snapshot else f"Loading {noun}…")
        self._load_entries()

    @work(thread=True)
    def _load_entries(self):
        try:
            items = self._episodes(self.season) if self.season else self.portal.get_seasons(self.movie_id)
        except StalkerPortalError as error:
            self.app.call_from_thread(self._show_entries, None, str(error))
        except Exception:
            self.app.call_from_thread(self._show_entries, None, "Could not load the portal listing.")
        else:
            self.app.call_from_thread(self._show_entries, items)

    def _episodes(self, season):
        return [
            dict(episode, series_title=self.series.get("name") or self.series.get("title"), season_title=season["name"])
            for episode in self.portal.get_episodes(self.movie_id, season["season_id"])
        ]

    def _show_entries(self, items, error="", cached=False):
        self.loading = False
        if items is None:
            self.query_one("#download-group", Button).disabled = not self.entries
            detail = " Showing cached results." if self.has_snapshot else ""
            self._status(f"{error}{detail} Press r to retry.")
            return
        if self.cache is not None and not cached:
            self.cache.write(self.cache_key, catalog_rows(items))
        self.has_snapshot = True
        if items != self.entries:
            self.entries = items
            listing = self.query_one("#series-items", ListView)
            selected = item_key(listing.highlighted_child.item) if isinstance(listing.highlighted_child, SeriesEntry) else None
            index = next((i for i, item in enumerate(items) if item_key(item) == selected), listing.index)
            listing.clear()
            listing.extend(SeriesEntry(item) for item in items)
            if index is not None:
                self.call_after_refresh(self._restore_selection, listing, index)
        self.query_one("#download-group", Button).disabled = not items
        noun = "episodes" if self.season else "seasons"
        if cached:
            self._status(f"Showing cached {noun}.")
        else:
            self._status(f"{len(items)} {noun}" if items else f"No {noun} returned by the portal.")

    @staticmethod
    def _restore_selection(listing, index):
        if listing.is_mounted and listing.children:
            listing.index = min(index, len(listing.children) - 1)

    @on(ListView.Selected, "#series-items")
    def on_select_entry(self, event: ListView.Selected) -> None:
        if not isinstance(event.item, SeriesEntry):
            return
        if self.season:
            self.app.push_screen(DetailScreen(
                item=event.item.item, portal=self.portal,
                portal_url=self.portal.portal_url, mac=self.portal.mac,
            ))
        else:
            self.app.push_screen(SeriesScreen(self.portal, self.series, season=event.item.item, cache=self.cache))

    @on(Button.Pressed, "#download-group")
    def on_download_group(self) -> None:
        if self.preparing or self.loading or not self.entries:
            return
        self.preparing = True
        self.query_one("#download-group", Button).disabled = True
        self._status("Preparing episode downloads…")
        self._prepare_downloads(list(self.entries))

    @work(thread=True)
    def _prepare_downloads(self, entries):
        try:
            episodes = entries if self.season else [episode for season in entries for episode in self._episodes(season)]
            output_dir = Path(load_config().get("download_dir") or "./downloads").expanduser()
            opts = load_download_options()
            tag = options_tag(opts)
            jobs = [
                episode_download_job(self.portal, episode, output_dir, options=opts, variant_tag=tag)
                for episode in episodes
            ]
        except StalkerPortalError as error:
            self.app.call_from_thread(self._queue_jobs, [], str(error))
        except Exception:
            self.app.call_from_thread(self._queue_jobs, [], "Could not prepare episode downloads.")
        else:
            self.app.call_from_thread(self._queue_jobs, jobs)

    def _queue_jobs(self, jobs, error=""):
        self.preparing = False
        self.query_one("#download-group", Button).disabled = not self.entries
        if error:
            self._status(error)
        elif not jobs:
            self._status("The portal returned no episodes to download.")
        else:
            count = self.app.enqueue_downloads(jobs)
            self._status(f"Queued {count} episode downloads. Press d for Downloads." if count else
                         "These episodes are already queued or completed.")

    def _status(self, text):
        self.query_one("#series-status", Static).update(text)

    @on(Button.Pressed, "#btn-dl-opts")
    def on_dl_opts_pressed(self) -> None:
        self.action_configure_download()

    def action_configure_download(self) -> None:
        self.app.push_screen(DownloadOptionsScreen())

    def action_downloads(self):
        self.app.push_screen(DownloadsScreen())
