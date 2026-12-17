"""Run with python3 -B scripts/test_package.py. Optional AUTO_TEST_RUNTIME points to a pinned archive."""
import hashlib
import io
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from types import SimpleNamespace
import zipfile

import package
import install_model


class Packaging(unittest.TestCase):
    def test_consistent_model(self):
        adapter = (package.ROOT / "crates/server/src/local.rs").read_text(encoding="utf-8")
        for field in ("name", "size", "sha256"):
            self.assertIn(str(package.PINS["model"][field]), adapter)

    def test_verify_bad_payload(self):
        with tempfile.TemporaryDirectory() as work:
            src = Path(work) / "model"
            src.write_bytes(b"wrong")
            with self.assertRaisesRegex(ValueError, "Integrity check"):
                package.copy_verified({"size": 5, "sha256": hashlib.sha256(b"right").hexdigest(),
                                       "name": "test"}, src, io.BytesIO())

    def test_refuse_escaping_windows_paths(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work)
            arch = path / "runtime.zip"
            with zipfile.ZipFile(arch, "x") as output:
                output.writestr("../escape.dll", b"")
                output.writestr("llama-server.exe", b"")
            with self.assertRaisesRegex(ValueError, "Unsafe runtime path"):
                package.unpack(arch, path / "rt", "windows-x64")

    def test_fixture_complete_layout_and_integrity(self):
        # Miniature fixture tests the ZIP layout without external downloads.
        # The production lock file is never modified.
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            arch, app, model = (root / f for f in ("worker.zip", "auto.exe", "test.gguf"))
            with zipfile.ZipFile(arch, "x") as z:
                z.writestr("bin/llama-server.exe", b"worker")
                z.writestr("bin/ggml.dll", b"runtime")
            app.write_bytes(b"core")
            model.write_bytes(b"weights")

            def pin(path):
                return {"name": path.name, "size": path.stat().st_size,
                        "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}

            args = SimpleNamespace(target="windows-x64", runtime_archive=arch,
                                   binary=app, model=model, out=root / "bundle.zip",
                                   offline=True, complete=True)
            pins = {"runtime": {args.target: pin(arch)}, "model": pin(model)}
            with patch.object(package, "PINS", pins), patch.object(package, "system", return_value="cross"):
                package.package(args)
                with zipfile.ZipFile(args.out) as bundle:
                    folder = "AUTO-2.5-local-windows-x64/"
                    self.assertEqual(bundle.read(folder + "auto.exe"), b"core")
                    self.assertEqual(bundle.read(folder + "models/runtime/ggml.dll"), b"runtime")
                    self.assertEqual(bundle.read(folder + "models/test.gguf"), b"weights")
                    for entry in bundle.read(folder + "SHA256SUMS").decode().splitlines():
                        digest, name = entry.split("  ", 1)
                        self.assertEqual(hashlib.sha256(bundle.read(folder + name)).hexdigest(), digest)
                args.out = root / "rejected.zip"
                model.write_bytes(b"changed")
                with self.assertRaisesRegex(ValueError, "Integrity check"):
                    package.package(args)
                self.assertFalse(args.out.exists())

    def test_model_install_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            exe = root / "auto"
            exe.write_bytes(b"test")
            fake = root / "wrong-model"
            fake.write_bytes(b"corrupt")
            # Unexpected archive bytes must never reach the worker or touch a previous installation.
            with patch.object(install_model.shutil,"disk_usage",return_value=SimpleNamespace(free=10**11)):
                with self.assertRaises(ValueError):
                    install_model.install(exe, fake, fake)
            self.assertFalse((root / "models").exists())
            (root / "models").mkdir()
            with self.assertRaises(FileExistsError):
                install_model.install(exe, fake, fake)

    @unittest.skipUnless(os.getenv("AUTO_TEST_RUNTIME"), "set AUTO_TEST_RUNTIME for native installer")
    def test_native_install(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            exe = root / "auto"
            exe.write_bytes(b"test")
            model = root / "sample.gguf"
            model.write_bytes(b"fixture")
            pins = dict(package.PINS, model={"name":model.name, "size":7,
                    "sha256":hashlib.sha256(model.read_bytes()).hexdigest()})
            with patch.object(install_model, "PINS", pins):
                install_model.install(exe, model, Path(os.environ["AUTO_TEST_RUNTIME"]))
            self.assertEqual((root / "models" / model.name).read_bytes(), b"fixture")
            self.assertTrue((root / "models/runtime").is_dir())

    @unittest.skipUnless(os.getenv("AUTO_TEST_RUNTIME"), "set AUTO_TEST_RUNTIME for native runtime")
    def test_native_worker(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work)
            target = package.system()
            arch = path / "download"
            with arch.open("wb") as file:
                package.copy_verified(package.PINS["runtime"][target], Path(os.environ["AUTO_TEST_RUNTIME"]), file)
            worker = package.unpack(arch, path / "worker", target)
            subprocess.run([str(worker), "--version"], check=True, timeout=30,
                           env=dict(os.environ, LD_LIBRARY_PATH=str(worker.parent)))


if __name__ == "__main__":
    unittest.main()
