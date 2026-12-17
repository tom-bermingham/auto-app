#!/usr/bin/env python3
"""Add the pinned local model and runtime to an existing AUTO Core installation."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from package import PINS, ROOT, system, unpack, copy_verified


def install(binary, model=None, runtime_archive=None):
    target = system()
    if target not in PINS["runtime"]:
        raise ValueError("Unsupported OS or CPU architecture")
    install_dir = binary.resolve().parent
    if not binary.is_file():
        raise ValueError("Build or extract AUTO Core first, then supply --binary PATH")
    destination = install_dir / "models"
    if destination.exists() or destination.is_symlink():
        raise FileExistsError(f"Existing installation at {destination}. No files changed.")
    spec = PINS["model"]
    rt = PINS["runtime"][target]
    if shutil.disk_usage(install_dir).free < spec["size"] + rt["size"] + 512*1024**2:
        raise OSError("Insufficient space to install the local assistant")
    with tempfile.TemporaryDirectory(prefix=".auto-install-", dir=install_dir) as tmp:
        src = Path(tmp)
        archive = src / rt["name"]
        with archive.open("xb") as stream:
            copy_verified(rt, runtime_archive, stream)
        stage = src / "models"
        stage.mkdir()
        worker = unpack(archive, stage / "runtime", target)
        env = dict(os.environ, LD_LIBRARY_PATH=str(worker.parent))
        subprocess.run([str(worker), "--version"], cwd=worker.parent, env=env,
                       timeout=30, check=True)
        with (stage / spec["name"]).open("xb") as stream:
            copy_verified(spec, model, stream)
        for notice in ("Apache-2.0.txt", "llama.cpp-MIT.txt"):
            shutil.copyfile(ROOT / "docs/licenses" / notice, stage / notice)
        shutil.copyfile(ROOT / "scripts/complete.lock.json", stage / "complete.lock.json")
        stage.rename(destination)
    print(f"Installed Qwen 3.5 4B in {destination}. Restart AUTO to enable local inference.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release" /
                        ("auto.exe" if os.name == "nt" else "auto"))
    parser.add_argument("--model", type=Path)
    parser.add_argument("--runtime-archive", type=Path)
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    if args.offline and not (args.model and args.runtime_archive):
        parser.error("Offline installation requires --model and --runtime-archive.")
    try:
        install(args.binary, args.model, args.runtime_archive)
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        parser.exit(1, f"Could not install the model. {exc}\n")
