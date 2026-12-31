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
    def test_example_compiles_to_a_guarded_batch(self):
        path = Path(__file__).resolve().parents[1] / "examples" / "open-settings.json"
        recipe = json.loads(path.read_text())
        plan = harness.compile_flow(recipe, inspect=False)
        self.assertEqual(plan["steps"], recipe["steps"])
        self.assertTrue(plan["stop_on_app_change"])
        self.assertEqual(plan["then"], "none")
        self.assertEqual(harness.compile_flow(recipe, inspect=True)["then"], "elements")

    def test_invalid_flow_is_rejected_during_offline_validation(self):
        for document in ({"steps": []}, {"steps": [{"tool": "iphone_select_device"}]},
                         {"steps": [{"tool": []}]}, {"steps": [None]}, {"steps": [], "then": "screenshot"}):
            with self.subTest(document=document), self.assertRaises(harness.ConnectorError):
                harness.compile_flow(document, inspect=False)

    def test_guard_refuses_ambiguous_connection(self):
        client = Client(SE3.replace("1 connected", "2 connected"))
        with patch.object(harness, "DEVICE_ID", None), self.assertRaises(harness.ConnectorError):
            harness.DeviceGuard(client).call("iphone_tap", {"x": 10, "y": 10})
        self.assertEqual(client.calls, [("iphone_list_devices", {})])

    def test_explicit_device_can_use_a_multi_device_inventory(self):
        inventory = SE3.replace("1 connected", "2 connected")
        udid = "11111111-" + "1111111111111111"
        with patch.object(harness, "DEVICE_ID", udid), patch.object(harness, "MODEL", None):
            self.assertEqual(harness.selected_device(inventory)["udid"], udid)
            other = inventory.replace(udid, "22222222-" + "2" * 16)
            self.assertIsNone(harness.selected_device(other))

    def test_session_does_not_follow_a_replacement_device_of_the_same_model(self):
        client = Client()
        guard = harness.DeviceGuard(client)
        with patch.object(harness, "DEVICE_ID", None), patch.object(harness, "MODEL", None):
            guard.call("iphone_list_elements", {})
            client.inventory = SE3.replace("11111111", "22222222")
            with self.assertRaisesRegex(harness.ConnectorError, "selected device changed"):
                guard.call("iphone_list_elements", {})
        self.assertEqual(client.calls, [
            ("iphone_list_devices", {}),
            ("iphone_list_elements", {}),
            ("iphone_list_devices", {}),
        ])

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

    def test_session_stops_when_delivery_is_uncertain_even_without_tool_error(self):
        api = Client()
        delegate = api.call

        def with_unknown_delivery(name, arguments):
            if name == "iphone_tap":
                return {"structuredContent": {"delivery": "unknown"}, "content": []}
            return delegate(name, arguments)

        api.call = with_unknown_delivery

        @contextmanager
        def connection(*_):
            yield api

        messages = [
            {"id": "tap", "tool": "iphone_tap", "arguments": {"x": 8, "y": 8}},
            {"id": "later", "tool": "iphone_list_elements"},
        ]
        with tempfile.TemporaryDirectory() as folder:
            lock = Path(folder) / "lock"
            stdout = io.StringIO()
            with patch.object(harness, "mcp_session", connection), patch.object(harness, "LOCK", lock), \
                    patch.object(harness, "OWNER", lock / "owner"), patch("sys.stdout", stdout), \
                    patch("sys.stdin", io.StringIO("\n".join(map(json.dumps, messages)))):
                self.assertEqual(harness.run_sequence(Namespace(developer=False, timeout=1)), 1)
            self.assertFalse(lock.exists())
        self.assertEqual([json.loads(line)["id"] for line in stdout.getvalue().splitlines()], ["tap"])

    def test_manual_unlock_cannot_release_an_external_lease(self):
        with tempfile.TemporaryDirectory() as folder:
            lock = Path(folder) / "lock"
            with patch.object(harness, "LOCK", lock), patch.object(harness, "OWNER", lock / "owner"):
                harness.take_lock("external-client")
                with self.assertRaises(harness.ConnectorError):
                    harness.run(Namespace(command="unlock", name="external-client"))
                self.assertTrue(lock.exists())
