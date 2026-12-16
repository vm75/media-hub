# /// script
# requires-python = ">=3.10"
# dependencies = ["websockets==16.0", "mcp==2.3.0"]
# ///
"""Production HTTP/MCP and two simulated TVs; isolated loopback only."""
import asyncio
from contextlib import AsyncExitStack
import json
import os
import socket
from statistics import median
import subprocess
import tempfile
import threading
import time
import unittest
from http.server import ThreadingHTTPServer
from pathlib import Path
from urllib.request import Request, urlopen
from urllib.error import HTTPError, URLError

import httpx2
from mcp import ClientSession
from mcp.client.streamable_http import streamable_http_client
from websockets.exceptions import ConnectionClosed, InvalidStatus
from websockets.sync.client import connect
from a2_server_integration import Portal


class McpSdkClient:
    def __init__(self, url, token):
        self.loop = asyncio.new_event_loop()
        self.thread = threading.Thread(target=self.loop.run_forever, daemon=True)
        self.thread.start()
        self.ready = threading.Event()
        self.failure = None
        self.task = asyncio.run_coroutine_threadsafe(self._serve(url, token), self.loop)
        if not self.ready.wait(30):
            raise TimeoutError("MCP SDK client initialization timed out")
        if self.failure is not None:
            raise self.failure

    def _submit(self, coroutine):
        return asyncio.run_coroutine_threadsafe(coroutine, self.loop).result(timeout=30)

    async def _serve(self, url, token):
        try:
            async with AsyncExitStack() as stack:
                http = await stack.enter_async_context(httpx2.AsyncClient(
                    headers={"Authorization": "Bearer " + token},
                    timeout=httpx2.Timeout(30, read=300),
                ))
                read, write = await stack.enter_async_context(streamable_http_client(url, http_client=http))
                session = await stack.enter_async_context(ClientSession(read, write))
                initialized = await session.initialize()
                self.protocol_version = initialized.protocol_version
                self.requests = asyncio.Queue()
                self.ready.set()
                while True:
                    request = await self.requests.get()
                    if request is None:
                        return
                    name, arguments, result = request
                    try:
                        result.set_result(await (session.list_tools() if name is None else session.call_tool(name, arguments)))
                    except Exception as error:
                        result.set_exception(error)
        except Exception as error:
            self.failure = error
            self.ready.set()

    async def _request(self, name, arguments=None):
        result = asyncio.get_running_loop().create_future()
        await self.requests.put((name, arguments, result))
        return await result

    def list_tools(self):
        return self._submit(self._request(None))

    def call_tool(self, name, arguments):
        return self._submit(self._request(name, arguments or {}))

    def close(self):
        if not self.task.done():
            self._submit(self.requests.put(None))
            self.task.result(timeout=30)
        self.loop.call_soon_threadsafe(self.loop.stop)
        self.thread.join(timeout=5)
        self.loop.close()


class RemoteIntegration(unittest.TestCase):
    def test_remote(self):
        portal = ThreadingHTTPServer(("127.0.0.1", 0), Portal)
        portal.mode, portal.trace, portal.leaked = "generic", [], False
        portal.remote_pagination = True
        thread = threading.Thread(target=portal.serve_forever, daemon=True)
        thread.start()
        try:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                with socket.socket() as listener:
                    listener.bind(("127.0.0.1", 0))
                    listen = "127.0.0.1:" + str(listener.getsockname()[1])
                config = root / "server.json"
                for path, data in ((config, {
                    "listen": listen, "database": "library.sqlite",
                    "accounts": [{"id": "home", "label": "Home", "settings": "portal.json"}],
                    "clients": [{"id": "tv", "token": "a"*64, "account": "home", "profile": "Default"}],
                }), (root / "portal.json", {
                    "endpoint": f"http://127.0.0.1:{portal.server_port}",
                    "mac": "02:00:00:00:00:01", "serial": "FIXTURESERIAL",
                    "device_id": "a" * 64, "device_id2": "Ab" * 32,
                    "signature": "fixture-signature", "prehash": "c" * 40,
                    "hw_version_2": "d" * 40, "adid": "fixture-adid",
                    "profile": "Default", "mag520": False,
                })):
                    path.write_text(json.dumps(data)); path.chmod(0o600)
                binary = Path("target/debug/media-hub-server").resolve()
                env = {k: v for k, v in os.environ.items() if not k.startswith("MEDIA_HUB_")}
                def admin(action, **args):
                    result = subprocess.run([binary, "--remote-admin", config], input=json.dumps(dict(action=action, **args)),
                                            text=True, capture_output=True, cwd=root, env=env, timeout=15, check=True)
                    return json.loads(result.stdout)
                agent = admin("create_agent", label="Integration")
                other = admin("create_agent", label="Isolated")
                defaults = subprocess.Popen([binary, config], cwd=root, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                try:
                    deadline = time.monotonic() + 20
                    while True:
                        self.assertIsNone(defaults.poll())
                        try:
                            with urlopen("http://" + listen + "/api/v1/health", timeout=2) as response:
                                self.assertEqual(json.load(response)["status"], "ready")
                            break
                        except (URLError, TimeoutError):
                            self.assertLess(time.monotonic(), deadline); time.sleep(.1)
                    for path in ("/mcp", "/api/v1/remote/ws"):
                        with self.assertRaises(HTTPError) as disabled:
                            urlopen("http://" + listen + path, timeout=2)
                        self.assertEqual(disabled.exception.code, 404)
                finally:
                    defaults.terminate()
                    try: defaults.communicate(timeout=15)
                    except subprocess.TimeoutExpired:
                        defaults.kill(); defaults.communicate()
                        self.fail("Default-off server failed graceful shutdown")
                self.assertEqual(defaults.returncode, 0)
                env.update(MEDIA_HUB_REMOTE_ENABLED="true", MEDIA_HUB_MCP_ENABLED="true", MEDIA_HUB_REMOTE_HOST=listen)
                process = subprocess.Popen([binary, config], cwd=root, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                sdk_clients = {}
                try:
                    def request(path, body=None, token="a"*64, method=None, headers=None):
                        h = {"Content-Type": "application/json", **(headers or {})}
                        if token is not None: h["Authorization"] = "Bearer " + token
                        req = Request("http://" + listen + path, data=json.dumps(body).encode() if body is not None else None,
                                      headers=h, method=method)
                        with urlopen(req, timeout=10) as response:
                            return json.load(response)
                    deadline = time.monotonic() + 20
                    while True:
                        self.assertIsNone(process.poll())
                        try:
                            request("/api/v1/health"); break
                        except (URLError, TimeoutError):
                            self.assertLess(time.monotonic(), deadline); time.sleep(.1)
                    h = {"Accept": "application/json, text/event-stream", "MCP-Protocol-Version": "2025-11-25"}
                    endpoint = "http://" + listen + "/mcp"
                    sdk_clients = {agent["token"]: McpSdkClient(endpoint, agent["token"]),
                                   other["token"]: McpSdkClient(endpoint, other["token"])}
                    self.assertEqual(sdk_clients[agent["token"]].protocol_version, "2025-11-25")
                    old_agent_token = agent["token"]
                    sdk_clients[old_agent_token].close()
                    del sdk_clients[old_agent_token]
                    rotated_agent = admin("rotate_agent", agent=agent["agent_id"])
                    agent["token"] = rotated_agent["token"]
                    self.assertNotEqual(agent["token"], old_agent_token)
                    with self.assertRaises(HTTPError) as rejected:
                        request("/mcp", {"jsonrpc":"2.0", "id":1, "method":"tools/list", "params":{}},
                                token=old_agent_token,
                                headers={"Accept":"application/json, text/event-stream",
                                         "MCP-Protocol-Version":"2025-11-25"})
                    self.assertEqual(rejected.exception.code, 401)
                    sdk_clients[agent["token"]] = McpSdkClient(endpoint, agent["token"])
                    self.assertEqual(sdk_clients[agent["token"]].protocol_version, "2025-11-25")
                    def rpc(method, params=None, token=agent["token"], headers=None):
                        return request("/mcp", {"jsonrpc":"2.0", "id":1, "method":method, "params":params or {}},
                                       token, headers={**h, **(headers or {})})["result"]
                    def tool(name, args=None, token=agent["token"], error=False):
                        result = sdk_clients[token].call_tool(name, args)
                        self.assertEqual(result.is_error, error, result)
                        return result.structured_content
                    for token, headers, status in [
                        (None, {}, 401), ("a"*64, {}, 401),
                        (agent["token"], {"Origin":"https://untrusted.test"}, 403),
                        (agent["token"], {"Host":"untrusted.test"}, 403),
                    ]:
                        with self.assertRaises(HTTPError) as rejected:
                            rpc("tools/list", token=token, headers=headers)
                        self.assertEqual(rejected.exception.code, status)
                    init = rpc("initialize", {"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}})
                    self.assertEqual(init["protocolVersion"], "2025-11-25")
                    sdk_tools = sdk_clients[agent["token"]].list_tools()
                    self.assertEqual({x.name for x in sdk_tools.tools},
                                     {"list_clients","search_media","play_media","play_next_episode","control_playback","get_playback_status","get_command_status"})
                    def enroll(n, token="a"*64):
                        return request("/api/v1/remote/devices", {"installation":f"00000000-0000-4000-8000-{n:012d}","label":f"TV {n}"}, token=token)
                    tv, second = enroll(1), enroll(2)
                    admin("grant", agent=agent["agent_id"], device=tv["client_id"], profile=tv["profile_id"], play=True, control=True)
                    admin("grant", agent=other["agent_id"], device=second["client_id"], profile=second["profile_id"], play=True, control=True)
                    invalid_rpc = {"jsonrpc":"2.0", "id":2, "method":"tools/list", "params":{}}
                    for authorization in [
                        "Basic " + agent["token"],
                        "bearer " + agent["token"],
                        "Bearer " + tv["token"],
                    ]:
                        with self.assertRaises(HTTPError) as rejected:
                            request("/mcp", invalid_rpc, token=None,
                                    headers={**h, "Authorization":authorization})
                        self.assertEqual(rejected.exception.code, 401)
                    self.assertEqual([x["client_id"] for x in tool("list_clients")["clients"]], [tv["client_id"]])
                    request("/api/v1/portals/home/connection", {})
                    for kind, category in [("movie","4"), ("series","5")]:
                        request("/api/v1/catalog/refresh", {"kind":kind})
                        request("/api/v1/catalog/refresh", {"kind":kind,"category":category})
                    request("/api/v1/series", {"id":"2"})
                    provider_trace = list(portal.trace)
                    def ws(device):
                        return connect("ws://" + listen + "/api/v1/remote/ws",
                                       additional_headers={"Authorization":"Bearer "+device["token"]}, open_timeout=5)
                    with self.assertRaises(Exception): ws({"token":agent["token"]}).close()
                    with ws(tv) as first, ws(second) as isolated:
                        def register(connection, device, background_launch=True):
                            capabilities = ["play","pause","resume","stop","mute","unmute","seek"]
                            if background_launch: capabilities.append("background_launch")
                            connection.send(json.dumps({"v":1,"type":"register","profile_id":device["profile_id"],
                                "app_version":"test","capabilities":capabilities}))
                            message = json.loads(connection.recv(timeout=5))
                            self.assertEqual(message["type"], "registered")
                            return message["scope_id"]
                        scope = register(first, tv); second_scope = register(isolated, second, background_launch=False)
                        target = {"client_id":tv["client_id"],"scope_id":scope}
                        wrong_scope = tool("search_media", {"client_id":tv["client_id"],"scope_id":"stale-scope","query":"Movie"}, error=True)
                        self.assertEqual(wrong_scope["error"],"profile_changed")
                        tool("search_media", dict(target,query="Live TV",media_type="live"), error=True)
                        admin("remove_grant", agent=other["agent_id"], device=second["client_id"], profile=second["profile_id"])
                        self.assertEqual(tool("list_clients", token=other["token"])["clients"], [])
                        tool("search_media", {"client_id":second["client_id"],"scope_id":second_scope,"query":"Movie"},
                             token=other["token"], error=True)
                        admin("grant", agent=other["agent_id"], device=second["client_id"], profile=second["profile_id"], play=True, control=True)
                        other_clients = tool("list_clients", token=other["token"])["clients"]
                        self.assertEqual([x["client_id"] for x in other_clients], [second["client_id"]])
                        self.assertNotIn("background_launch", other_clients[0]["capabilities"])
                        second_target = {"client_id":second["client_id"],"scope_id":second_scope}
                        isolated.send(json.dumps({"v":1,"type":"playback_state","scope_id":second_scope,"sequence":1,
                            "playback_generation":0,"state":"idle","muted":False,"position_ms":0,
                            "duration_ms":0,"media":None,"ready":True}))
                        denied_movie = tool("search_media", dict(second_target,query="Movie"), token=other["token"])["items"][0]
                        denied_receipt = tool("play_media", dict(second_target,media_id=denied_movie["media_id"],
                            media_type="movie",idempotency_key="background-launch-denied"), token=other["token"])
                        denied_command = json.loads(isolated.recv(timeout=5))
                        self.assertEqual((denied_command["action"],denied_command["request_id"]),
                            ("play",denied_receipt["request_id"]))
                        isolated.send(json.dumps({"v":1,"type":"command_ack","request_id":denied_command["request_id"],"accepted":True}))
                        self.assertEqual(json.loads(isolated.recv(timeout=5))["type"],"execute")
                        isolated.send(json.dumps({"v":1,"type":"command_result","request_id":denied_command["request_id"],
                            "status":"failed","playback_generation":None,"reason":"launch_blocked"}))
                        deadline = time.monotonic()+5
                        while True:
                            denied_status = tool("get_command_status", {"request_id":denied_command["request_id"]},
                                token=other["token"])
                            if denied_status["state"]=="failed": break
                            self.assertIn(denied_status["state"],["accepted","dispatched","executing"])
                            self.assertLess(time.monotonic(),deadline); time.sleep(.1)
                        self.assertEqual(denied_status["reason"],"launch_blocked")
                        self.assertEqual(tool("get_playback_status", {"client_id":second["client_id"]},
                            token=other["token"])["state"],"idle")
                        seq = 0
                        dispatch_latencies_ms = []
                        def snapshot(state="idle", media=None, generation=0, position=0, muted=False):
                            nonlocal seq
                            seq += 1
                            first.send(json.dumps({"v":1,"type":"playback_state","scope_id":scope,"sequence":seq,
                                "playback_generation":generation,"state":state,"muted":muted,"position_ms":position,
                                "duration_ms":120000 if media else 0,"media":media,"ready":True}))
                        snapshot()
                        tool("search_media", {"client_id":second["client_id"],"scope_id":second_scope,"query":"Movie"}, error=True)
                        tool("search_media", dict(target, query="Movie"), token=other["token"], error=True)
                        movie = tool("search_media", dict(target,query="Movie"))["items"][0]
                        show = tool("search_media", dict(target,query="Series",media_type="series"))["items"][0]
                        episodes, cursor = [], None
                        while True:
                            args = dict(target, series_id=show["series_id"], limit=1)
                            if cursor is not None: args["cursor"] = cursor
                            page = tool("search_media", args)
                            self.assertEqual(len(page["items"]), 1)
                            episodes.extend(page["items"])
                            cursor = page["next_cursor"]
                            if cursor is None: break
                        self.assertEqual([episode["episode"] for episode in episodes], ["201", "202", "203"])
                        self.assertEqual(portal.trace, provider_trace, "remote catalog search must use cached data")
                        def command(name, args, expected_action, media, state, generation, position=0, muted=False):
                            nonlocal active_lease
                            issued = time.monotonic()
                            receipt = tool(name, args)
                            msg = json.loads(first.recv(timeout=5))
                            dispatch_latencies_ms.append((time.monotonic() - issued) * 1000)
                            self.assertEqual(tool(name,args)["request_id"], receipt["request_id"])
                            self.assertEqual(msg["type"],"command")
                            self.assertEqual(msg["action"], expected_action)
                            self.assertEqual(msg["request_id"], receipt["request_id"])
                            first.send(json.dumps({"v":1,"type":"command_ack","request_id":msg["request_id"],"accepted":True}))
                            execute = json.loads(first.recv(timeout=5)); self.assertEqual(execute["type"],"execute")
                            if expected_action == "play":
                                selection = {"kind":"movie","id":media["id"]} if media["kind"]=="movie" else {
                                    "kind":"series","id":media["id"],"season":media["season"],"episode":media["episode"]}
                                lease_key = "remote:" + msg["request_id"]
                                lease = request("/api/v1/playback", selection, token="a"*64, method="POST",
                                                headers={"Idempotency-Key":lease_key})
                                active_lease = lease["id"]
                                self.assertEqual(lease["resume"],0)
                                progress = request(f"/api/v1/playback/{active_lease}",
                                    {"position":45,"duration":100,"played":40,"finished":False}, token="a"*64,
                                    method="PUT",headers={"Idempotency-Key":lease_key})
                                self.assertEqual(progress,{"updated":True})
                                self.assertEqual(request("/api/v1/watch?kind=movie&id=7",token="a"*64)["position"],45)
                            snapshot(state, media, generation, position, muted)
                            if expected_action == "stop":
                                self.assertIsNotNone(active_lease)
                                stopped_lease = active_lease
                                self.assertEqual(request(f"/api/v1/playback/{stopped_lease}",token="a"*64,method="DELETE"),{"closed":True})
                                active_lease = None
                                with self.assertRaises(HTTPError): request(f"/api/v1/playback/{stopped_lease}",token="a"*64)
                            first.send(json.dumps({"v":1,"type":"command_result","request_id":msg["request_id"],
                                "status":"succeeded","playback_generation":generation,"reason":"observed"}))
                            deadline = time.monotonic()+5
                            while True:
                                status = tool("get_command_status", {"request_id":msg["request_id"]})
                                if status["state"]=="succeeded": break
                                self.assertIn(status["state"], ["accepted","dispatched","executing"])
                                self.assertLess(time.monotonic(),deadline); time.sleep(.1)
                            tool("get_command_status", {"request_id":msg["request_id"]},token=other["token"],error=True)
                        media = {"kind":"movie","id":"7"}
                        active_lease = None
                        play_args = dict(target,media_id=movie["media_id"],media_type="movie",idempotency_key="movie")
                        command("play_media",play_args,"play",media,"playing",1,1000)
                        conflict = tool("play_media", dict(play_args, start="beginning"), error=True)
                        self.assertEqual(conflict["error"], "idempotency_conflict")
                        self.assertEqual(tool("get_playback_status",{"client_id":tv["client_id"]})["state"],"playing")
                        for action,state,gen,pos,mute in [("pause","paused",1,1000,False),("resume","playing",1,1000,False),
                            ("mute","playing",1,1000,True),("unmute","playing",1,1000,False),("seek","playing",1,2000,False),("stop","idle",2,0,False)]:
                            args = dict(target,action=action,playback_generation=1,idempotency_key=action)
                            if action=="seek": args["position_ms"]=pos
                            command("control_playback",args,action,media if action!="stop" else None,state,gen,pos,mute)
                        ep = {"kind":"series","id":"2","season":"102","episode":"201"}
                        command("play_next_episode",dict(target,series_id=show["series_id"],idempotency_key="next"),"play",ep,"playing",3,1000)
                        self.assertIsNotNone(active_lease)
                        self.assertEqual(request(f"/api/v1/playback/{active_lease}",token="a"*64,method="DELETE"),{"closed":True})
                        active_lease = None
                        stale = tool("control_playback", dict(target, action="pause", playback_generation=1,
                                                               idempotency_key="stale-generation"), error=True)
                        self.assertEqual(stale["error"], "stale_selection")
                        # Revocation after dispatch must not produce execute approval.
                        receipt = tool("control_playback", dict(target, action="pause", playback_generation=3,
                                                              idempotency_key="revoke-before-ack"))
                        pending = json.loads(first.recv(timeout=5))
                        self.assertEqual(pending["request_id"], receipt["request_id"])
                        sdk_clients[agent["token"]].close()
                        del sdk_clients[agent["token"]]
                        admin("revoke_agent",agent=agent["agent_id"])
                        first.send(json.dumps({"v":1,"type":"command_ack","request_id":pending["request_id"],"accepted":True}))
                        with self.assertRaises(TimeoutError): first.recv(timeout=3)
                        with self.assertRaises(HTTPError): rpc("tools/list")
                        # Self-revoke must invalidate the old credential and its grants.
                        self.assertEqual(request("/api/v1/remote/devices", token=second["token"], method="DELETE"), {"ok":True})
                        self.assertEqual(tool("list_clients", token=other["token"])["clients"], [])
                        with self.assertRaises(Exception): ws(second).close()
                        renewed = enroll(2)
                        self.assertNotEqual(renewed["client_id"], second["client_id"])
                        self.assertEqual(tool("list_clients", token=other["token"])["clients"], [])
                        with ws(renewed) as fresh:
                            register(fresh, renewed)
                    with ws(tv) as reconnected:
                        self.assertNotEqual(register(reconnected,tv),scope)
                    outcome_tv = enroll(3)
                    admin("grant", agent=other["agent_id"], device=outcome_tv["client_id"], profile=outcome_tv["profile_id"], play=True, control=True)
                    with ws(outcome_tv) as outcome_socket:
                        outcome_socket.send(json.dumps({"v":1,"type":"register","profile_id":outcome_tv["profile_id"],
                            "app_version":"test","capabilities":["pause"]}))
                        outcome_scope = json.loads(outcome_socket.recv(timeout=5))["scope_id"]
                        outcome_socket.send(json.dumps({"v":1,"type":"playback_state","scope_id":outcome_scope,"sequence":1,
                            "playback_generation":1,"state":"playing","muted":False,"position_ms":1000,
                            "duration_ms":120000,"media":{"kind":"movie","id":"7"},"ready":True}))
                        outcome_target = {"client_id":outcome_tv["client_id"],"scope_id":outcome_scope}
                        unobserved = tool("control_playback", dict(outcome_target, action="pause", playback_generation=1,
                                                                     idempotency_key="unobserved-outcome"), token=other["token"])
                        pending = json.loads(outcome_socket.recv(timeout=5))
                        self.assertEqual(pending["request_id"], unobserved["request_id"])
                        outcome_socket.send(json.dumps({"v":1,"type":"command_ack","request_id":pending["request_id"],"accepted":True}))
                        execute = json.loads(outcome_socket.recv(timeout=5)); self.assertEqual(execute["type"],"execute")
                        outcome_socket.send(json.dumps({"v":1,"type":"command_result","request_id":pending["request_id"],
                            "status":"succeeded","playback_generation":1,"reason":"client-claimed-success"}))
                        deadline = time.monotonic()+5
                        while True:
                            unobserved_status = tool("get_command_status", {"request_id":pending["request_id"]}, token=other["token"])
                            if unobserved_status["state"] == "unknown": break
                            self.assertIn(unobserved_status["state"], ["accepted","dispatched","executing"])
                            self.assertLess(time.monotonic(),deadline); time.sleep(.1)
                        outcome_socket.send(json.dumps({"v":1,"type":"playback_state","scope_id":outcome_scope,"sequence":2,
                            "playback_generation":1,"state":"playing","muted":False,"position_ms":1000,
                            "duration_ms":120000,"media":{"kind":"movie","id":"7"},"ready":True}))
                        interrupted = tool("control_playback", dict(outcome_target, action="pause", playback_generation=1,
                                                                        idempotency_key="disconnect-during-execution"), token=other["token"])
                        pending = json.loads(outcome_socket.recv(timeout=5))
                        self.assertEqual(pending["request_id"], interrupted["request_id"])
                        outcome_socket.send(json.dumps({"v":1,"type":"command_ack","request_id":pending["request_id"],"accepted":True}))
                        self.assertEqual(json.loads(outcome_socket.recv(timeout=5))["type"],"execute")
                        outcome_socket.close()
                        deadline = time.monotonic()+5
                        while True:
                            interrupted_status = tool("get_command_status", {"request_id":pending["request_id"]}, token=other["token"])
                            if interrupted_status["state"] == "unknown": break
                            self.assertIn(interrupted_status["state"], ["accepted","dispatched","executing"])
                            self.assertLess(time.monotonic(),deadline); time.sleep(.1)
                    # A fresh registration must not replay work whose outcome was lost.
                    with ws(outcome_tv) as reconnected:
                        reconnect_scope = register(reconnected, outcome_tv)
                        reconnected.send(json.dumps({"v":1,"type":"playback_state","scope_id":reconnect_scope,"sequence":1,
                            "playback_generation":1,"state":"playing","muted":False,"position_ms":1000,
                            "duration_ms":120000,"media":{"kind":"movie","id":"7"},"ready":True}))
                        with self.assertRaises(TimeoutError): reconnected.recv(timeout=1)
                    # Device rotation retains the device identity and grants but rejects its prior secret.
                    old_device_token = outcome_tv["token"]
                    rotated = request("/api/v1/remote/devices", token=old_device_token, method="PUT")
                    self.assertEqual(rotated["client_id"], outcome_tv["client_id"])
                    with self.assertRaises(HTTPError):
                        request("/api/v1/remote/devices", token=old_device_token, method="DELETE")
                    with self.assertRaises(Exception): ws({"token":old_device_token}).close()
                    outcome_tv = {**outcome_tv, **rotated}
                    with ws(outcome_tv) as rotated_socket:
                        rotated_scope = register(rotated_socket, outcome_tv)
                        rotated_socket.send(json.dumps({"v":1,"type":"playback_state","scope_id":rotated_scope,"sequence":1,
                            "playback_generation":1,"state":"idle","muted":False,"position_ms":0,
                            "duration_ms":0,"media":None,"ready":True}))
                    with ws(tv) as revoked_socket:
                        register(revoked_socket, tv)
                        admin("revoke_device",device=tv["client_id"])
                        with self.assertRaises(ConnectionClosed): revoked_socket.recv(timeout=7)
                    with self.assertRaises(InvalidStatus) as denied: ws(tv).close()
                    self.assertEqual(denied.exception.response.status_code, 401)
                    # Logging out the enrollment owner's password session must
                    # revoke the device record as well as close its live socket.
                    password = "remote-owner-session-password"
                    self.assertEqual(request("/api/v1/password", {"password":password,"token":"a"*64},
                                             method="PUT"), {"configured":True,"can_reset":True})
                    owner_session = request("/api/v1/login", {"client":"tv","password":password}, token=None)["token"]
                    session_tv = enroll(10, owner_session)
                    with ws(session_tv) as owner_socket:
                        register(owner_socket, session_tv)
                        self.assertEqual(request("/api/v1/login", token=owner_session, method="DELETE"), {"revoked":True})
                        with self.assertRaises(ConnectionClosed): owner_socket.recv(timeout=8)
                    self.assertNotIn(session_tv["client_id"], [d["client_id"] for d in admin("list")["devices"]])
                    with self.assertRaises(InvalidStatus) as session_denied: ws(session_tv).close()
                    self.assertEqual(session_denied.exception.response.status_code, 401)
                    ordered_latencies = sorted(dispatch_latencies_ms)
                    self.assertTrue(ordered_latencies)
                    print("MCP-to-simulated-TV dispatch latency: "
                          f"n={len(ordered_latencies)} median={median(ordered_latencies):.1f}ms "
                          f"max={max(ordered_latencies):.1f}ms")
                finally:
                    for client in sdk_clients.values(): client.close()
                    process.terminate()
                    try: process.communicate(timeout=15)
                    except subprocess.TimeoutExpired:
                        process.kill(); process.communicate()
        finally:
            portal.shutdown(); portal.server_close(); thread.join()


if __name__ == "__main__":
    unittest.main()
