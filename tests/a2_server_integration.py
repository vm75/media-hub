"""Run the standalone A2 executable and the manual smoke against a synthetic portal."""
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import URLError
from urllib.parse import parse_qsl, urlsplit
from urllib.request import urlopen


class Portal(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send(self, status, body, content_type="application/json"):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        uri = urlsplit(self.path)
        q = dict(parse_qsl(uri.query, keep_blank_values=True))
        action = q.get("action")
        self.server.trace.append((uri.path, q))
        if uri.path == "/":
            self.send_response(302)
            self.send_header("Location", "/custom/c/index.html")
            self.end_headers()
            return
        if uri.path == "/custom/c/index.html":
            return self.send(200, b'<script src="main.js"></script>', "text/html")
        if uri.path.endswith(".js") or uri.path.endswith("load_js.php"):
            return self.send(200, b"")
        if uri.path.startswith("/media/"):
            if self.headers.get("Authorization") or self.headers.get("Cookie"):
                self.server.leaked = True
                return self.send(403,b"")
            return self.send(200,b"fixture media bytes","application/octet-stream")
        if action == "handshake":
            if self.server.mode == "generic" and not q["token"]:
                return self.send(404,b"")
            js = {"token":"fixture-handshake","random":"fixture-challenge"}
        elif action == "get_profile":
            js = {"token":"fixture-profile"}
        elif self.headers.get("Authorization") != "Bearer fixture-profile" and action != "get_types_list":
            return self.send(401,b"")
        elif action == "get_genres":
            js = [{"id":"1","title":"News"}]
        elif action == "get_categories":
            js = [{"id":"4","title":"Movies"},{"id":"5","title":"TV Series"}]
        elif action in ("get_all_channels","get_all_fav_channels"):
            js = {"data":[{"id":"1","name":"News","tv_genre_id":"1","cmd":"ffrt http:///ch/1"}]}
        elif action == "get_ordered_list":
            if q["type"] == "itv":
                rows = [{"id":"1","name":"News","tv_genre_id":"1","cmd":"ffrt http:///ch/1"}]
            elif q.get("fav") == "1":
                rows = [{"id":"7","name":"Movie","category_id":"4","fav":1}]
            elif q.get("episode_id","0") == "201":
                rows = [{"id":"333","is_file":1,"cmd":"/media/file_333.mpg"}]
            elif q.get("season_id","0") == "102":
                rows = [{"id":"201","episode_id":"201","series_number":7,"name":"Episode 7"}]
                if getattr(self.server,"remote_pagination",False):
                    rows.extend([
                        {"id":"202","episode_id":"202","series_number":8,"name":"Episode 8"},
                        {"id":"203","episode_id":"203","series_number":9,"name":"Episode 9"},
                    ])
            elif q.get("movie_id","0") == "2":
                rows = [{"id":"102","season_id":"102","season_number":2,"name":"Season 2"}]
            elif q.get("movie_id","0") == "7":
                rows = [{"id":"8","is_file":1,"cmd":"/media/file_8.mpg"}]
            elif q.get("category") == "5":
                rows = [{"id":"2","name":"Series","is_series":1,"category_id":"5"}]
            else:
                rows = [{"id":"7","name":"Movie","category_id":"4"}]
            js = {"data":rows,"total_items":len(rows),"max_page_items":14}
        elif action == "get_movie_details":
            js = {"name":"Fixture title","description":"Synthetic metadata"}
        elif action == "get_short_epg":
            js = [{"name":"News","start_timestamp":1700000000,"stop_timestamp":1700001800}]
        elif action == "create_link":
            name = "live" if q["type"]=="itv" else ("episode" if q.get("series") else "movie")
            js = {"cmd":f"ffmpeg http://127.0.0.1:{self.server.server_port}/media/{name}?token=x%2By&e=123"}
        elif action in ("del_link","set_last_id","set_not_ended"):
            js = True
        elif action == "get_fav_ids":
            js = ["1"]
        elif action in ("get_types_list","get_active_recordings"):
            js = []
        elif action in ("get_localization","get_preload_images","get_epg_info","get_modules",
                        "get_events","get_main_info","get_payment_info","get_agreement_info","get_terms_info"):
            js = {}
        else:
            return self.send(500,b"")
        self.send(200,json.dumps({"js":js}).encode())


class Standalone(unittest.TestCase):
    def test_generic(self):
        self.verify("generic")

    def test_mag520(self):
        self.verify("mag520")

    def verify(self, mode):
        live_requested = threading.Event()
        last_channel_waited_for_media = threading.Event()

        class LiveStartupPortal(Portal):
            def do_GET(self):
                request = urlsplit(self.path)
                action = dict(parse_qsl(request.query)).get("action")
                if request.path == "/media/live":
                    live_requested.set()
                if action == "set_last_id" and live_requested.wait(timeout=3):
                    last_channel_waited_for_media.set()
                super().do_GET()

        portal = ThreadingHTTPServer(("127.0.0.1",0),LiveStartupPortal)
        portal.mode, portal.trace, portal.leaked = mode, [], False
        thread = threading.Thread(target=portal.serve_forever,daemon=True)
        thread.start()
        try:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                # Reserve an ephemeral port, then release it for the standalone server.
                with socket.socket() as sock:
                    sock.bind(("127.0.0.1",0))
                    port = sock.getsockname()[1]
                listen = f"127.0.0.1:{port}"
                config = {
                    "listen":listen,"database":"library.sqlite",
                    "accounts":[{"id":"home","label":"Home","settings":"portal.json"}],
                    "clients":[{"id":"tv","token":"a"*64,"account":"home","profile":"Default"}],
                }
                settings = {
                    "endpoint":f"http://127.0.0.1:{portal.server_port}",
                    "mac":"02:00:00:00:00:01","serial":"FIXTURESERIAL",
                    "device_id":"a"*64,"device_id2":"Ab"*32,
                    "signature":"fixture-signature","prehash":"c"*40,"hw_version_2":"d"*40,
                    "adid":"fixture-adid","profile":"Default","mag520":mode=="mag520",
                    "timezone":"Europe/Paris","user_agent":"fixture-api","media_user_agent":"fixture-media",
                }
                for path,data in ((root/"server.json",config),(root/"portal.json",settings)):
                    path.write_text(json.dumps(data))
                    path.chmod(0o600)
                fixture_env = {key: value for key, value in os.environ.items()
                               if not key.startswith("MEDIA_HUB_YOUTUBE_") and key != "MEDIA_HUB_DOWNLOAD_DIR"}
                binary = Path("target/debug/media-hub-server").resolve()
                process = subprocess.Popen([binary, root/"server.json"], cwd=root, env=fixture_env,
                                           stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
                try:
                    deadline = time.monotonic()+15
                    while True:
                        self.assertIsNone(process.poll(),"Standalone server exited before readiness")
                        try:
                            with urlopen(f"http://{listen}/api/v1/health",timeout=1) as response:
                                self.assertEqual(json.load(response)["status"],"ready")
                                break
                        except (URLError,TimeoutError):
                            self.assertLess(time.monotonic(),deadline,"Server never became ready")
                            time.sleep(.05)
                    env = os.environ.copy()
                    env.pop("MEDIA_HUB_M6_SKIP_LIVE_MEDIA",None)
                    env.update(MEDIA_HUB_M6_LIVE_CATEGORY="1",MEDIA_HUB_M6_LIVE_ID="1",
                               MEDIA_HUB_M6_MOVIE_CATEGORY="4",MEDIA_HUB_M6_MOVIE_ID="7",
                               MEDIA_HUB_M6_SERIES_CATEGORY="5",MEDIA_HUB_M6_SERIES_ID="2",
                               MEDIA_HUB_M6_EXPECT_SEASONS="1",MEDIA_HUB_M6_EXPECT_EPISODES="1")
                    result = subprocess.run([sys.executable,"tests/a2_server_smoke.py",
                        str(root/"server.json"),"tv","--media"],env=env,capture_output=True,text=True,timeout=60)
                    self.assertEqual(result.returncode,0,result.stdout+result.stderr)
                    self.assertIn("A2 authorized server smoke passed",result.stdout)
                finally:
                    process.terminate()
                    try:
                        _, stderr = process.communicate(timeout=15)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.communicate()
                        self.fail("Server failed graceful shutdown")
                    self.assertEqual(process.returncode,0,stderr.decode())
                self.assertTrue((root/"library.sqlite").is_file())
                self.assertFalse(portal.leaked)
                media = [path for path,_ in portal.trace if path.startswith("/media/")]
                self.assertEqual(media,["/media/live","/media/movie","/media/episode"])
                actions = [q for _,q in portal.trace if q.get("action")=="del_link"]
                if mode == "mag520":
                    self.assertTrue(last_channel_waited_for_media.is_set(),
                                    "Last-channel bookkeeping blocked the first media request")
                    self.assertEqual(len(actions),2)
                    for q in actions:
                        self.assertEqual(q["e"],"123")
                        self.assertTrue(q["item"].endswith("?token=x%2By"))
                else:
                    self.assertEqual(actions,[])
        finally:
            portal.shutdown()
            portal.server_close()
            thread.join()


if __name__ == "__main__":
    unittest.main()
