"""Launch the production Rust browser entry against an authorized synthetic portal."""
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import tempfile
import threading
from http.server import ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

from a2_server_integration import Portal

ROOT = Path(__file__).resolve().parent.parent


POSTER = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNQyVgDAAHsATleaPIZAAAAAElFTkSuQmCC")


class BrowserPortal(Portal):
    def performance_request(self):
        """Opt-in synthetic large portal, never mounted in the application."""
        query = parse_qs(urlsplit(self.path).query)
        action = query.get("action", [""])[0]
        path = urlsplit(self.path).path
        if path == "/__fixture/state":
            with self.server.performance_lock:
                payload = dict(self.server.performance_counts)
                payload["blocked"] = self.server.performance_blocked.is_set()
            self.send(200, json.dumps(payload).encode())
            return True
        if path == "/__fixture/pause":
            self.server.performance_release.clear()
            self.server.performance_blocked.clear()
            self.server.performance_pause.set()
            self.send(200, b'{"paused":true}')
            return True
        if path == "/__fixture/release":
            self.server.performance_pause.clear()
            self.server.performance_release.set()
            self.send(200, b'{"released":true}')
            return True
        if not action:
            return False
        with self.server.performance_lock:
            self.server.performance_counts[action] = self.server.performance_counts.get(action, 0) + 1
        if self.headers.get("Authorization") != "Bearer fixture-profile":
            return False
        if action == "get_categories":
            js = [{"id":"4","title":"English Movies"},{"id":"5","title":"TV Series"},{"id":"6","title":"Other Movies"}]
        elif (action == "get_ordered_list" and query.get("category") in (["4"], ["6"])
              and query.get("fav", ["0"]) == ["0"] and query.get("movie_id", ["0"]) == ["0"]):
            category = query["category"][0]
            page = int(query.get("p", ["1"])[0])
            total = 6000 if category == "4" else 100
            if category == "6" and self.server.performance_pause.is_set():
                self.server.performance_blocked.set()
                self.server.performance_release.wait(timeout=7)
            start = (page - 1) * 100
            rows = [{"id": str(10000 + n) if category == "4" else str(20000 + n),
                     "name": f"English movie {n:04d}" if category == "4" else f"Other movie {n:04d}",
                     "category_id": category}
                    for n in range(start, min(total, start + 100))]
            js = {"data": rows, "total_items": total, "max_page_items": 100}
        else:
            return False
        self.send(200, json.dumps({"js":js}).encode())
        return True

    def send(self, status, body, content_type="application/json"):
        query = parse_qs(urlsplit(self.path).query)
        action = query.get("action", [""])[0]
        if status == 200 and action in ("get_ordered_list", "get_all_channels", "get_all_fav_channels"):
            envelope = json.loads(body)
            for item in envelope["js"]["data"]:
                if action != "get_ordered_list" or query.get("type") == ["itv"]:
                    item["number"] = "12"
                    item["logo"] = "/missing-logo.png"
                else:
                    item["poster"] = "/poster.png"
            body = json.dumps(envelope).encode()
        if status == 200 and self.server.hls and query.get("action") == ["create_link"] and query.get("type") == ["itv"]:
            body = body.replace(b"/media/live?", b"/media/master.m3u8?")
        return super().send(status, body, content_type)

    def do_GET(self):
        if getattr(self.server, "performance", False) and self.performance_request():
            return
        if self.path == "/missing-logo.png":
            return self.send(404, b"")
        if self.path == "/poster.png":
            if self.headers.get("Authorization") or self.headers.get("Cookie"):
                return self.send(403, b"")
            return self.send(200, POSTER, "image/png")
        if not self.path.startswith("/media/"):
            return super().do_GET()
        if self.headers.get("Authorization") or self.headers.get("Cookie") or self.headers.get("User-Agent") != "fixture-media":
            return self.send(403, b"")
        if self.server.hls:
            resource = urlsplit(self.path).path.removeprefix("/media/")
            if resource.endswith(".m3u8") and self.headers.get("Range"):
                return self.send(416, b"")
            if resource == "master.m3u8":
                return self.send(200, b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000\nvariant.m3u8\n", "application/vnd.apple.mpegurl")
            if resource in self.server.hls:
                mime = "application/vnd.apple.mpegurl" if resource.endswith(".m3u8") else "video/mp2t"
                return self.send(200, self.server.hls[resource], mime)
        video = self.server.video
        range_value = self.headers.get("Range")
        if not range_value:
            return self.send(200, video, self.server.video_type)
        match = re.fullmatch(r"bytes=(\d+)-(\d*)", range_value)
        if not match or int(match[1]) >= len(video):
            return self.send(416, b"")
        start = int(match[1])
        end = min(int(match[2]) if match[2] else len(video) - 1, len(video) - 1)
        self.send_response(206)
        self.send_header("Content-Type", self.server.video_type)
        self.send_header("Content-Range", f"bytes {start}-{end}/{len(video)}")
        self.send_header("Content-Length", str(end - start + 1))
        self.end_headers()
        self.wfile.write(video[start:end + 1])


def main():
    performance = os.environ.get("MEDIA_HUB_PERF_FIXTURE") == "1"
    portal_port = int(os.environ.get("MEDIA_HUB_PERF_PORT", "4185")) if performance else 0
    with tempfile.TemporaryDirectory() as directory, ThreadingHTTPServer(("127.0.0.1", portal_port), BrowserPortal) as portal:
        portal.performance = performance
        portal.performance_lock = threading.Lock()
        portal.performance_counts = {}
        portal.performance_pause = threading.Event()
        portal.performance_release = threading.Event()
        portal.performance_blocked = threading.Event()
        root = Path(directory)
        webm = os.environ.get("MEDIA_HUB_BROWSER_TEST_FORMAT") == "webm"
        video = root / ("video.webm" if webm else "video.mp4")
        encoding = ["-c:v", "libvpx", "-deadline", "realtime"] if webm else [
            "-c:v", "libx264", "-preset", "ultrafast", "-movflags", "+faststart",
        ]
        subprocess.run([
            "ffmpeg", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i",
            "testsrc2=size=160x90:rate=15", "-t", "60", *encoding, "-threads", "1", str(video),
        ], check=True)
        movies = root / "movies" / "North Pier (2024)"
        season = root / "shows" / "Miscellaneous" / "Signal House (2022)" / "Season 01"
        for directory, name in [(movies, "North Pier (2024)"), (season, "E01 - Arrival")]:
            directory.mkdir(parents=True)
            (directory / (name + video.suffix)).write_bytes(video.read_bytes())
        (movies / "movie.nfo").write_text("<movie><plot>Harbor story.</plot></movie>")
        (movies / "poster.jpg").write_bytes(POSTER)
        portal.hls = {}
        if not webm:
            subprocess.run(["ffmpeg", "-loglevel", "error", "-i", str(video), "-c", "copy", "-t", "20",
                            "-hls_time", "3", "-hls_list_size", "0", str(root / "variant.m3u8")], check=True)
            portal.hls = {p.name: p.read_bytes() for p in [root / "variant.m3u8", *root.glob("*.ts")]}
        portal.mode, portal.trace, portal.leaked = "mag520", [], False
        portal.video = video.read_bytes()
        portal.video_type = "video/webm" if webm else "video/mp4"
        thread = threading.Thread(target=portal.serve_forever, daemon=True)
        thread.start()
        config = {
            "listen": os.environ["MEDIA_HUB_BROWSER_TEST_LISTEN"], "database": "library.sqlite",
            "web_ui": str(ROOT / "apps/web-ui/dist-browser"),
            "accounts": [{"id": "home", "label": "Fixture portal", "settings": "portal.json",
                          "local_libraries": [
                              {"id": "films", "label": "Personal Tamil", "kind": "movie", "path": str(root / "movies")},
                              {"id": "shows", "label": "Favourite Hindi", "kind": "series", "path": str(root / "shows")},
                          ]}],
            "clients": [
                {"id": "browser", "token": "a" * 64, "account": "home", "profile": "Default", "local_library": "none"},
                {"id": "library", "token": "c" * 64, "account": "home", "profile": "Library", "local_library": "manage"},
                {"id": "reader", "token": "b" * 64, "account": "home", "profile": "Other grant", "local_library": "none"},
            ],
        }
        settings = {
            "endpoint": f"http://127.0.0.1:{portal.server_port}",
            "mac": "02:00:00:00:00:01", "serial": "FIXTURESERIAL",
            "device_id": "a" * 64, "device_id2": "Ab" * 32,
            "signature": "fixture-signature", "prehash": "c" * 40,
            "hw_version_2": "d" * 40, "adid": "fixture-adid",
            "profile": "Default", "mag520": True, "timezone": "Europe/Paris",
            "user_agent": "fixture-api", "media_user_agent": "fixture-media",
        }
        for name, data in (("server.json", config), ("portal.json", settings)):
            path = root / name
            path.write_text(json.dumps(data))
            path.chmod(0o600)
        # The cache must be sufficient to display a matching logo without reaching the public service.
        logo_url = "https://logos.example.test/news.png"
        (root / "library.channel-logos.json").write_text(json.dumps({
            "names": {"news": [["News.test", "ZZ"]]},
            "urls": {"News.test": logo_url},
        }))
        art_cache = root / "public-artwork"
        art_cache.mkdir()
        (art_cache / hashlib.sha256(logo_url.encode()).hexdigest()).write_bytes(POSTER)
        # Never inherit production OAuth credentials, password files or media directories.
        env = {key: value for key, value in os.environ.items()
               if not key.startswith("MEDIA_HUB_YOUTUBE_") and key not in
               {"MEDIA_HUB_SERVER_PASSWORD_FILE", "MEDIA_HUB_DOWNLOAD_DIR"}}
        with subprocess.Popen([ROOT / "target/debug/media-hub-server", root / "server.json"], cwd=root, env=env) as process:
            signal.signal(signal.SIGTERM, lambda *_: process.terminate())
            try:
                return process.wait()
            finally:
                portal.performance_release.set()
                portal.shutdown()
                thread.join()


if __name__ == "__main__":
    raise SystemExit(main())
