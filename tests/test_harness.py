from argparse import Namespace
from contextlib import contextmanager, nullcontext
import importlib.machinery
import importlib.util
import io
import json
from pathlib import Path
from subprocess import CompletedProcess
import tempfile
import unittest
from unittest.mock import patch


path = Path(__file__).resolve().parents[1] / "bin/iphone-harness"
loader = importlib.machinery.SourceFileLoader("harness", str(path))
harness = importlib.util.module_from_spec(importlib.util.spec_from_loader("harness", loader))
loader.exec_module(harness)
class Client:
    def __init__(self):
        self.calls = []

    def call(self, name, arguments):
        self.calls.append((name, arguments))
        if name == "iphone_tap":
            return {"isError": True, "content": []}
        return {"content": []}


class HarnessTests(unittest.TestCase):
    def test_example_compiles_to_a_batch(self):
        path = Path(__file__).resolve().parents[1] / "examples" / "open-settings.json"
        recipe = json.loads(path.read_text())
        plan = harness.compile_flow(recipe, inspect=False)
        self.assertEqual(plan["steps"], recipe["steps"])
        self.assertEqual(plan["then"], "none")
        self.assertEqual(harness.compile_flow(recipe, inspect=True)["then"], "elements")

    def test_invalid_flow_is_rejected_during_offline_validation(self):
        for document in ({"steps": []}, {"steps": [{"tool": "iphone_select_device"}]},
                         {"steps": [{"tool": []}]}, {"steps": [None]}, {"steps": [], "then": "screenshot"}):
            with self.subTest(document=document), self.assertRaises(harness.ConnectorError):
                harness.compile_flow(document, inspect=False)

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
            self.assertEqual(harness.run_sequence(Namespace(timeout=1)), 1)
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
                self.assertEqual(harness.run_sequence(Namespace(timeout=1)), 1)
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

    def test_media_code_only_goes_to_backend_stdin(self):
        code = "12345678"
        options = Namespace(operation="video", camera="front", seconds=3, microphone=True,
                            output=Path("capture.mov"), code_stdin=True, via="usb")
        response = CompletedProcess([], 0, '{"ok":true,"bytes":3}', "")
        stdout = io.StringIO()
        with patch.object(harness, "verify_output"), patch.object(harness, "lease", nullcontext), \
                patch.object(harness.subprocess, "run", return_value=response) as run, \
                patch("sys.stdin", io.StringIO(code + "\n")), patch("sys.stdout", stdout):
            self.assertEqual(harness.run_media(options), 0)
        self.assertEqual(run.call_args.args[0], [harness.BACKEND, "media"])
        payload = json.loads(run.call_args.kwargs["input"])
        self.assertEqual(payload["request"]["code"], code)
        self.assertTrue(payload["request"]["microphone"])
        self.assertNotIn(code, stdout.getvalue())
