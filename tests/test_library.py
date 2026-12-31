"""Offline checks for pinned model assets."""
import hashlib
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import model_library as library
from check_workflows import inventory


class Library(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.target = Path(directory.name) / "test.gguf"
        self.file = dict(name="test.gguf", bytes=4, sha256=hashlib.sha256(b"data").hexdigest())
        self.info = dict(repository="example/model", revision="a" * 40, files=[self.file])
        self.asset = library.asset(self.info, "test.gguf", self.target)

    def test_resume_and_reuse(self):
        def download(args, check):
            self.assertEqual(args[args.index("--continue-at") + 1], "-")
            partial = Path(args[args.index("--output") + 1])
            self.assertEqual(partial.read_bytes(), b"da")
            with partial.open("ab") as f:
                f.write(b"ta")
        partial = self.target.with_name(".test.gguf." + self.file["sha256"] + ".part")
        partial.write_bytes(b"da")
        with patch.object(library.subprocess, "run", side_effect=download) as mock:
            library.fetch(self.asset)
            library.fetch(self.asset)
            mock.assert_called_once()
        self.assertEqual(self.target.read_bytes(), b"data")

    def test_workflow_inventory(self):
        root = self.target.parent
        graph = {"1": dict(class_type="VAELoader", inputs=dict(vae_name="m.safetensors"))}
        self.assertEqual(inventory(graph, root)[0]["status"], "missing")
        (root / "vae").mkdir()
        (root / "vae/m.safetensors").write_bytes(b"test")
        self.assertEqual(inventory({"wan": {"graph": graph}}, root)[0]["status"], "present")
        graph["1"]["inputs"]["vae_name"] = "../private"
        with self.assertRaises(ValueError):
            inventory(graph, root)

    def test_reject_changes(self):
        self.target.write_bytes(b"keep")
        with self.assertRaises(ValueError):
            library.fetch(self.asset)
        self.assertEqual(self.target.read_bytes(), b"keep")
        self.file["sha256"] = None
        with self.assertRaises(ValueError):
            library.asset(self.info, "test.gguf", self.target)
        with self.assertRaises(ValueError):
            library.inspect("example/model", "main")


if __name__ == "__main__":
    unittest.main()
