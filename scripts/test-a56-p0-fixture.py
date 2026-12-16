#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["websockets==16.0"]
# ///
"""Local TLS/protocol tests for the disposable fixture; no Android device required."""
import asyncio
import contextlib
import importlib.util
import io
import json
import secrets
import ssl
import subprocess
import tempfile
import unittest
from pathlib import Path

from websockets.asyncio.client import connect
from websockets.asyncio.server import serve
from websockets.exceptions import InvalidStatus

spec = importlib.util.spec_from_file_location("p0_fixture", Path(__file__).with_name("a56-p0-fixture.py"))
fixture_module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture_module)


class FixtureTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        cert = Path(self.directory.name) / "cert.pem"
        key = Path(self.directory.name) / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                        "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost",
                        "-keyout", str(key), "-out", str(cert)], check=True, capture_output=True)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(cert, key)
        self.client_tls = ssl.create_default_context(cafile=str(cert))
        self.fixture = fixture_module.Fixture(secrets.token_hex(32))
        self.server = await serve(self.fixture.handle, "127.0.0.1", 0, ssl=tls,
                                  process_request=self.fixture.authenticate, max_size=4096)
        self.addAsyncCleanup(self.stop_server)
        self.url = f"wss://localhost:{self.server.sockets[0].getsockname()[1]}/p0"

    async def stop_server(self):
        self.server.close()
        await self.server.wait_closed()

    def client(self, token=None, path=None):
        return connect(path or self.url, ssl=self.client_tls,
                       additional_headers={"Authorization": "Bearer " + (token or self.fixture.token)})

    async def register(self, socket):
        await socket.send(json.dumps({"v": 1, "type": "register"}))
        self.assertEqual(json.loads(await socket.recv()), {"v": 1, "type": "registered"})

    async def ack(self, socket, command):
        await socket.send(json.dumps({"v": 1, "type": "command_ack",
                                      "request_id": command["request_id"], "accepted": True}))

    async def test_wrong_token_and_path(self):
        for token, path in [("wrong", self.url), (self.fixture.token, self.url + "/other")]:
            with self.assertRaises(InvalidStatus) as failure:
                async with self.client(token, path):
                    self.fail("Unexpected authenticated connection")
            self.assertEqual(failure.exception.response.status_code, 401)

    async def test_play_approved_only_after_ack(self):
        async with self.client() as socket:
            await self.register(socket)
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                task = asyncio.create_task(self.fixture.play())
                cmd = json.loads(await asyncio.wait_for(socket.recv(), 1))
                self.assertEqual(cmd["action"], "play_fixture")
                with self.assertRaises(TimeoutError):
                    await asyncio.wait_for(socket.recv(), 0.05)
                await self.ack(socket, cmd)
                execute = json.loads(await asyncio.wait_for(socket.recv(), 1))
                self.assertEqual(execute["type"], "execute")
                self.assertEqual(execute["request_id"], cmd["request_id"])
                self.assertGreater(execute["remaining_ms"], 0)
                self.assertLessEqual(execute["remaining_ms"], 45000)
                await socket.send(json.dumps({"v": 1, "type": "command_result",
                                              "request_id": cmd["request_id"],
                                              "status": "succeeded", "reason": "observed_progression"}))
                await asyncio.wait_for(task, 1)
            self.assertIn("Result: succeeded observed_progression", output.getvalue())

    async def test_ack_only_never_executes(self):
        async with self.client() as socket:
            await self.register(socket)
            task = asyncio.create_task(self.fixture.play(send_execute=False))
            cmd = json.loads(await asyncio.wait_for(socket.recv(), 1))
            await self.ack(socket, cmd)
            await asyncio.wait_for(task, 1)
            with self.assertRaises(TimeoutError):
                await asyncio.wait_for(socket.recv(), 0.1)

    async def test_missing_ack_never_executes(self):
        async with self.client() as socket:
            await self.register(socket)
            task = asyncio.create_task(self.fixture.play())
            await asyncio.wait_for(socket.recv(), 1)
            await asyncio.wait_for(task, 3)
            with self.assertRaises(TimeoutError):
                await asyncio.wait_for(socket.recv(), 0.1)

    async def test_no_work_before_registration(self):
        async with self.client() as socket:
            await self.fixture.play()
            with self.assertRaises(TimeoutError):
                await asyncio.wait_for(socket.recv(), 0.1)


if __name__ == "__main__":
    unittest.main()
