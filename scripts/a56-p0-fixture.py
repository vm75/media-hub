#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["websockets==16.0"]
# ///
"""Disposable authenticated WSS fixture for A5.6 P0. No production data or MCP."""
import argparse
import asyncio
import hashlib
import hmac
import json
import secrets
import ssl
import time
from pathlib import Path

from websockets.asyncio.server import serve
from websockets.exceptions import ConnectionClosed


class Fixture:
    def __init__(self, token):
        self.token = token
        self.socket = None
        self.results = None
        self.registered = False

    async def authenticate(self, connection, request):
        headers = request.headers.get_all("Authorization")
        if (request.path != "/p0" or len(headers) != 1 or
                not hmac.compare_digest(headers[0].encode(), ("Bearer " + self.token).encode())):
            from http import HTTPStatus
            return connection.respond(HTTPStatus.UNAUTHORIZED, "Unauthorized\n")
        return None

    async def handle(self, socket):
        # Refuse an overlapping registered TV; the spike is single-device only.
        if self.socket is not None:
            await socket.close(1008, "Fixture already connected")
            return
        self.socket = socket
        queue = asyncio.Queue(maxsize=8)
        self.results = queue
        try:
            raw = await asyncio.wait_for(socket.recv(), timeout=5)
            if not isinstance(raw, str) or json.loads(raw) != {"v": 1, "type": "register"}:
                await socket.close(1008, "Registration required")
                return
            await socket.send(json.dumps({"v": 1, "type": "registered"}))
            self.registered = True
            print("TV registered; ready for an explicit play command.", flush=True)
            async for raw in socket:
                if not isinstance(raw, str):
                    await socket.close(1008, "Text required")
                    return
                data = json.loads(raw)
                if (not isinstance(data, dict) or data.get("v") != 1 or
                        data.get("type") not in {"command_ack", "command_result"}):
                    await socket.close(1008, "Unsupported message")
                    return
                try:
                    queue.put_nowait(data)
                except asyncio.QueueFull:
                    await socket.close(1008, "Unexpected messages")
                    return
        except (ConnectionClosed, TimeoutError, ValueError):
            pass
        finally:
            if self.socket is socket:
                self.socket = None
                self.results = None
                self.registered = False
            print("TV disconnected.", flush=True)

    async def play(self, send_execute=True):
        socket, queue = self.socket, self.results
        if socket is None or queue is None or not self.registered:
            print("No TV connected.", flush=True)
            return
        # Never replay on reconnect. Generate a new ID only for explicit operator input.
        rid = secrets.token_hex(16)
        deadline = time.monotonic() + 45

        async def receive(kind, timeout):
            until = min(deadline, time.monotonic() + timeout)
            while True:
                data = await asyncio.wait_for(queue.get(), timeout=max(0, until - time.monotonic()))
                if data.get("request_id") == rid and data.get("type") == kind:
                    return data

        approved = False
        try:
            await socket.send(json.dumps({"v": 1, "type": "command", "request_id": rid,
                                          "action": "play_fixture"}))
            ack = await receive("command_ack", 2)
            if ack.get("accepted") is not True:
                print("TV rejected fixture command.", flush=True)
                return
            print("ACK received; playback not yet authorized.", flush=True)
            if not send_execute:
                print("ACK-only negative test: no execute sent; wait 45 seconds before next play.", flush=True)
                return
            remaining = int((deadline - time.monotonic()) * 1000)
            if remaining <= 0 or self.socket is not socket:
                print("Command expired before execution.", flush=True)
                return
            approved = True
            await socket.send(json.dumps({"v": 1, "type": "execute", "request_id": rid,
                                          "remaining_ms": remaining}))
            result = await receive("command_result", deadline - time.monotonic())
            status = result.get("status")
            reason = result.get("reason")
            if isinstance(status, str) and status in {"succeeded", "failed", "timed_out", "unknown"}:
                # Only print expected safe reasons from this fixture.
                safe_reasons = {"observed_progression", "fixture_playback_failed", "expired",
                                "launch_permission_missing", "launch_rejected",
                                "host_unreachable", "deadline"}
                print("Result:", status, reason if isinstance(reason, str) and reason in safe_reasons else "unspecified",
                      flush=True)
            else:
                print("Invalid result; outcome unknown.", flush=True)
        except (TimeoutError, ConnectionClosed):
            print("Outcome unknown; do not replay automatically." if approved else
                  "No execution approval sent.", flush=True)


async def run(args):
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    context.load_cert_chain(args.cert, args.key)
    der = ssl.PEM_cert_to_DER_cert(Path(args.cert).read_text().strip())
    token = secrets.token_hex(32)
    fixture = Fixture(token)
    async with serve(fixture.handle, args.bind, args.port, ssl=context,
                     process_request=fixture.authenticate, max_size=4096, max_queue=8,
                     ping_interval=30, ping_timeout=30, open_timeout=5):
        print("Private, disposable fixture. Do not save or share the token.")
        print("WSS endpoint: wss://<certificate-host>:" + str(args.port) + "/p0")
        print("Certificate SHA-256:", hashlib.sha256(der).hexdigest())
        print("Bearer token:", token, flush=True)
        while True:
            try:
                command = (await asyncio.to_thread(input, "p0 [play/ack-only/quit]> ")).strip()
            except EOFError:
                return
            if command == "quit":
                return
            if command in {"play", "ack-only"}:
                await fixture.play(send_execute=command == "play")
            elif command:
                print("Use play, ack-only, or quit.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bind", default="127.0.0.1", help="Explicit LAN IP for physical-TV testing")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--cert", required=True, help="Single disposable PEM leaf certificate, with matching SAN")
    parser.add_argument("--key", required=True, help="Private PEM key; keep outside repository")
    args = parser.parse_args()
    try:
        asyncio.run(run(args))
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
