"""Offline tests for portal-backed favourites."""

import json
from tempfile import TemporaryDirectory
from unittest import IsolatedAsyncioTestCase, TestCase
from unittest.mock import Mock, patch

import requests
from textual.app import App
from textual.widgets import OptionList

from media_hub_tui.catalog_cache import CatalogCache
from media_hub_tui.favorites import favorite_key
from media_hub_tui.lib.stalker import StalkerPortal, StalkerPortalError
from media_hub_tui.screens.browser_screen import BrowserScreen, CatalogView

PORTAL = "https://portal.example.invalid"
MAC = "02:00:00:00:00:01"
CONFIG = {"portal_mode": "legacy"}
CHANNEL = {"id": 15, "channel_id": "15", "item_type": "channel", "name": "News", "cmd": "ffrt http:///ch/15"}


def response(payload):
    result = requests.Response()
    result.status_code = 200
    result._content = json.dumps({"js": payload}).encode()
    return result


class FavoriteTargetTests(TestCase):
    def test_portal_targets_use_separate_live_and_vod_ids(self):
        series = {"item_type": "series", "movie_id": "7"}
        episode = {"item_type": "episode", "movie_id": "7", "season_id": "1", "episode_id": "7"}
        self.assertEqual(favorite_key(series), ("vod", "7"))
        self.assertEqual(favorite_key({**series, "item_type": "vod", "is_series": 1}), ("vod", "7"))
        self.assertEqual(favorite_key({"item_type": "channel", "id": 7}), ("itv", "7"))
        self.assertIsNone(favorite_key(episode))


class PortalFavoriteTests(TestCase):
    def setUp(self):
        self.portal = StalkerPortal(PORTAL, MAC)
        self.portal.ensure_token = Mock()
        self.portal.session.get = Mock(return_value=response(True))

    def test_add_and_remove_preserve_the_remaining_channel_ids(self):
        self.portal.make_request_with_retries = Mock(side_effect=[
            response([4, "9"]), response([4, "9", 15]),
            response([4, "9", 15]), response([4, 9]),
            response([15]), response([]),
        ])
        self.assertEqual(self.portal.toggle_portal_favorite(15), (True, ["4", "9", "15"]))
        self.assertEqual(self.portal.toggle_portal_favorite(15), (False, ["4", "9"]))
        self.assertEqual(self.portal.toggle_portal_favorite(15), (False, []))
        requests = [call.kwargs for call in self.portal.session.get.call_args_list]
        self.assertEqual([request["params"]["fav_ch"] for request in requests], ["4,9,15", "4,9", ""])
        self.assertTrue(all(request["params"]["action"] == "set_fav" for request in requests))
        self.assertTrue(all(not request["allow_redirects"] for request in requests))

    def test_never_writes_after_an_invalid_read(self):
        self.portal.make_request_with_retries = Mock(return_value=response(False))
        with self.assertRaises(StalkerPortalError):
            self.portal.toggle_portal_favorite(15)
        self.portal.session.get.assert_not_called()

    def test_unconfirmed_write_is_reported_without_a_second_write(self):
        self.portal.make_request_with_retries = Mock(side_effect=[response([4]), response([4])])
        with self.assertRaisesRegex(StalkerPortalError, "did not confirm"):
            self.portal.toggle_portal_favorite(15)
        self.portal.session.get.assert_called_once()


    def test_vod_favorites_write_one_title_and_verify_all_pages(self):
        movie = {"id": 4, "fav": 1}
        series = {"id": 15, "fav": 1, "is_series": 1}

        def page(total, *rows):
            return response({"total_items": total, "max_page_items": 1, "data": list(rows)})

        self.portal.make_request_with_retries = Mock(side_effect=[
            page(1, movie), page(2, movie), page(2, series),
            page(2, movie), page(2, series), page(1, movie),
        ])
        self.assertEqual(self.portal.toggle_vod_favorite(15), (True, ["15", "4"]))
        self.assertEqual(self.portal.toggle_vod_favorite(15), (False, ["4"]))
        writes = [call.kwargs["params"] for call in self.portal.session.get.call_args_list]
        self.assertEqual(writes, [
            {"type": "vod", "action": "set_fav", "JsHttpRequest": "1-xml", "video_id": "15"},
            {"type": "vod", "action": "del_fav", "JsHttpRequest": "1-xml", "video_id": "15"},
        ])
        reads = [call.kwargs["params"] for call in self.portal.make_request_with_retries.call_args_list]
        self.assertEqual([query["p"] for query in reads], [1, 1, 2, 1, 2, 1])
        self.assertTrue(all(query["fav"] == 1 and query["category"] == "*" for query in reads))

    def test_never_writes_vod_if_the_favorite_filter_was_ignored(self):
        self.portal.make_request_with_retries = Mock(return_value=response({"data": [{"id": 4, "fav": 0}]}))
        with self.assertRaisesRegex(StalkerPortalError, "filtered VOD favourites"):
            self.portal.toggle_vod_favorite(4)
        self.portal.session.get.assert_not_called()


class FavoriteUITests(IsolatedAsyncioTestCase):
    async def test_browser_toggles_the_portal_favorite_and_updates_cached_views(self):
        with TemporaryDirectory() as tmp, patch.object(BrowserScreen, "_queue_categories"):
            portal = Mock()
            cache = CatalogCache(PORTAL, MAC, CONFIG, tmp)
            app = App()
            async with app.run_test(size=(100, 40)) as pilot:
                screen = BrowserScreen(PORTAL, MAC, portal=portal, config=CONFIG, cache=cache)
                await app.push_screen(screen)
                await pilot.pause()
                view = CatalogView("tab-live", "10", pages=[[CHANNEL]])
                screen._views[view.tab] = view
                screen._render_catalog_view(view)
                screen._write_portal_favorite = Mock()
                screen._load_content_async = Mock()
                listing = screen.query_one("#live-content-list", OptionList)
                listing.focus()
                await pilot.press("f")
                target = ("tab-live", CHANNEL, ("itv", "15"), None)
                screen._write_portal_favorite.assert_called_once_with(*target)
                screen._portal_favorite_finished(*target, True, ["15"])
                self.assertIn("♥", str(listing.get_option_at_index(0).prompt))

                screen._on_category_selected({"category_type": "IPTV", "category_id": "*", "virtual": "fav"})
                favorites = screen._views[view.tab]
                screen._finish_content(favorites, [[CHANNEL]], 1)
                self.assertEqual(listing.option_count, 1)
                self.assertIn("♥", str(listing.get_option_at_index(0).prompt))

                await pilot.press("f")
                self.assertEqual(screen._write_portal_favorite.call_count, 2)
                screen._portal_favorite_finished(*target, False, [])
                self.assertEqual(listing.option_count, 0)
                self.assertEqual(cache.read(("content", "tab-live", "*", "", True))["pages"], [[]])
