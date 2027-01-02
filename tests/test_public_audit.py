from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from security import audit_public


class PublicAuditTests(unittest.TestCase):
    def setUp(self):
        workspace = tempfile.TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name)
        override = patch.object(audit_public, "ROOT", self.root)
        override.start()
        self.addCleanup(override.stop)
        subprocess.run(["git", "init", "--quiet"], cwd=self.root, check=True)

    def test_upstream_fixtures_are_allowed_only_in_the_exact_snapshot(self):
        fixture = self.root / audit_public.UPSTREAM_PATH / "fixture.pem"
        fixture.parent.mkdir(parents=True)
        fixture.write_bytes(b"synthetic upstream fixture")
        relative = str(fixture.relative_to(self.root))
        audit_public.git("add", relative)
        [(file_path, mode, oid)] = audit_public.entries(audit_public.git("ls-files", "--stage", "-z"))
        self.assertEqual(file_path, relative)
        expected = audit_public.upstream_manifest([("fixture.pem", mode, oid)])

        with patch.object(audit_public, "UPSTREAM_MANIFEST", expected):
            findings, _, _ = audit_public.audit([], staged=True)
            self.assertEqual(findings, set())

            fixture.write_bytes(b"locally modified fixture")
            audit_public.git("add", relative)
            findings, _, _ = audit_public.audit([], staged=True)
            self.assertIn((audit_public.UPSTREAM_PATH, "unreviewed-upstream-change"), findings)

    def test_new_submodules_are_rejected(self):
        audit_public.git("update-index", "--add", "--cacheinfo", f"160000,{'1' * 40},external")
        findings, _, _ = audit_public.audit([], staged=True)
        self.assertIn(("external", "unreviewed-submodule"), findings)

    def test_reviewed_gif_is_allowed_only_at_its_expected_path(self):
        for path in audit_public.REVIEWED_MEDIA:
            with self.subTest(path=path):
                demo = (Path(__file__).resolve().parents[1] / path).read_bytes()
                self.assertEqual(list(audit_public.findings(path, demo)), [])
                self.assertIn("private-file", audit_public.findings("screen.gif", demo))
                self.assertIn("unreviewed-binary", audit_public.findings(path, demo + b"x"))
