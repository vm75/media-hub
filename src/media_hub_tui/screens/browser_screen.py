"""Browser screen: main navigation with Live TV / VOD / Series tabs."""

from __future__ import annotations

import logging
import threading
from dataclasses import dataclass, field
from time import monotonic

from rich.text import Text
from textual import on, work
from textual.app import ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal, Vertical, ScrollableContainer, Center
from textual.screen import Screen, ModalScreen
from textual.widgets import (
    Input,
    Button,
    Footer,
    Header,
    Label,
    ListItem,
    ListView,
    OptionList,
    Static,
    TabbedContent,
    TabPane,
)

from textual.widgets.option_list import Option

from media_hub_tui.catalog_cache import CatalogCache, catalog_rows, item_key
from media_hub_tui.config import load_config, make_portal
from media_hub_tui.favorites import favorite_key
from media_hub_tui.lib.stalker import StalkerPortalError, enabled_flag
from media_hub_tui.lib.stbemu import StbEmuMag520Portal
from media_hub_tui.screens.downloads_screen import DownloadsScreen

logger = logging.getLogger(__name__)
CATEGORY_TABS = {
    "tab-live": ("Live TV", "live-cat-list", "get_itv_categories"),
    "tab-vod": ("VOD", "vod-cat-list", "get_vod_categories"),
    "tab-series": ("Series", "series-cat-list", "get_series_categories"),
}


CONTENT_TABS = {
    "tab-live": ("IPTV", "live-content-list", "get_channels_page"),
    "tab-vod": ("VOD", "vod-content-list", "get_vod_page"),
    "tab-series": ("Series", "series-content-list", "get_series_page"),
}
TAB_FOR_TYPE = {kind: tab for tab, (kind, _, _) in CONTENT_TABS.items()}


@dataclass
class CatalogView:
    tab: str
    category_id: str
    search: str = ""
    favorites: bool = False
    pages: list[list[dict]] = field(default_factory=list)
    total: int = 0
    loading: bool = False
    fresh: bool = False
    cancelled: threading.Event = field(default_factory=threading.Event, repr=False)

    @property
    def key(self):
        return ("content", self.tab, self.category_id, self.search, self.favorites)


class CategoryItem(ListItem):
    """A ListItem that holds category data."""

    def __init__(self, category: dict) -> None:
        super().__init__(Label(str(category["name"]), markup=False))
        self.category = category


class ContentItem(Option):
    """A selectable catalog row without a widget per title."""

    def __init__(self, item: dict, page: int = 1, favorite: bool = False) -> None:
        super().__init__(self.label(item, favorite))
        self.item = item
        self.page = page

    @staticmethod
    def label(item, favorite):
        name = item.get("name") or item.get("title") or "(unknown)"
        return Text(f"♥ {name}" if favorite else str(name))


class SearchScreen(ModalScreen[str]):
    CSS = """
    SearchScreen {
        align: center middle;
        background: $background 50%;
    }
    #search-panel {
        width: 60;
        height: auto;
        border: round $accent;
        padding: 2;
        background: $surface;
    }
    """
    def compose(self) -> ComposeResult:
        with Center():
            with Vertical(id="search-panel"):
                yield Label("Search Query:")
                yield Input(placeholder="Type to search...", id="search-input")

    def on_mount(self) -> None:
        self.query_one(Input).focus()

    @on(Input.Submitted)
    def on_submit(self, event: Input.Submitted) -> None:
        self.dismiss(event.value.strip())


class BrowserScreen(Screen):
    """Main browsing screen with tabbed Live TV / VOD / Series navigation."""

    BINDINGS = [
        Binding("d", "show_downloads", "Downloads"),
        Binding("o", "show_download_options", "Download opts"),
        Binding("f", "toggle_favorite", "♥ Toggle favourite"),
        Binding("r", "reload_categories", "Refresh catalog"),
        Binding("s", "show_setup", "Settings"),
        Binding("q", "app.quit", "Quit"),
    ]

    CSS = """
    BrowserScreen {
        layout: vertical;
    }
    #main-area {
        height: 1fr;
    }
    #left-panel {
        width: 30%;
        border-right: solid $accent;
    }
    #right-panel {
        width: 1fr;
    }
    #panel-title {
        background: $accent;
        color: $background;
        padding: 0 1;
        text-style: bold;
    }
    ListView {
        height: 1fr;
    }
    OptionList {
        height: 1fr;
        border: none;
        padding: 0;
    }
    #empty-label {
        color: $text-muted;
        margin: 2 4;
    }
    #status-bar {
        height: 1;
        background: $surface;
        color: $text-muted;
        padding: 0 1;
    }
    """

    def __init__(self, portal_url: str, mac: str, portal=None, config=None, cache=None) -> None:
        super().__init__()
        self.portal_url = portal_url
        self.mac = mac
        self._portal = portal
        self._config = config if config is not None else load_config()
        self.cache = cache if cache is not None else CatalogCache(portal_url, mac, self._config)
        self._favorite_ids_by_tab: dict[str, set[str]] = {}
        self._updated_favorites: dict[tuple[str, str], bool] = {}
        self._portal_favorite_pending = False
        self._portal_lock = threading.Lock()
        self._watchdog = None
        self._views: dict[str, CatalogView] = {}
        self._cached_tabs: set[str] = set()
        self._cache_ready = False
        self._opening_channel = 0
        self._loaded_tabs: set[str] = set()
        self._loading_tabs: set[str] = set()

    def _get_portal(self):
        with self._portal_lock:
            if self._portal is None:
                self._portal = make_portal(self.portal_url, self.mac, self._config)
            return self._portal

    def _start_watchdog(self):
        if self._watchdog is None and self.is_mounted:
            self._watchdog = self.set_interval(60, self._poll_portal)

    @work(thread=True, exclusive=True, group="portal-watchdog")
    def _poll_portal(self):
        try:
            self._portal.poll_events()
        except Exception:
            # The next interval or a foreground request can recover the session.
            return

    def on_unmount(self):
        for view in self._views.values():
            view.cancelled.set()
        if self._watchdog is not None:
            self._watchdog.stop()

    def compose(self) -> ComposeResult:
        yield Header(show_clock=True)
        with TabbedContent(id="tabs"):
            with TabPane("📺  Live TV", id="tab-live"):
                with Horizontal(id="main-area"):
                    with Vertical(id="left-panel"):
                        yield Static("Categories", id="panel-title")
                        yield ListView(id="live-cat-list")
                    with Vertical(id="right-panel"):
                        yield Static("Channels", id="panel-title")
                        yield OptionList(id="live-content-list")
            with TabPane("🎬  VOD", id="tab-vod"):
                with Horizontal(id="main-area"):
                    with Vertical(id="left-panel"):
                        yield Static("Categories", id="panel-title")
                        yield ListView(id="vod-cat-list")
                    with Vertical(id="right-panel"):
                        yield Static("Movies", id="panel-title")
                        yield OptionList(id="vod-content-list")
            with TabPane("📺  Series", id="tab-series"):
                with Horizontal(id="main-area"):
                    with Vertical(id="left-panel"):
                        yield Static("Categories", id="panel-title")
                        yield ListView(id="series-cat-list")
                    with Vertical(id="right-panel"):
                        yield Static("Shows", id="panel-title")
                        yield OptionList(id="series-content-list")
        yield Static("Loading…", id="status-bar", markup=False)
        yield Footer()

    def on_mount(self) -> None:
        for tab, (_, list_id, _) in CATEGORY_TABS.items():
            favorites = CatalogView(tab, "*", favorites=True)
            self._restore_content(favorites)
            if favorites.pages:
                self._remember_favorite_ids(favorites)
            selection = self.cache.read(("selection", tab))
            if isinstance(selection, dict):
                view = CatalogView(
                    tab, str(selection.get("category_id", "")),
                    favorites=selection.get("favorites") is True or selection.get("local_favorites") is True,
                )
                self._restore_content(view)
                if view.pages or view.favorites:
                    self._views[tab] = view
                    self._render_catalog_view(view)
            categories = self.cache.read(("categories", tab))
            if isinstance(categories, list):
                self._cached_tabs.add(tab)
            self._populate_categories(list_id, categories if isinstance(categories, list) else [])
        tabs = self.query_one("#tabs", TabbedContent)
        previous = self.cache.read(("active-tab",))
        if isinstance(previous, str) and previous in CATEGORY_TABS:
            tabs.active = previous
        self._cache_ready = True
        # Give Textual a turn to mount and paint the cached widgets first.
        self.call_after_refresh(self._queue_categories, tabs.active)

    def _active_tab(self):
        return self.query_one("#tabs", TabbedContent).active

    @on(TabbedContent.TabActivated)
    def on_tab_activated(self, event: TabbedContent.TabActivated) -> None:
        if self._cache_ready and event.pane.id == self._active_tab():
            self._opening_channel += 1
            self.cache.write(("active-tab",), event.pane.id)
            self._queue_categories(event.pane.id)

    def action_reload_categories(self) -> None:
        tab = self._active_tab()
        self._loaded_tabs.discard(tab)
        if view := self._views.get(tab):
            view.fresh = False
        self._queue_categories(tab)

    def _queue_categories(self, tab):
        if tab not in CATEGORY_TABS or tab in self._loading_tabs:
            return
        if tab in self._loaded_tabs:
            if (view := self._views.get(tab)) is not None and view.loading:
                detail = " Showing cached results." if view.pages else ""
                self._set_status(f"Loading the full list…{detail}")
            elif not self._refresh_visible_view(tab) and view is not None:
                self._show_title_count(tab)
            return
        self._loading_tabs.add(tab)
        if tab == self._active_tab():
            label = CATEGORY_TABS[tab][0]
            if tab in self._cached_tabs or tab in self._views:
                self._set_status(f"Showing cached {label} while refreshing…")
            else:
                self._set_status(f"Loading {label} categories…")
        self.load_categories(tab)

    @work(thread=True)
    def load_categories(self, tab):
        label, _, method = CATEGORY_TABS[tab]
        try:
            portal = self._get_portal()
            if tab == "tab-live" and not isinstance(portal, StbEmuMag520Portal):
                portal.handshake()
                portal.get_profile()
            categories = getattr(portal, method)()
            if tab == "tab-live" and isinstance(portal, StbEmuMag520Portal):
                self.app.call_from_thread(self._start_watchdog)
        except StalkerPortalError as error:
            logger.warning("%s categories failed: %s", label, error)
            self.app.call_from_thread(self._finish_categories, tab, None, str(error))
        except Exception as error:
            logger.warning("%s categories failed (%s).", label, type(error).__name__)
            self.app.call_from_thread(self._finish_categories, tab, None, "Could not load portal data.")
        else:
            self.app.call_from_thread(self._finish_categories, tab, categories)

    def _finish_categories(self, tab, categories, error=""):
        self._loading_tabs.discard(tab)
        label, list_id, _ = CATEGORY_TABS[tab]
        if categories is None:
            if tab == self._active_tab():
                detail = " Showing cached results." if tab in self._cached_tabs or tab in self._views else ""
                self._set_status(f"{label}: {error}{detail} Press r to retry.")
            return
        self._loaded_tabs.add(tab)
        self._cached_tabs.add(tab)
        self.cache.write(("categories", tab), catalog_rows(categories))
        self._populate_categories(list_id, categories)
        if tab == self._active_tab() and not self._refresh_visible_view(tab):
            self._set_status(f"Loaded {len(categories)} categories.")

    def _refresh_visible_view(self, tab):
        view = self._views.get(tab)
        if view is not None and not view.fresh and not view.loading:
            self._request_content(view)
            return True
        return view is not None and view.loading

    @staticmethod
    def _category_key(category):
        return category.get("virtual"), str(category.get("category_id"))

    def _populate_categories(self, list_id: str, categories: list) -> None:
        tab = next(tab for tab, (_, widget_id, _) in CATEGORY_TABS.items() if widget_id == list_id)
        cat_type = CONTENT_TABS[tab][0]
        rows = [
            {"name": "🔍 Search...", "category_type": cat_type, "virtual": "search", "category_id": "*"},
            {"name": "♥ Favourites", "category_type": cat_type, "virtual": "fav", "category_id": "*"},
        ]
        categories = [row for row in categories if isinstance(row, dict) and row.get("name") and "category_id" in row]
        if cat_type == "Series" and not any(str(cat["category_id"]) == "*" for cat in categories):
            rows.append({"name": "All series", "category_type": "Series", "category_id": "*"})
        rows.extend(categories)
        listing = self.query_one(f"#{list_id}", ListView)
        if [child.category for child in listing.children if isinstance(child, CategoryItem)] == rows:
            return
        selected = listing.highlighted_child
        key = self._category_key(selected.category) if isinstance(selected, CategoryItem) else None
        if key is None and (view := self._views.get(tab)) is not None:
            virtual = "fav" if view.favorites else None
            key = (virtual, view.category_id)
        index = next((i for i, row in enumerate(rows) if self._category_key(row) == key), listing.index)
        listing.clear()
        listing.extend(CategoryItem(row) for row in rows)
        if index is not None:
            self.call_after_refresh(self._select_index, listing, index)

    @staticmethod
    def _select_index(listing, index):
        if listing.is_mounted and listing.children:
            listing.index = min(index, len(listing.children) - 1)

    def _set_status(self, msg: str) -> None:
        self.query_one("#status-bar", Static).update(msg)

    # ------------------------------------------------------------------ #
    # Category selection → load content                                   #
    # ------------------------------------------------------------------ #

    @on(ListView.Selected)
    def on_list_selected(self, event: ListView.Selected) -> None:
        if isinstance(event.item, CategoryItem):
            self._on_category_selected(event.item.category)

    @on(OptionList.OptionSelected)
    def on_content_selected(self, event: OptionList.OptionSelected) -> None:
        item = event.option
        if not isinstance(item, ContentItem):
            return
        view = self._views.get(self._active_tab())
        if view is None or event.option_list.id != CONTENT_TABS[view.tab][1]:
            return
        self._opening_channel += 1
        if item.item.get("item_type") == "channel" and not item.item.get("cmd"):
            self._set_status("Resolving the channel from the portal…")
            self._reload_channel(view, item.page, item_key(item.item), self._opening_channel)
        else:
            self._on_content_selected(item.item)

    def _on_category_selected(self, category: dict) -> None:
        tab = TAB_FOR_TYPE.get(category.get("category_type"))
        if tab is None:
            return
        if category.get("virtual") == "search":
            def check_search(query: str | None) -> None:
                if query:
                    self._open_listing(CatalogView(tab, "*", search=query))

            self.app.push_screen(SearchScreen(), check_search)
            return

        virtual = category.get("virtual")
        self._open_listing(CatalogView(tab, str(category["category_id"]), favorites=virtual == "fav"))

    def _restore_content(self, view):
        snapshot = self.cache.read(view.key)
        if not isinstance(snapshot, dict):
            return
        pages, total = snapshot.get("pages"), snapshot.get("total")
        if isinstance(total, int) and total >= 0 and isinstance(pages, list) and all(
            isinstance(page, list) and all(isinstance(item, dict) for item in page) for page in pages
        ):
            view.pages, view.total = pages, total

    def _open_listing(self, view):
        previous = self._views.get(view.tab)
        if previous is not None and previous.key == view.key:
            self._request_content(previous)
            return
        if previous is not None:
            previous.cancelled.set()
        self._opening_channel += 1
        self._restore_content(view)
        self._views[view.tab] = view
        self._render_catalog_view(view)
        self._remember_listing(view)
        self._request_content(view)

    def _remember_listing(self, view):
        if (view.pages or view.favorites) and not view.search and self._views.get(view.tab) is view:
            self.cache.write(("selection", view.tab), {
                "category_id": view.category_id, "favorites": view.favorites,
            })

    def _request_content(self, view):
        if view.loading or self._views.get(view.tab) is not view:
            return
        view.loading = True
        if view.tab == self._active_tab():
            detail = " Showing cached results." if view.pages else ""
            self._set_status(f"Loading the full list…{detail}")
        self._load_content_async(view)

    def _fetch_content_page(self, view, page_number):
        portal = self._get_portal()
        method = CONTENT_TABS[view.tab][2]
        return getattr(portal, method)(
            view.category_id, page_number=page_number, search_query=view.search, fav=view.favorites,
        )

    @work(thread=True)
    def _load_content_async(self, view):
        pages = []
        number = 1
        total = 1
        last_update = 0.0
        try:
            while number <= total and not view.cancelled.is_set():
                items, reported_total = self._fetch_content_page(view, number)
                if not isinstance(items, list) or not isinstance(reported_total, int) or reported_total < 0:
                    raise StalkerPortalError("Portal returned an invalid catalog page.")
                if number == 1:
                    total = max(1, reported_total)
                elif reported_total == 0:
                    # Some portals return an empty zero-total reply just past the last page.
                    total = number if items else number - 1
                else:
                    total = min(total, reported_total)
                if number <= total:
                    pages.append(items)
                else:
                    pages = pages[:total]
                now = monotonic()
                if number < total and now - last_update >= 0.25 and not view.cancelled.is_set():
                    self.app.call_from_thread(self._show_content_progress, view, number, total)
                    last_update = now
                number += 1
        except StalkerPortalError as exc:
            if not view.cancelled.is_set():
                self.app.call_from_thread(self._finish_content, view, None, 0, str(exc))
        except Exception as exc:
            if not view.cancelled.is_set():
                logger.warning("Catalog refresh failed (%s).", type(exc).__name__)
                self.app.call_from_thread(self._finish_content, view, None, 0, "Could not load catalog data.")
        else:
            if not view.cancelled.is_set():
                self.app.call_from_thread(self._finish_content, view, pages, total)

    def _show_content_progress(self, view, complete, total):
        if view is self._views.get(view.tab) and view.loading and view.tab == self._active_tab():
            detail = " Showing cached results." if view.pages else ""
            self._set_status(f"Loading the full list… {complete:,}/{total:,} batches.{detail}")

    def _finish_content(self, view, pages, total, error=""):
        view.loading = False
        if self._views.get(view.tab) is not view:
            return
        if pages is None:
            if view.tab == self._active_tab():
                detail = " Showing cached results." if view.pages else ""
                self._set_status(f"{error}{detail} Press r to retry.")
            return
        view.fresh = True
        changed = view.pages != pages
        view.pages, view.total = pages, total
        self._cache_view(view)
        self._remember_listing(view)
        if view.favorites:
            self._remember_favorite_ids(view)
        if changed:
            self._render_catalog_view(view)
        if view.tab == self._active_tab():
            self._show_title_count(view.tab)

    def _show_title_count(self, tab):
        count = self.query_one(f"#{CONTENT_TABS[tab][1]}", OptionList).option_count
        self._set_status(f"Loaded {count:,} titles." if count else "No titles returned by the portal.")

    def _render_catalog_view(self, view):
        listing = self.query_one(f"#{CONTENT_TABS[view.tab][1]}", OptionList)
        index = listing.highlighted
        selected = listing.get_option_at_index(index) if index is not None and index < listing.option_count else None
        key_for_row = favorite_key if view.favorites else item_key
        selection = key_for_row(selected.item) if isinstance(selected, ContentItem) else None
        rows = []
        seen = set()
        for page_number, page in enumerate(view.pages, start=1):
            for item in page:
                key = key_for_row(item)
                if key is None or key in seen:
                    continue
                seen.add(key)
                if key == selection:
                    index = len(rows)
                rows.append(ContentItem(item, page_number, view.favorites or self._is_favorite(view.tab, item)))
        listing.clear_options()
        listing.add_options(rows)
        if rows:
            listing.highlighted = min(index if index is not None else 0, len(rows) - 1)

    def _cache_view(self, view):
        self.cache.write(view.key, {"pages": [catalog_rows(page) for page in view.pages], "total": view.total})

    def _remember_favorite_ids(self, view):
        self._favorite_ids_by_tab[view.tab] = {
            key[1] for page in view.pages for item in page if (key := favorite_key(item)) is not None
        }

    def _is_favorite(self, tab, item):
        key = favorite_key(item)
        if key is None:
            return False
        if tab in self._favorite_ids_by_tab:
            return key[1] in self._favorite_ids_by_tab[tab]
        return self._updated_favorites.get(key, enabled_flag(item.get("fav")))

    def _selected_content(self):
        view = self._views.get(self._active_tab())
        if view is None:
            return None
        listing = self.query_one(f"#{CONTENT_TABS[view.tab][1]}", OptionList)
        if listing.highlighted is None:
            return None
        option = listing.get_option_at_index(listing.highlighted)
        return option.item if isinstance(option, ContentItem) else None

    def action_toggle_favorite(self):
        item = self._selected_content()
        if item is None:
            self._set_status("Highlight a channel, movie, or series first.")
            return
        self._toggle_favorite(item)

    def _toggle_favorite(self, item, on_complete=None):
        key = favorite_key(item)
        if key is None:
            self._set_status("This item has no portal favourite ID.")
            return
        if self._portal_favorite_pending:
            return
        self._portal_favorite_pending = True
        self._set_status("Updating portal favourites…")
        self._write_portal_favorite(self._active_tab(), item, key, on_complete)

    @work(thread=True)
    def _write_portal_favorite(self, tab, item, key, on_complete):
        try:
            portal = self._get_portal()
            toggle = portal.toggle_portal_favorite if key[0] == "itv" else portal.toggle_vod_favorite
            added, ids = toggle(key[1])
        except StalkerPortalError as error:
            self.app.call_from_thread(self._portal_favorite_finished, tab, item, key, on_complete, error=str(error))
        except Exception:
            self.app.call_from_thread(
                self._portal_favorite_finished, tab, item, key, on_complete, error="Could not update portal favorites.",
            )
        else:
            self.app.call_from_thread(self._portal_favorite_finished, tab, item, key, on_complete, added, ids)

    def _portal_favorite_finished(self, tab, item, key, on_complete, added=None, ids=None, error=""):
        self._portal_favorite_pending = False
        if error:
            self._set_status(error)
            if on_complete is not None:
                on_complete(None, error)
            return

        verified_ids = set(ids)
        self._updated_favorites[key] = added
        affected_tabs = ("tab-live",) if key[0] == "itv" else ("tab-vod", "tab-series")
        for affected_tab in affected_tabs:
            view = self._views.get(affected_tab)
            favorites = CatalogView(affected_tab, "*", favorites=True)
            if view is not None and view.favorites:
                view.cancelled.set()
                favorites.pages, favorites.total = view.pages, view.total
                self._views[affected_tab] = favorites
            else:
                self._restore_content(favorites)
            if favorites.pages:
                favorites.pages = [
                    [row for row in page if (target := favorite_key(row)) and target[1] in verified_ids]
                    for page in favorites.pages
                ]
                if added and affected_tab == tab and not any(
                    favorite_key(row) == key for page in favorites.pages for row in page
                ):
                    favorites.pages[0].append(item)
                self._cache_view(favorites)
                self._remember_favorite_ids(favorites)
            if view is not None:
                visible = self._views[affected_tab]
                self._render_catalog_view(visible)
                if visible.favorites and affected_tab == self._active_tab():
                    self._request_content(visible)
        message = "Added to portal favorites." if added else "Removed from portal favorites."
        self._set_status(message)
        if on_complete is not None:
            on_complete(added, message)

    @work(thread=True)
    def _reload_channel(self, view, page_number, key, generation):
        try:
            if view.favorites:
                item = self._get_portal().get_channel_by_id(key)
            else:
                items, _ = self._fetch_content_page(view, page_number)
                item = next((item for item in items if item_key(item) == key and item.get("cmd")), None)
        except Exception:
            item = None
        self.app.call_from_thread(self._open_reloaded_channel, view, generation, item)

    def _open_reloaded_channel(self, view, generation, item):
        if self.app.screen is not self or self._opening_channel != generation or self._views.get(view.tab) is not view:
            return
        if item is None or not item.get("cmd"):
            self._set_status("Could not get a current playback command for that channel. Press r to refresh.")
        else:
            self._on_content_selected(item)

    # ------------------------------------------------------------------ #
    # Content selection → detail screen                                   #
    # ------------------------------------------------------------------ #

    def _on_content_selected(self, item: dict) -> None:
        from media_hub_tui.screens.detail_screen import DetailScreen
        from media_hub_tui.screens.series_screen import SeriesScreen

        portal = self._get_portal()
        if item.get("item_type") == "series" or enabled_flag(item.get("is_series")):
            self.app.push_screen(SeriesScreen(portal, item, cache=self.cache))
        else:
            self.app.push_screen(DetailScreen(
                item=item, portal_url=self.portal_url, mac=self.mac,
                portal=portal if isinstance(portal, StbEmuMag520Portal) else None,
                toggle_favorite=self._toggle_favorite, favorite=self._is_favorite(self._active_tab(), item),
            ))

    # ------------------------------------------------------------------ #
    # Actions                                                             #
    # ------------------------------------------------------------------ #

    def action_show_downloads(self) -> None:
        self.app.push_screen(DownloadsScreen())

    def action_show_download_options(self) -> None:
        from media_hub_tui.screens.download_options_screen import DownloadOptionsScreen  # noqa: PLC0415
        self.app.push_screen(DownloadOptionsScreen())

    def action_show_setup(self) -> None:
        from media_hub_tui.screens.setup_screen import SetupScreen  # noqa: PLC0415
        self.app.push_screen(SetupScreen())
