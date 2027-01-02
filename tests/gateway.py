"""Black-box contract tests. Only starts processes owned by this test."""

import concurrent.futures
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
BINARY = Path(os.getenv("SERVESHIFTAI_BIN", ROOT / "target/debug/serveshiftai"))
API, ADMIN = secrets.token_hex(24), secrets.token_hex(24)


def unused_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def wait(check, seconds=5):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        try:
            if check():
                return
        except (ConnectionRefusedError, ConnectionResetError):
            pass
        time.sleep(0.025)
    raise AssertionError("Condition did not hold before the deadline")


class Gateway(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.port = unused_port()
        self.upstream = unused_port()
        self.folder = Path(self.tmp.name)
        self.fixture = [str(ROOT / "examples/fixture.py"), str(self.upstream)]
        profile = {"demo": {"executable": sys.executable, "args": self.fixture,
                            "port": self.upstream}}
        (self.folder / "profiles.json").write_text(json.dumps(profile))
        self.log = (self.folder / "stderr").open("wb")
        self.addCleanup(self.log.close)
        self.start()
        self.request = {"model": "demo-chat", "messages": [{"role": "user",
                        "content": "test-private-sentinel"}]}
        self.catalog = self.status()["catalog"]
        self.spec = self.catalog["services"][0]
        self.spec.update(backend="process", port=self.upstream, idle_ms=2000)

    def fresh(self, filename="fresh.sqlite"):
        self.stop()
        env = dict(os.environ)
        for var in ("SERVESHIFTAI_API_TOKEN", "SERVESHIFTAI_ADMIN_TOKEN"):
            env.pop(var, None)
        self.daemon = subprocess.Popen(
            [str(BINARY), "--port", str(self.port), "--demo", "--db", filename],
            cwd=self.folder, stderr=self.log, env=env)
        self.addCleanup(self.stop)
        wait(lambda: self.call("/health")[0] == 200)

    def test_atomic_setup_and_dashboard_session(self):
        self.fresh()
        local = {"Origin": f"http://127.0.0.1:{self.port}"}
        setup = {"name": "admin", "password": secrets.token_hex(18)}
        def claim(headers=local):
            return self.call("/auth/setup", "", "POST", setup, headers)
        self.assertTrue(self.call("/auth/setup")[1]["required"])
        self.assertEqual(claim({"Origin": "http://example.com"})[0], 403)
        self.assertEqual(claim({})[0], 403)
        self.assertEqual(self.call("/admin/status", "")[0], 401)
        self.assertEqual(self.call("/v1/models", "")[0], 401)
        self.fresh()
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            replies = list(pool.map(claim, [local, local]))
        self.assertEqual(sorted(x[0] for x in replies), [200, 409])
        session = next(x[1]["session"] for x in replies if x[0] == 200)
        self.assertEqual(self.call("/admin/status", session)[1]["role"], "owner")
        self.assertFalse(self.call("/admin/accounts", session)[1]["keys"])
        self.assertEqual(self.call("/admin/accounts", session, "POST",
                                   {"action": "delete", "name": "admin"})[0], 422)
        self.assertEqual(self.call("/v1/models", session)[0], 401)
        headers = {"Authorization": "Session " + session}
        self.assertEqual(self.call("/v1/chat/completions", "", "POST", self.request, headers)[0], 200)
        self.assertEqual(self.call("/admin/me", session, "POST", {"action": "logout"})[0], 200)
        self.assertEqual(self.call("/v1/models", extra=headers)[0], 401)
        self.fresh()
        self.assertFalse(self.call("/auth/setup")[1]["required"])
        self.assertEqual(claim()[0], 409)
        self.assertEqual(self.call("/auth/login", "", "POST", dict(setup, action="login"))[0], 200)

    def test_maintenance_requires_owner_session(self):
        path = "/admin/maintenance"
        def action(token, kind):
            return self.call(path, token, "POST", dict(action=kind))
        self.assertEqual(action(ADMIN, "logs")[0], 403)
        self.assertEqual(action(API, "logs")[0], 401)
        owner = self.call("/admin/setup", ADMIN, "POST",
                          dict(name="owner", password=secrets.token_hex(18)))[1]["session"]
        self.assertEqual(action(owner, "restore")[0], 403)
        self.assertEqual(self.chat()[0], 200)
        code, data = action(owner, "logs")
        self.assertEqual(code, 200)
        self.assertFalse(data["managed"])
        self.assertIn("/v1/chat/completions", [e["action"] for e in data["events"]])
        self.assertNotIn("test-private-sentinel", json.dumps(data))
        self.assertNotIn(owner, json.dumps(data))

    def test_live_snapshot_and_restore(self):
        self.stop()
        self.start(["--db", "registry.sqlite"])
        body = dict(name="owner", password=secrets.token_hex(18))
        session = self.call("/admin/setup", ADMIN, "POST", body)[1]["session"]
        for name, data in [("packages.json", "[]"), ("workflows.json", "{}")]:
            (self.folder / name).write_text(data)
        def run(*args):
            return subprocess.run([sys.executable, str(ROOT / "scripts/snapshot.py"), *args],
                                  cwd=self.folder, capture_output=True, text=True)
        saved = run("backup", ".", "snapshots")
        self.assertEqual(saved.returncode, 0, saved.stderr)
        snapshot = Path(saved.stdout.strip())
        restored = run("restore", snapshot, "restored")
        self.assertEqual(restored.returncode, 0, restored.stderr)
        self.assertNotEqual(run("restore", snapshot, "restored").returncode, 0)
        (self.folder / snapshot / "profiles.json").write_text("{}")
        self.assertNotEqual(run("restore", snapshot, "tampered").returncode, 0)
        self.assertFalse((self.folder / "tampered").exists())
        self.assertEqual(self.call("/admin/status", session)[0], 200)
        self.stop()
        self.start(["--db", "restored/registry.sqlite"])
        self.assertEqual(self.call("/admin/status", session)[0], 401)
        self.assertEqual(self.call("/auth/login", "", "POST", dict(action="login", **body))[0], 200)
        self.assertEqual(self.status()["catalog"]["services"][0]["id"], "demo")

    def test_setup_invitation(self):
        path = "/admin/setup/invite"
        def invite():
            code, data = self.call(path, ADMIN, "POST")
            self.assertEqual(code, 200)
            self.assertEqual(data["expires_in"], 900)
            return {"Authorization": "Setup " + data["ticket"],
                    "Origin": f"http://127.0.0.1:{self.port}"}

        self.assertEqual(self.call(path, API, "POST")[0], 401)
        old = invite()
        current = invite()
        self.assertEqual(self.call("/auth/setup", extra=old)[0], 403)
        self.assertFalse(self.call("/auth/setup")[1]["required"])
        self.assertTrue(self.call("/auth/setup", extra=current)[1]["required"])
        self.assertEqual(self.call("/admin/status", extra=current)[0], 401)
        body = dict(name="newowner", password=secrets.token_hex(18))
        def claim(headers):
            return self.call("/auth/setup", "", "POST", body, headers)[0]
        self.assertEqual(claim(dict(current, Origin="https://example.com")), 403)
        self.assertEqual(claim(old), 403)
        self.stop()
        self.start()
        self.assertEqual(claim(current), 403)
        current = invite()
        self.assertEqual(claim(current), 200)
        self.assertEqual(claim(current), 403)
        self.assertEqual(self.call(path, ADMIN, "POST")[0], 409)

    def test_upgrade_is_owner_only(self):
        self.assertFalse(self.call("/auth/setup")[1]["required"])
        self.fresh("serveshiftai.sqlite")
        self.assertFalse(self.call("/auth/setup")[1]["required"])
        self.stop()
        self.start()
        body = dict(name="localadmin", password=secrets.token_hex(18))
        self.assertEqual(self.call("/admin/setup", API, "POST", body)[0], 401)
        self.assertEqual(self.call("/admin/setup", ADMIN, "POST", body)[0], 200)
        self.assertEqual(self.call("/admin/setup", ADMIN, "POST", body)[0], 409)

    def person(self, name):
        def manage(action, **fields):
            return self.call("/admin/accounts", ADMIN, "POST", dict(action=action, name=name, **fields))
        self.assertEqual(manage("create", role="client")[0], 200)
        return manage("issue", scope="api")[1]["secret"]

    def allow(self, name, services):
        self.assertEqual(self.call("/admin/grants", ADMIN, "POST",
                                   dict(action="limit", name=name, services=services))[0], 200)

    def test_operational_limits_and_alerts(self):
        alice = self.person("alice")
        bob = self.person("bob")
        for name in ("alice","bob"):
            self.allow(name, ["demo"])
        admin = self.call("/admin/setup", ADMIN, "POST",
                          dict(name="root", password=secrets.token_hex(18)))[1]["session"]
        password = secrets.token_hex(18)
        self.call("/admin/accounts", ADMIN, "POST", dict(action="password", name="alice", password=password))
        client = self.call("/auth/login", "", "POST", dict(action="login", name="alice", password=password))[1]["session"]
        for path in ("/admin/limits","/admin/alerts","/admin/gpu-history?hours=1"):
            self.assertEqual(self.call(path, client)[0], 403)
            self.assertEqual(self.call(path, admin)[0], 200)
        self.assertEqual(self.call("/admin/gpu-history?hours=999", admin)[0], 422)
        policy = dict(name="alice",daily=2,rpm=1)
        self.assertEqual(self.call("/admin/limits", client, "POST", policy)[0], 403)
        self.assertEqual(self.call("/admin/limits", admin, "POST", policy)[0], 200)
        rules = dict(temperature=80,vram=95,errors=True,denials=True)
        self.assertEqual(self.call("/admin/alerts", admin, "POST", rules)[0], 200)
        def submit(key):
            return self.call("/v1/chat/completions",key,"POST",self.request)
        self.assertEqual(self.call("/v1/chat/completions",alice,"POST",{})[0],400)
        with concurrent.futures.ThreadPoolExecutor(5) as pool:
            replies = list(pool.map(submit,[alice]*5))
        self.assertEqual(sorted(code for code,_ in replies),[200,429,429,429,429])
        self.assertEqual(submit(bob)[0],200)
        self.assertEqual(self.call("/v1/chat/completions","","POST",self.request,
                                   {"Authorization":"Session "+client})[1]["error"]["code"],"rate_limit_exceeded")
        self.stop()
        self.start()
        self.assertEqual(submit(alice)[0],429)
        self.assertEqual(self.status()["services"][0]["starts"],0)
        policy["rpm"]=0
        self.assertEqual(self.call("/admin/limits",admin,"POST",policy)[0],200)
        self.assertEqual(submit(alice)[0],200)
        self.assertEqual(submit(alice)[1]["error"]["code"],"daily_quota_exceeded")
        inbox=self.call("/admin/alerts",admin)[1]
        self.assertEqual(inbox["rules"],rules)
        self.assertEqual(len(inbox["events"]),2)
        self.assertEqual(self.call("/admin/alerts/ack",admin,"POST",dict(through=inbox["events"][0]["id"]))[0],200)
        self.assertTrue(all(e["seen"] for e in self.call("/admin/alerts",admin)[1]["events"]))
        policy["daily"]=0
        self.call("/admin/limits",admin,"POST",policy)
        self.assertEqual(submit(alice)[0],200)

    def test_password_session_grants_and_totp(self):
        import base64
        import hmac
        user = self.person("alice")
        self.assertEqual(self.call("/v1/models", user)[1]["data"], [])
        self.assertEqual(self.call("/v1/chat/completions", user, "POST", self.request)[0], 404)
        self.assertNotIn("/v1/chat/completions", self.call("/openapi.json", user)[1]["paths"])
        password = secrets.token_hex(18)
        self.assertEqual(self.call("/admin/accounts", ADMIN, "POST",
                                   dict(action="password", name="alice", password=password))[0], 200)
        def login(code=""):
            return self.call("/auth/login", "", "POST", dict(action="login", name="alice",
                                                             password=password, code=code))
        session = login()[1]["session"]
        self.assertEqual(self.call("/v1/models", session)[0], 401)
        self.assertEqual(self.call("/admin/status", session)[1]["services"], [])
        self.assertEqual(self.call("/admin/grants", session)[0], 403)
        self.assertEqual(self.call("/admin/services/demo/start", session, "POST")[0], 403)
        self.allow("alice", ["demo"])
        self.assertEqual(self.call("/v1/chat/completions", user, "POST", self.request)[0], 200)
        self.assertEqual(len(self.call("/admin/status", session)[1]["services"]), 1)
        def preview():
            return self.call("/v1/chat/completions", "", "POST", self.request,
                             {"Authorization": "Session " + session})[0]
        self.assertEqual(preview(), 200)
        self.assertEqual(self.call("/admin/usage", session)[0], 403)
        self.assertEqual(self.call("/admin/usage", ADMIN)[1],
                         [dict(name="alice", service="demo", today=2, month=2)])
        self.allow("alice", [])
        self.assertEqual(preview(), 404)
        self.assertEqual(self.call("/v1/chat/completions", user, "POST", self.request)[0], 404)
        setup = self.call("/admin/me", session, "POST", dict(action="totp-start", password=password))[1]
        seed = setup["options"]["seed"]
        key = base64.b32decode(seed + "=" * (-len(seed) % 8))
        digest = hmac.digest(key, (int(time.time()) // 30).to_bytes(8, "big"), "sha1")
        offset = digest[-1] & 15
        code = str((int.from_bytes(digest[offset:offset+4], "big") & 0x7fffffff) % 1000000).zfill(6)
        self.assertEqual(self.call("/admin/me", session, "POST", dict(action="totp-confirm",
                         nonce=setup["nonce"], code=code))[0], 200)
        self.assertEqual(self.call("/admin/status", session)[0], 401)
        self.assertEqual(login()[0], 401)
        self.assertEqual(login(code)[0], 401)
        self.assertNotIn(seed, json.dumps(self.call("/admin/accounts", ADMIN)))

    def test_viewer_and_legacy_keys_cannot_use_session_inference(self):
        account = dict(name="member")
        password = secrets.token_hex(20)
        def change(action, **fields):
            return self.call("/admin/accounts", ADMIN, "POST", dict(account, action=action, **fields))
        def preview(value):
            return self.call("/v1/chat/completions", "", "POST", self.request,
                             {"Authorization": "Session " + value})[0]
        self.assertEqual(change("create", role="operator")[0], 200)
        self.allow("member", ["demo"])
        for key in [ADMIN, API, change("issue", scope="console")[1]["secret"],
                    change("issue", scope="api")[1]["secret"]]:
            self.assertEqual(preview(key), 401)
        self.assertEqual(change("password", password=password)[0], 200)
        def login():
            return self.call("/auth/login", "", "POST",
                             dict(account, action="login", password=password))[1]["session"]
        old = login()
        self.assertEqual(preview(old), 200)
        self.assertEqual(change("update", role="viewer", enabled=True)[0], 200)
        self.assertEqual(preview(old), 401)
        viewer = login()
        self.assertEqual(len(self.call("/admin/status", viewer)[1]["services"]), 1)
        self.assertEqual(preview(viewer), 401)

    def test_account_scopes_roles_and_revocation(self):
        def change(action, name="sam", **fields):
            return self.call("/admin/accounts", ADMIN, "POST",
                             dict(action=action, name=name, **fields))
        self.assertEqual(change("create", role="operator")[0], 200)
        self.assertEqual(change("create", role="admin")[0], 422)
        api = change("issue", scope="api")[1]
        console = change("issue", scope="console")[1]["secret"]
        self.assertEqual(self.call("/admin/status", api["secret"])[0], 401)
        self.assertEqual(self.call("/v1/models", console)[0], 401)
        self.assertEqual(self.call("/admin/status", console)[1]["role"], "operator")
        self.assertEqual(self.call("/admin/catalog", console, "PUT", {})[0], 403)
        self.assertEqual(self.call("/admin/accounts", console)[0], 403)
        self.assertNotIn(api["secret"], json.dumps(self.call("/admin/accounts", ADMIN)))
        self.stop()
        self.start()
        self.assertEqual(self.call("/v1/models", api["secret"])[0], 200)
        for role, enabled, expected in [("viewer", True, 403), ("operator", False, 401),
                                        ("admin", True, 202)]:
            self.assertEqual(change("update", role=role, enabled=enabled)[0], 200)
            self.assertEqual(self.call("/admin/services/demo/auto", console, "POST")[0], expected)
        self.assertEqual(self.call("/admin/accounts", console)[0], 403)
        self.assertEqual(change("revoke", name=api["id"])[0], 200)
        self.assertEqual(self.call("/v1/models", api["secret"])[0], 401)
        self.assertEqual(change("delete")[0], 200)
        self.assertEqual(self.call("/admin/status", console)[0], 401)
        self.assertFalse(self.call("/admin/accounts", ADMIN)[1]["keys"])

    def test_install_verifies_and_never_overwrites(self):
        import hashlib
        self.stop()
        source, target = self.folder / "source", self.folder / "weights"
        source.write_bytes(b"model")
        asset = dict(source=str(source), target=str(target), bytes=5,
                     sha256=hashlib.sha256(b"model").hexdigest())
        service = dict(self.spec, id="extra", aliases=["extra"], backend="mock", port=0)
        (self.folder / "packages.json").write_text(json.dumps([dict(service=service, files=[asset])]))
        self.start(["--packages", "packages.json"])
        def install():
            return self.call("/admin/packages/extra", ADMIN, "POST")[0]
        self.assertNotIn(str(source), json.dumps(self.call("/admin/packages", ADMIN)))
        source.write_bytes(b"wrong")
        self.assertEqual(install(), 502)
        self.assertFalse(target.exists())
        self.assertEqual(len(self.status()["catalog"]["services"]), 1)
        source.write_bytes(b"model")
        target.write_bytes(b"other")
        self.assertEqual(install(), 502)
        self.assertEqual(target.read_bytes(), b"other")
        target.unlink()
        self.assertEqual(install(), 200)
        self.assertEqual(target.read_bytes(), b"model")
        self.assertEqual(install(), 409)
        self.assertTrue(self.call("/admin/packages", ADMIN)[1][0]["registered"])

    def start(self, extra_args=()):
        self.daemon = subprocess.Popen(
            [str(BINARY), "--port", str(self.port), "--demo", "--profiles", "profiles.json", *extra_args],
            cwd=self.folder, stderr=self.log,
            env=dict(os.environ, SERVESHIFTAI_API_TOKEN=API, SERVESHIFTAI_ADMIN_TOKEN=ADMIN))
        self.addCleanup(self.stop)
        wait(lambda: self.call("/health")[0] == 200)

    def stop(self):
        if self.daemon.poll() is None:
            self.daemon.terminate()
            self.daemon.wait(timeout=6)

    def call(self, path, token=API, method="GET", data=None, extra=None):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        try:
            conn.request(method, path, None if data is None else json.dumps(data),
                         {"Authorization": "Bearer " + token, "Content-Type": "application/json", **(extra or {})})
            response = conn.getresponse()
            body = response.read()
            return response.status, json.loads(body) if body else None
        finally:
            conn.close()

    def status(self):
        return self.call("/admin/status", ADMIN)[1]

    def save(self):
        return self.call("/admin/catalog", ADMIN, "PUT", self.catalog)[0]

    def chat(self):
        return self.call("/v1/chat/completions", API, "POST", self.request)

    def cli(self, *args):
        env = dict(os.environ, SERVESHIFTAI_ADMIN_TOKEN=ADMIN)
        env.pop("SERVESHIFTAI_API_TOKEN", None)
        return subprocess.check_output(
            [str(BINARY), "--port", str(self.port), *args], env=env, text=True, timeout=8)

    def raw_call(self, path, token=API, method="GET", data=None, extra=None):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        try:
            headers = {"Authorization": "Bearer " + token, **(extra or {})}
            if data is not None:
                headers["Content-Type"] = "application/json"
            conn.request(method, path, None if data is None else json.dumps(data), headers)
            response = conn.getresponse()
            return response.status, response.getheader("Content-Type", ""), response.read()
        finally:
            conn.close()

    def test_speech_endpoint_and_audio_streaming(self):
        self.spec.update(protocol="speech")
        self.assertEqual(self.save(), 200)
        for bad in (
            {"model": "demo-chat", "input": "   ", "voice": "female"},
            {"model": "demo-chat", "input": "hello"},
            {"model": "demo-chat", "input": "hello", "voice": "female", "response_format": "exe"},
            {"model": "demo-chat", "input": "hello", "voice": "female", "speed": 9.0},
            {"model": "demo-chat", "input": "hello", "voice": "female", "stream": True},
        ):
            self.assertEqual(self.call("/v1/audio/speech", API, "POST", bad)[0], 400)
        self.assertEqual(self.chat()[0], 404)
        self.assertEqual(self.call("/v1/detections", API, "POST", {
            "model": "demo-chat",
            "image": "data:image/png;base64,iVBORw0KGgo=",
        })[0], 404)
        self.assertEqual(self.status()["services"][0]["starts"], 0)
        paths = self.call("/openapi.json")[1]["paths"]
        self.assertIn("/v1/audio/speech", paths)
        self.assertIn("audio/wav", paths["/v1/audio/speech"]["post"]["responses"]["200"]["content"])
        code, mime, body = self.raw_call(
            "/v1/audio/speech", API, "POST",
            {"model": "demo-chat", "input": "123", "voice": "female", "response_format": "wav", "speed": 1.0},
        )
        self.assertEqual(code, 200)
        self.assertEqual(mime, "audio/wav")
        self.assertTrue(body.startswith(b"RIFF") and b"WAVE" in body[:16])
        code, mime, body = self.raw_call(
            "/v1/audio/speech", API, "POST",
            {"model": "demo-fast", "input": "123", "voice": "male", "response_format": "pcm"},
        )
        self.assertEqual(code, 200)
        self.assertEqual(mime, "audio/pcm")
        self.assertEqual(body, b"\x00\x00\x01\x00")
        self.assertEqual(self.status()["services"][0]["starts"], 1)

    def test_detection_endpoint_and_ssrf_guard(self):
        self.spec.update(protocol="detection")
        self.assertEqual(self.save(), 200)
        sample = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
        for bad in (
            {"model": "demo-chat", "image": "http://127.0.0.1/secret.png"},
            {"model": "demo-chat", "image": "file:///etc/passwd"},
            {"model": "demo-chat", "image": "data:text/html;base64,PGgxPg=="},
            {"model": "demo-chat", "image": sample.replace("image/png", "image/jpeg")},
            {"model": "demo-chat", "image": "data:image/png;base64,eA=="},
            {"model": "demo-chat", "image": sample + "==="},
            {"model": "demo-chat", "image": sample, "threshold": 1.5},
            {"model": "demo-chat", "image": sample, "max_detections": 0},
            {"model": "demo-chat", "image": sample, "stream": True},
        ):
            self.assertEqual(self.call("/v1/detections", API, "POST", bad)[0], 400)
        self.assertEqual(self.chat()[0], 404)
        self.assertEqual(self.call("/v1/audio/speech", API, "POST", {
            "model": "demo-chat", "input": "hi", "voice": "female"
        })[0], 404)
        self.assertEqual(self.status()["services"][0]["starts"], 0)
        paths = self.call("/openapi.json")[1]["paths"]
        self.assertIn("/v1/detections", paths)
        code, value = self.call("/v1/detections", API, "POST", {
            "model": "demo-fast", "image": sample, "threshold": 0.4, "max_detections": 10, "labels": ["bicycle"]
        })
        self.assertEqual(code, 200)
        self.assertEqual(value["seen"]["model"], self.spec["model"])
        self.assertFalse(value["auth"])
        self.assertEqual(value["data"][0]["label"], "bicycle")

    def test_comfy_server_cannot_be_aliased_by_another_service(self):
        self.spec.update(protocol="comfy", aliases=[], model="", concurrency=1,
                         backend="http", port=unused_port())
        self.catalog["services"].append(dict(self.spec, id="other"))
        self.assertEqual(self.save(), 422)
        self.catalog["services"].pop()
        self.assertEqual(self.save(), 200)

    def test_custom_comfy_workflow_and_archive_retention(self):
        workflows = {
            "demo": {
                "name": "Synthetic PNG keyframe",
                "output": {"node": "3", "subfolder": "ServeShiftAI", "format": "png", "max_mib": 4},
                "inputs": [
                    {"node": "1", "field": "text", "kind": "string", "max_len": 200, "non_empty": True},
                    {"node": "2", "field": "steps", "kind": "integer", "min": 4, "max": 20},
                ],
                "graph": {
                    "1": {"class_type": "CLIPTextEncode", "inputs": {"text": "sunrise"}},
                    "2": {"class_type": "KSampler", "inputs": {"steps": 8}},
                    "3": {"class_type": "SaveImage", "inputs": {"images": ["2", 0], "filename_prefix": "ServeShiftAI/frame"}},
                },
            }
        }
        wf_file = self.folder / "workflows.json"
        wf_file.write_text(json.dumps(workflows))
        self.stop()
        self.start(("--workflows", str(wf_file), "--archive-max-jobs", "2", "--archive-max-mib", "1"))
        self.catalog = self.status()["catalog"]
        self.spec = self.catalog["services"][0]
        self.spec.update(backend="process", port=self.upstream, protocol="comfy",
                         aliases=[], model="", concurrency=1, idle_ms=2000)
        self.assertEqual(self.save(), 200)
        self.assertEqual(self.status()["workflow_names"]["demo"],"Synthetic PNG keyframe")
        self.assertFalse(self.call("/comfy/demo/workflow")[1]["builtin_wan"])
        root = "/comfy/demo/"
        body = self.call(root + "workflow")[1]
        self.assertEqual(body["workflow"]["format"], "png")
        self.assertEqual(body["workflow"]["content_type"], "image/png")
        bad = json.loads(json.dumps(body))
        bad["prompt"]["3"]["inputs"]["filename_prefix"] = "../escape"
        self.assertEqual(self.call(root + "prompt", API, "POST", bad)[0], 422)
        bad2 = json.loads(json.dumps(body))
        bad2["prompt"]["2"]["inputs"]["steps"] = 99
        self.assertEqual(self.call(root + "prompt", API, "POST", bad2)[0], 422)
        self.assertEqual(self.status()["services"][0]["starts"], 0)
        schema = self.call("/openapi.json")[1]["paths"]
        self.assertIn("image/png", schema[root + "view"]["get"]["responses"]["200"]["content"])
        self.assertIn("delete", schema[root + "history/{id}"])

        alice, bob = self.person("alice"), self.person("bob")
        self.assertEqual(self.call(root + "history", bob)[0], 404)
        self.allow("alice", ["demo"])
        self.allow("bob", ["demo"])
        code, ticket = self.call(root + "prompt", alice, "POST", body)
        self.assertEqual(code, 200)
        owned = ticket["prompt_id"]
        self.assertEqual(self.call(root + "interrupt", bob, "POST", ticket)[0], 404)
        wait(lambda: self.call(root + "history", alice)[1][owned]["status"]["completed"])
        self.assertEqual(self.call(root + "history", bob)[1], {})
        self.assertEqual(self.call(root + "history/" + owned, bob)[1], {})
        self.assertEqual(self.call(root + "queue", bob)[1]["archive"]["stored_media"], 0)
        self.assertEqual(self.call(root + "history/" + owned, bob, "DELETE")[0], 404)
        file = root + "view?filename=" + owned + ".png"
        self.assertEqual(self.raw_call(file, bob)[0], 404)
        self.assertEqual(self.raw_call(file, API)[0], 404)
        self.assertEqual(self.raw_call(file, alice)[0], 200)
        rotated = self.call("/admin/accounts", ADMIN, "POST",
                            dict(action="issue", name="alice", scope="api"))[1]["secret"]
        self.assertEqual(self.raw_call(file, rotated)[0], 200)
        self.allow("alice", [])
        self.assertEqual(self.raw_call(file, rotated)[0], 404)
        self.assertEqual(self.call("/admin/accounts", ADMIN, "POST", dict(action="delete", name="alice"))[0], 200)
        fresh = self.person("alice")
        self.allow("alice", ["demo"])
        self.assertEqual(self.raw_call(file, fresh)[0], 404)

        ids = []
        for idx in range(3):
            req = json.loads(json.dumps(body))
            req["prompt"]["1"]["inputs"]["text"] = f"frame {idx}"
            code, ticket = self.call(root + "prompt", API, "POST", req)
            self.assertEqual(code, 200)
            key = ticket["prompt_id"]
            ids.append(key)
            if idx == 0:
                self.assertEqual(self.call(root + "history/" + key, API, "DELETE")[0], 409)
            wait(lambda k=key: self.call(root + "history/" + k)[1][k]["status"]["status_str"] == "success")
        # Retention cap (2 terminal jobs) pruned ids[0] while keeping ids[1] and ids[2].
        hist = self.call(root + "history")[1]
        self.assertNotIn(ids[0], hist)
        self.assertIn(ids[1], hist)
        self.assertIn(ids[2], hist)
        code, mime, data = self.raw_call(root + "view?filename=" + ids[2] + ".png")
        self.assertEqual(code, 200)
        self.assertEqual(mime, "image/png")
        self.assertTrue(data.startswith(b"\x89PNG\r\n\x1a\n"))
        self.assertEqual(self.raw_call(root + "view?filename=" + ids[2] + ".mp4")[0], 404)
        q = self.call(root + "queue")[1]
        self.assertEqual(q["archive"]["max_jobs_per_service"], 2)
        self.assertEqual(q["archive"]["stored_media"], 2)
        self.assertEqual(self.call(root + "history/" + ids[2], API, "DELETE")[0], 204)
        self.assertEqual(self.call(root + "history/" + ids[2])[1], {})
        self.assertEqual(self.raw_call(root + "view?filename=" + ids[2] + ".png")[0], 404)

    def test_protocol_admission_and_model_mapping(self):
        self.spec.update(protocol="embeddings")
        self.assertEqual(self.save(), 200)
        data = {"model": "demo-chat", "input": ["query: test"]}
        self.assertEqual(self.chat()[0], 404)
        self.assertEqual(self.call("/v1/responses", API, "POST", data)[0], 404)
        self.assertEqual(self.status()["reserved"], 0)
        paths = self.call("/openapi.json")[1]["paths"]
        self.assertIn("/v1/embeddings", paths)
        self.assertNotIn("/v1/chat/completions", paths)
        code, value = self.call("/v1/embeddings", API, "POST", data)
        self.assertEqual(code, 200)
        self.assertEqual(value["seen"]["model"], self.spec["model"])
        self.assertFalse(value["auth"])

    def test_stateless_responses(self):
        self.spec.update(protocol="chat_responses")
        self.assertEqual(self.save(), 200)
        data = {"model": "demo-fast", "input": "test"}
        for key in ("background", "store", "previous_response_id"):
            self.assertEqual(self.call("/v1/responses", API, "POST", {**data, key: True})[0], 400)
        self.assertEqual(self.status()["reserved"], 0)
        code, value = self.call("/v1/responses", API, "POST", data)
        self.assertEqual(code, 200)
        self.assertIs(value["seen"]["store"], False)
        self.assertFalse(value["auth"])
        self.assertEqual(self.chat()[0], 200)

    def test_render_survives_disconnect_drain_and_reload(self):
        self.spec.update(protocol="comfy", aliases=[], model="", concurrency=1, idle_ms=10)
        self.assertEqual(self.save(), 200)
        root = "/comfy/demo/"
        body = self.call(root + "workflow")[1]
        self.assertEqual(self.call(root + "prompt", ADMIN, "POST", body)[0], 401)
        self.assertEqual(self.call(root + "ws", ADMIN)[0], 401)
        self.assertEqual(self.call(root + "prompt", API, "POST", {"prompt": {}})[0], 422)
        self.assertEqual(self.status()["reserved"], 0)
        code, ticket = self.call(root + "prompt", API, "POST", body)
        self.assertEqual(code, 200)
        key = ticket["prompt_id"]
        self.assertEqual(self.call("/admin/services/demo/drain", ADMIN, "POST")[0], 409)
        self.assertEqual(self.call(root + "history")[1][key]["status"]["status_str"], "running")
        queue = self.call(root + "queue")[1]
        self.assertEqual(queue["queue_running"][0][1], key)
        self.assertNotIn("inputs", str(queue))
        self.assertEqual(self.call(root + "interrupt", API, "POST", {"prompt_id": "other"})[0], 404)
        wait(lambda: self.status()["reserved"] == 0)
        self.stop()
        self.start()
        record = self.call(root + "history/" + key)[1][key]
        self.assertTrue(record["status"]["completed"])
        self.assertNotIn("inputs", str(record))
        url = root + "view?filename=" + key + ".mp4"
        self.assertEqual(self.call(url, ADMIN)[0], 401)
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        conn.request("GET", url, headers={"Authorization": "Bearer " + API})
        self.assertEqual(conn.getresponse().read(), b"testftypfixture")
        conn.close()
        self.assertEqual(self.status()["reserved"], 0)
        key = self.call(root + "prompt", API, "POST", body)[1]["prompt_id"]
        self.assertEqual(self.call(root + "interrupt", API, "POST", {"prompt_id": key})[0], 202)
        wait(lambda: self.status()["reserved"] == 0)
        self.assertEqual(self.call(root + "history")[1][key]["status"]["status_str"], "error")

    def test_admin_cli_and_telemetry(self):
        wait(lambda: self.status()["host"] is not None)
        status = json.loads(self.cli("status"))
        self.assertIn("MiB available", self.cli("watch", "--count", "1"))
        self.assertGreater(status["host"]["threads"], 0)
        self.assertGreater(status["host"]["ram_total_mib"], 0)
        self.assertEqual(status["profiles"], {"demo": self.upstream})
        self.assertNotIn(self.fixture[0], str(status))
        self.assertNotIn(ADMIN, str(status))
        self.assertTrue(json.loads(self.cli("probe", "demo"))["synthetic"])
        self.assertEqual(self.status()["reserved"], 0)
        self.cli("start", "demo")
        wait(lambda: self.status()["services"][0]["state"] == "ready")
        self.assertTrue(self.status()["services"][0]["pinned"])
        self.cli("auto", "demo")
        self.assertFalse(self.status()["services"][0]["pinned"])
        self.cli("drain", "demo")
        wait(lambda: self.status()["reserved"] == 0)
        self.cli("stop", "demo")
        self.assertEqual(self.chat()[0], 404)
        self.stop()
        self.start()
        self.assertFalse(self.status()["catalog"]["services"][0]["enabled"])
        self.cli("auto", "demo")
        self.assertEqual(self.chat()[0], 200)

    def test_openapi_mock_and_cli_apply(self):
        ops = json.loads(self.cli("openapi", str(ROOT / "examples/detection.yaml")))
        catalog = json.loads(self.cli("export"))
        self.assertEqual(len(ops), 2)
        catalog["services"][0].update(model="", aliases=[], operations=ops)
        file = self.folder / "catalog.json"
        file.write_text(json.dumps(catalog))
        self.cli("apply", str(file))
        self.assertEqual(self.call("/v1/models")[1]["data"], [])
        self.assertEqual(self.call("/services/demo/detect", ADMIN, "POST", {})[0], 401)
        for url in ["detect", "jobs/1/reset", "jobs/a%2fb"]:
            self.assertEqual(self.call("/services/demo/" + url)[0], 404)
        self.assertEqual(self.status()["reserved"], 0)
        self.assertEqual(self.call("/services/demo/jobs/23"), (200, {"status": "ready"}))
        code, value = self.call("/services/demo/detect", API, "POST", {})
        self.assertEqual(code, 200)
        self.assertEqual(value["objects"][0]["label"], "bicycle")
        self.assertEqual(self.status()["services"][0]["starts"], 1)

    def test_openapi_contract_and_separate_upstream_auth(self):
        path = "/v1/chat/completions"
        self.assertEqual(self.call("/openapi.json", ADMIN)[0], 401)
        spec = self.call("/openapi.json")[1]
        self.assertEqual(spec["openapi"], "3.0.3")
        self.assertIn(path, spec["paths"])
        self.assertEqual(spec["components"]["securitySchemes"]["Gateway"]["scheme"], "bearer")
        response = {"description": "OK"}
        operation = {"summary": "Test fixture", "responses": {"200": response},
                     "parameters": [{"in": "query", "name": "region", "schema": {"type": "string",
                                     "default": "west"}}],
                     "requestBody": {"content": {"application/json": {"example": self.request}}}}
        schemes = {"user": {"type": "http", "scheme": "basic"},
                   "token": {"type": "http", "scheme": "bearer"},
                   "key": {"type": "apiKey", "in": "header", "name": "X-API-Key"}}
        doc = {"openapi": "3.0.3", "paths": {path: {"post": operation}},
               "components": {"securitySchemes": schemes}, "security": [{s: []} for s in schemes]}
        status, ops = self.call("/admin/openapi", ADMIN, "POST", doc)
        self.assertEqual(status, 200)
        self.assertEqual(ops[0]["input"]["body"], self.request)
        self.assertEqual(ops[0]["input"]["query"][0]["example"], "west")
        self.spec.update(model="", aliases=[], operations=ops)
        self.assertEqual(self.save(), 200)
        route = "/services/demo" + path
        schema = self.call("/admin/services/demo/openapi.json", ADMIN)[1]
        self.assertIn(route, schema["paths"])
        self.assertNotIn(ADMIN, str(schema))
        self.assertEqual(len(schema["paths"][route]["post"]["security"]), 3)
        self.assertEqual(self.call(route, API, "POST", self.request)[0], 401)
        self.assertEqual(self.status()["reserved"], 0)
        for header, value, field in [
            ("X-ServeShift-Authorization", "Bearer test-upstream", "fixture_bearer"),
            ("X-ServeShift-Authorization", "Basic YTpi", "fixture_basic"),
            ("X-ServeShift-Key", "fixture-key", "fixture_key"),
        ]:
            status, result = self.call(route, API, "POST", self.request, {header: value})
            self.assertEqual(status, 200)
            self.assertTrue(result["test"][field])
        self.assertNotIn("test-upstream", str(self.status()))

    def test_custom_forwarding_and_probe(self):
        self.spec.update(model="", aliases=[], operations=[
            {"method": "POST", "path": "/v1/chat/completions", "status": 200, "example": {}}
        ])
        self.assertEqual(self.save(), 200)
        self.assertFalse(json.loads(self.cli("probe", "demo"))["ready"])
        self.assertEqual(self.status()["reserved"], 0)
        code, value = self.call("/services/demo/v1/chat/completions", API, "POST", self.request)
        self.assertEqual(code, 200)
        self.assertEqual(value["test"]["seen"], self.request)
        self.assertFalse(value["test"]["auth"] or value["test"]["secret"])
        self.assertTrue(json.loads(self.cli("probe", "demo"))["ready"])

    def test_concurrent_cold_start_passthrough_and_drain(self):
        self.assertEqual(self.save(), 200)
        models = self.call("/v1/models")[1]["data"]
        self.assertEqual([m["id"] for m in models], self.spec["aliases"])
        self.assertEqual(self.status()["reserved"], 0)
        self.request.update(tools=[{"type": "function", "function": {"name": "ping"}}],
                            reasoning_effort="low", response_format={"type": "json_object"})
        self.request["messages"][0]["content"] = [{"type": "text", "text": "test-private-sentinel"}]
        with concurrent.futures.ThreadPoolExecutor(8) as pool:
            replies = list(pool.map(lambda _: self.chat(), range(8)))
        self.assertEqual(len({v["test"]["pid"] for _, v in replies}), 1)
        for code, value in replies:
            self.assertEqual(code, 200)
            self.assertFalse(value["test"]["auth"] or value["test"]["secret"])
            self.assertEqual(value["test"]["seen"], dict(self.request, model="synthetic"))
            self.assertEqual(value["choices"][0]["message"]["tool_calls"][0]["function"]["name"], "ping")
        self.assertEqual(self.chat()[0], 200)
        self.assertEqual(self.status()["services"][0]["starts"], 1)
        wait(lambda: self.status()["services"][0]["active"] == 0)
        self.assertEqual(self.call("/admin/services/demo/drain", ADMIN, "POST")[0], 202)
        wait(lambda: self.status()["reserved"] == 0)
        self.assertNotIn(b"test-private-sentinel", (self.folder / "stderr").read_bytes())

    def test_stream_lifetime_and_client_disconnect(self):
        self.spec.update(idle_ms=50)
        self.assertEqual(self.save(), 200)
        for cancel in (False, True):
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
            try:
                conn.request("POST", "/v1/chat/completions", json.dumps(dict(self.request, stream=True)),
                             {"Authorization": "Bearer " + API, "Content-Type": "application/json"})
                response = conn.getresponse()
                self.assertEqual(response.status, 200)
                self.assertTrue(response.readline().startswith(b"data: "))
                time.sleep(0.11)
                self.assertEqual(self.status()["services"][0]["active"], 1)
                self.assertEqual(self.call("/admin/services/demo/drain", ADMIN, "POST")[0], 409)
                if not cancel:
                    self.assertTrue(response.read().endswith(b"data: [DONE]\n\n"))
                response.close()
            finally:
                conn.close()
            wait(lambda: self.status()["reserved"] == 0)

    def test_auth_validation_persistence(self):
        self.assertEqual(self.call("/admin/status", API)[0], 401)
        self.assertEqual(self.call("/v1/models", ADMIN)[0], 401)
        self.assertEqual(self.call("/v1/models", "")[0], 401)
        for key, invalid in (("slots", 3), ("aliases", ["a", "a"]), ("readiness", "//external"),
                             ("backend", "shell"), ("port", self.port), ("executable", "/bin/sh")):
            with self.subTest(key=key):
                previous = self.spec.copy()
                self.spec[key] = invalid
                self.assertIn(self.save(), (400, 422))
                self.spec.clear()
                self.spec.update(previous)
        self.spec["enabled"] = False
        self.assertEqual(self.save(), 200)
        self.assertEqual(self.save(), 409)
        self.stop()
        self.start()
        self.assertEqual(self.call("/v1/models")[1]["data"], [])
        self.assertEqual(self.chat()[0], 404)

    def test_external_service_survives_gateway_shutdown(self):
        port = unused_port()
        engine = subprocess.Popen([sys.executable, self.fixture[0], str(port)])
        try:
            self.spec.update(backend="http", id="external", port=port, idle_ms=0)
            self.assertEqual(self.save(), 200)
            self.assertEqual(self.chat()[0], 200)
            wait(lambda: self.status()["reserved"] == 0)
            self.stop()
            self.assertIsNone(engine.poll())
        finally:
            engine.terminate()
            engine.wait(timeout=4)

    def test_abandoned_startup_does_not_hold_slots_until_deadline(self):
        self.spec.update(readiness="/unready", startup_ms=60000, queue_ms=300)
        self.assertEqual(self.save(), 200)
        self.assertEqual(self.chat()[0], 504)
        wait(lambda: self.status()["reserved"] == 0, seconds=2)
        self.assertEqual(self.status()["services"][0]["state"], "cold")

    def test_unrelated_listener_cannot_be_adopted(self):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", self.upstream))
            listener.listen()
            self.assertEqual(self.save(), 200)
            self.assertEqual(self.chat()[0], 503)
            self.assertEqual(self.status()["services"][0]["error"], "port_in_use")
            self.assertEqual(listener.getsockname()[1], self.upstream)

    def test_bad_chat_never_starts_work(self):
        for invalid in ({"model": "missing"}, {"stream": "yes"}, {"messages": []}):
            with self.subTest(invalid=invalid):
                status, _ = self.call("/v1/chat/completions", API, "POST",
                                      dict(self.request, **invalid))
                self.assertIn(status, (400, 404))
        self.assertEqual(self.status()["services"][0]["starts"], 0)

    @unittest.skipUnless(sys.platform.startswith("linux"), "Linux parent-death signal")
    def test_abrupt_daemon_exit_releases_foreground_child(self):
        self.assertEqual(self.save(), 200)
        self.assertEqual(self.chat()[0], 200)
        self.assertTrue(json.loads(self.cli("probe", "demo"))["ready"])
        self.daemon.kill()
        self.daemon.wait(timeout=5)

        def released():
            with socket.socket() as probe:
                return probe.connect_ex(("127.0.0.1", self.upstream)) != 0

        wait(released)
        self.start()
        self.assertEqual(self.chat()[0], 200)
        self.assertEqual(self.status()["services"][0]["starts"], 1)

    @unittest.skipUnless(sys.platform.startswith("linux"), "Linux parent-death signal")
    def test_abrupt_exit_marks_unfinished_render_without_replay(self):
        self.spec.update(protocol="comfy", aliases=[], model="", concurrency=1)
        self.assertEqual(self.save(), 200)
        root = "/comfy/demo/"
        body = self.call(root + "workflow")[1]
        key = self.call(root + "prompt", API, "POST", body)[1]["prompt_id"]
        self.daemon.kill()
        self.daemon.wait(timeout=5)

        def released():
            with socket.socket() as probe:
                return probe.connect_ex(("127.0.0.1", self.upstream)) != 0

        wait(released)
        self.start()
        self.assertEqual(self.call(root + "history")[1][key]["status"]["status_str"], "interrupted")
        self.assertEqual(self.status()["services"][0]["starts"], 0)

    def test_idle_command_owner_session_and_thermal_policy(self):
        path = "/admin/idle-commands"
        body = dict(name="owner", password=secrets.token_hex(18))
        session = self.call("/admin/setup", ADMIN, "POST", body)[1]["session"]
        self.assertEqual(self.call(path, session)[0], 403)
        self.stop()
        self.start(["--allow-idle-commands"])
        session = self.call("/auth/login", "", "POST", dict(body, action="login"))[1]["session"]
        self.assertEqual(self.call(path, ADMIN)[0], 403)
        self.assertEqual(self.call(path, API)[0], 401)
        user = dict(name="assistantadmin", password=secrets.token_hex(18))
        for action in ["create", "password"]:
            payload = dict(action=action, name=user["name"])
            if action == "create":
                payload["role"] = "admin"
            else:
                payload["password"] = user["password"]
            self.assertEqual(self.call("/admin/accounts", session, "POST", payload)[0], 200)
        other = self.call("/auth/login", "", "POST", dict(user, action="login"))[1]["session"]
        self.assertEqual(self.call(path, other)[0], 403)
        self.assertEqual(self.call(path, other, "PUT", {})[0], 403)
        rev = self.call(path, session)[1]["revision"]
        profile = dict(executable=sys.executable, args=["private argument"], port=0)
        edit = dict(id="batch", revision=rev, profile=profile)
        put = lambda data: self.call(path, session, "PUT", data)[0]
        self.assertEqual(put(dict(edit, id="demo")), 409)
        self.assertEqual(put(dict(edit, profile=dict(profile, executable="relative"))), 422)
        self.assertEqual(put(edit), 202)
        self.assertEqual(put(edit), 409)
        self.assertNotIn("private argument", json.dumps(self.status()))
        self.stop()
        self.start(["--allow-idle-commands"])
        session = self.call("/auth/login", "", "POST", dict(body, action="login"))[1]["session"]
        self.assertEqual(self.call(path, session)[1]["commands"]["batch"]["args"], profile["args"])
        catalog = self.status()["catalog"]
        catalog["budget"].update(live=True, gpus={"gpu-a": 8192, "gpu-b": 8192})
        service = catalog["services"][0]
        service.update(id="batch", backend="process", model="", aliases=[], enabled=False,
                       concurrency=1, idle_ms=0, idle={"delay_ms": 5000, "preemptible": True},
                       resources={"gpu_ids": ["gpu-a", "gpu-b"], "exclusive": True, "gpu_count": 2,
                                  "vram_mib": 1536, "ram_mib": 1024, "cpu_threads": 1})
        save = lambda: self.call("/admin/catalog", ADMIN, "PUT", catalog)[0]
        self.assertEqual(save(), 422)
        for cutoff, seconds in [(91, 1), (80, 0), (39, 1800), (80, 86401)]:
            service["idle"]["thermal"] = dict(cutoff_c=cutoff, cooldown_s=seconds)
            self.assertEqual(save(), 422)
        service["idle"]["thermal"] = dict(cutoff_c=80, cooldown_s=1800)
        self.assertEqual(save(), 200)
        self.assertEqual(self.status()["services"][0]["starts"], 0)
        delete = dict(id="batch", remove=True, revision=self.status()["catalog"]["revision"])
        self.assertEqual(put(delete), 409)
        catalog.update(services=[], revision=delete["revision"])
        self.assertEqual(save(), 200)
        self.assertEqual(put(dict(delete, revision=catalog["revision"] + 1)), 202)
        self.assertEqual(self.call(path, session)[1]["commands"], {})

    def test_idle_paused_across_restart(self):
        catalog = self.status()["catalog"]
        service = catalog["services"][0]
        service.update(model="", aliases=[], enabled=False,
                       idle={"delay_ms": 150, "preemptible": True})
        self.assertEqual(self.call("/admin/catalog", ADMIN, "PUT", catalog)[0], 200)
        self.assertEqual(self.chat()[0], 404)
        self.cli("resume", "demo")
        wait(lambda: self.status()["services"][0]["state"] == "ready")
        self.stop()
        self.start()
        wait(lambda: self.status()["services"][0]["state"] == "ready")
        self.cli("pause", "demo")
        wait(lambda: self.status()["reserved"] == 0)
        self.stop()
        self.start()
        time.sleep(.4)
        self.assertEqual(self.status()["services"][0]["starts"], 0)

    def test_readiness_timeout_releases_reservation(self):
        self.spec.update(readiness="/unready", startup_ms=350)
        self.assertEqual(self.save(), 200)
        self.assertEqual(self.chat()[0], 503)
        self.assertEqual(self.status()["reserved"], 0)
        self.assertEqual(self.status()["services"][0]["error"], "startup_timeout")


if __name__ == "__main__":
    unittest.main(verbosity=2)
