"""Offline release verification and recovery drills in disposable directories."""
import hashlib
import io
import json
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import maintenance as ops


class Maintenance(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        (self.base / "releases").mkdir()
        for key, path in (("BASE", self.base), ("STATE", self.base / "state"),
                          ("BACKUPS", self.base / "backups")):
            override = patch.object(ops, key, path)
            override.start()
            self.addCleanup(override.stop)

    def test_release_verification(self):
        prefix = "serveshiftai-1.0.1-x86_64-unknown-linux-gnu"
        output = io.BytesIO()
        with tarfile.open(fileobj=output, mode="w:gz") as package:
            binary = b'#!/bin/sh\necho "serveshiftai 1.0.1"\n'
            entry = tarfile.TarInfo(prefix + "/bin/serveshiftai")
            entry.size = len(binary)
            package.addfile(entry, io.BytesIO(binary))
        data = output.getvalue()
        release = json.dumps(dict(tag_name="v1.0.1", draft=False, prerelease=False)).encode()
        sums = (hashlib.sha256(data).hexdigest() + "  " + prefix + ".tar.gz").encode()
        with patch.object(ops, "read", side_effect=[release, sums, data + b"modified"]):
            with self.assertRaises(ValueError):
                ops.stage("1.0.1", "1.0.0")
        self.assertFalse((self.base / "releases/1.0.1").exists())
        with patch.object(ops, "read", side_effect=[release, sums, data]):
            ops.stage("1.0.1", "1.0.0")
        self.assertEqual((self.base / "releases/1.0.1/serveshiftai").read_bytes(), binary)
        with patch.object(ops, "read", return_value=release):
            with self.assertRaises(ValueError):
                ops.stage("1.0.1", "1.0.2")

    def test_failed_restore_rolls_back(self):
        ops.STATE.mkdir()
        (ops.STATE / "marker").write_text("original")
        def recover(*args):
            args[-1].mkdir()
        with patch.object(ops, "run", side_effect=recover), patch.object(ops, "system"), \
                patch.object(ops, "snapshot"), patch.object(ops, "ready", return_value=False):
            with self.assertRaises(ValueError):
                ops.restore("../other", 8484)
            with self.assertRaises(RuntimeError):
                ops.restore("20260101T123000.000000Z", 8484)
        self.assertEqual((ops.STATE / "marker").read_text(), "original")


if __name__ == "__main__":
    unittest.main()
