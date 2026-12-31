from argparse import Namespace
from contextlib import contextmanager
import importlib.machinery
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch


path = Path(__file__).resolve().parents[1] / "bin/iphone-harness"
loader = importlib.machinery.SourceFileLoader("harness", str(path))
harness = importlib.util.module_from_spec(importlib.util.spec_from_loader("harness", loader))
loader.exec_module(harness)
SE3 = "1 connected, automatic:\n→ controlled Test (iPhone14,6 iOS 27.3.1, 11111111-1111111111111111)"


class Client:
    def __init__(self, inventory=SE3):
        self.inventory = inventory
        self.calls = []

    def call(self, name, arguments):
        self.calls.append((name, arguments))
        if name == "iphone_list_devices":
            return {"content": [{"type": "text", "text": self.inventory}]}
        if name == "iphone_tap":
            return {"isError": True, "content": []}
        return {"content": []}


class HarnessTests(unittest.TestCase):
    def test_flow_binds_search_text_and_avoids_full_screen_result_by_default(self):
        recipe = {"query": True, "steps": [
            {"tool": "iphone_type_text", "text": "$query", "submit": True},
            {"tool": "iphone_wait_for", "text": "검색 결과", "match": "exact"},
        ]}
        text = '생수 "2L" & 냉수'
        plan = harness.compile_flow(recipe, "example.search", text, inspect=False)
        self.assertEqual(plan["steps"][0], {"tool": "iphone_launch_app", "app": "example.search"})
        self.assertEqual(plan["steps"][1]["text"], text)
        self.assertEqual(recipe["steps"][0]["text"], "$query")
        self.assertTrue(plan["stop_on_app_change"])
        self.assertEqual(plan["then"], "none")
        with self.assertRaises(harness.ConnectorError):
            harness.compile_flow(recipe, "example.search", " ", inspect=True)

    def test_cgv_showtimes_opens_official_page_and_waits_for_expected_result(self):
        recipes = json.loads((harness.ROOT / "flows.json").read_text())
        plan = harness.compile_flow(recipes["cgv-web-showtimes"], None, None, inspect=False)
        self.assertEqual(plan["steps"][0], {
            "tool": "iphone_open_url", "url": "https://cgv.co.kr/cnm/movieBook/cinema",
        })
        self.assertEqual(plan["steps"][-1]["tool"], "iphone_wait_for")
        self.assertTrue(plan["stop_on_app_change"])

    def test_guard_refuses_ambiguous_connection(self):
        client = Client(SE3.replace("1 connected", "2 connected"))
        with self.assertRaises(harness.ConnectorError):
            harness.guarded_call(client, "iphone_tap", {"x": 10, "y": 10})
        self.assertEqual(client.calls, [("iphone_list_devices", {})])

    def test_sequence_reuses_connection_and_closes_before_releasing_lease(self):
        client = Client()
        events = []

        @contextmanager
        def connection(*_):
            events.append("connect")
            try:
                yield client
            finally:
                events.append("disconnect")

        @contextmanager
        def lease():
            events.append("lock")
            try:
                yield
            finally:
                events.append("unlock")

        requests = [
            {"id": "status", "tool": "iphone_status"},
            {"id": "elements", "tool": "iphone_list_elements"},
            {"id": "tap", "tool": "iphone_tap", "arguments": {"x": 10, "y": 10}},
            {"id": "later", "tool": "iphone_status"},
        ]
        stdin = io.StringIO("\n".join(map(json.dumps, requests)))
        stdout = io.StringIO()
        with patch.object(harness, "mcp_session", connection), patch.object(harness, "lease", lease), \
                patch("sys.stdin", stdin), patch("sys.stdout", stdout):
            self.assertEqual(harness.run_sequence(Namespace(developer=False, timeout=1)), 1)
        self.assertEqual(events, ["connect", "lock", "disconnect", "unlock"])
        self.assertEqual([json.loads(line)["id"] for line in stdout.getvalue().splitlines()], ["status", "elements", "tap"])
        self.assertNotIn(("iphone_status", {}), client.calls[1:])

    def test_image_output_is_private_and_never_overwrites(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "screen.jpg"
            def image():
                return {"content": [{"type": "image", "data": "eA=="}]}
            result = image()
            harness.save_image(result, path)
            self.assertEqual(path.read_bytes(), b"x")
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            self.assertNotIn("data", result["content"][0])
            with self.assertRaises(FileExistsError):
                harness.save_image(image(), path)

    def test_vault_handoff_uses_no_screen_and_blocks_cli_until_host_auth(self):
        bundle_id = "example.login"
        client = Client()
        call = client.call

        def with_status(name, arguments):
            result = call(name, arguments)
            if name == "iphone_status":
                result["content"] = [{"type": "text", "text": f"Foreground app: {bundle_id}"}]
            return result

        client.call = with_status

        @contextmanager
        def connection(*_):
            yield client

        with tempfile.TemporaryDirectory() as folder:
            lock = Path(folder) / "lock"
            with patch.object(harness, "LOCK", lock), patch.object(harness, "OWNER", lock / "owner"), \
                    patch.object(harness, "mcp_session", connection), patch.object(harness, "require_host_auth") as auth:
                harness.begin_vault("demo", bundle_id)
                auth.assert_called_once_with(check_only=True)
                self.assertEqual(client.calls, [
                    ("iphone_list_devices", {}),
                    ("iphone_launch_app", {"app": bundle_id, "then": "none"}),
                    ("iphone_status", {}),
                ])
                options = Namespace(output=None, developer=False, timeout=1)
                with self.assertRaises(harness.ConnectorError):
                    harness.execute_tool(options, "iphone_screenshot", {})
                with self.assertRaises(harness.ConnectorError):
                    harness.run(Namespace(command="unlock", name="vault-demo"))
                auth.side_effect = harness.ConnectorError("declined")
                with self.assertRaises(harness.ConnectorError):
                    harness.finish_vault()
                self.assertTrue(lock.exists())
                auth.side_effect = None
                harness.finish_vault()
                self.assertFalse(lock.exists())

    def test_vault_releases_lock_if_foreground_is_unverified(self):
        @contextmanager
        def connection(*_):
            yield Client()

        with tempfile.TemporaryDirectory() as folder:
            lock = Path(folder) / "lock"
            with patch.object(harness, "LOCK", lock), patch.object(harness, "OWNER", lock / "owner"), \
                    patch.object(harness, "mcp_session", connection), patch.object(harness, "require_host_auth"):
                with self.assertRaises(harness.ConnectorError):
                    harness.begin_vault("demo", "example.login")
                self.assertFalse(lock.exists())
