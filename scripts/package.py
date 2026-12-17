#!/usr/bin/env python3
"""Build AUTO with optional local inference for a supported platform."""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
from urllib.request import Request, urlopen
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PINS = json.loads((ROOT / "scripts/complete.lock.json").read_text(encoding="utf-8"))
CHUNK = 1024 * 1024


def system():
    os_name = {"Darwin": "macos", "Linux": "linux", "Windows": "windows"}
    cpu = {"aarch64": "arm64", "arm64": "arm64", "amd64": "x64", "x86_64": "x64"}
    return f"{os_name.get(platform.system(), 'unknown')}-{cpu.get(platform.machine().lower(), 'unknown')}"


def build(offline):
    npm = shutil.which("npm")
    if npm is None:
        raise ValueError("Install Node.js and npm, or specify --binary")
    extra = ["--offline"] if offline else []
    subprocess.run([npm, "ci", "--no-audit", "--no-fund", *extra], cwd=ROOT / "web", check=True)
    subprocess.run([npm, "run", "build"], cwd=ROOT / "web", check=True)
    cargo = ["cargo", "build", "--locked", "--release", "--bin", "auto", "--message-format=json-render-diagnostics"]
    result = subprocess.run([*cargo, *extra], cwd=ROOT, check=True, stdout=subprocess.PIPE)
    for raw in result.stdout.splitlines():
        event = json.loads(raw)
        if event.get("executable") and event.get("target", {}).get("name") == "auto":
            return Path(event["executable"])
    raise ValueError("Cargo did not report an AUTO executable")


def copy_verified(spec, local, destination):
    """Hash exactly the bytes that enter the package or runtime archive."""
    if local:
        if local.stat().st_size != spec["size"]:
            raise ValueError(f"{local} has an unexpected size, expected {spec['size']} bytes")
        incoming = local.open("rb")
    else:
        print("Downloading", spec["name"], file=sys.stderr)
        incoming = urlopen(Request(spec["url"], headers={"User-Agent": "AUTO-packager/2.5"}), timeout=120)
    checksum, count = hashlib.sha256(), 0
    with incoming:
        if not local and not incoming.geturl().startswith("https://"):
            raise ValueError("Expected HTTPS")
        while True:
            block = incoming.read(CHUNK)
            if not block:
                break
            count += len(block)
            if count > spec["size"]:
                raise ValueError("Unexpected download size")
            checksum.update(block)
            destination.write(block)
    if count != spec["size"] or checksum.hexdigest() != spec["sha256"]:
        raise ValueError(f"Integrity check failed for {spec['name']}")
    print("Verified", spec["name"], file=sys.stderr)


def runtime_name(path):
    name = PurePosixPath(path).name
    if not name or name in (".", "..") or "\\" in name or ":" in name or ".." in PurePosixPath(path).parts:
        raise ValueError("Unsafe runtime path")
    lower = name.lower()
    if (lower in ("llama-server", "llama-server.exe") or lower.endswith((".dll", ".dylib", ".so", ".metallib", ".metal"))
            or ".so." in lower or lower.startswith(("license", "notice", "copying"))):
        return name
    return None


def unpack(source, dest, target):
    """Copy runtime files only. Tar symlinks are expanded as portable regular files."""
    dest.mkdir()
    seen = set()

    def put(path, op):
        name = runtime_name(path)
        if not name:
            return
        if name.casefold() in seen:
            raise ValueError(f"Duplicate runtime name {name}")
        seen.add(name.casefold())
        with op() as src, (dest / name).open("xb") as output:
            shutil.copyfileobj(src, output, CHUNK)
        if name == "llama-server":
            (dest / name).chmod(0o755)

    if target.startswith("windows-"):
        with zipfile.ZipFile(source) as arch:
            for entry in arch.infolist():
                if entry.is_dir():
                    continue
                if stat.S_ISLNK(entry.external_attr >> 16):
                    raise ValueError("Unexpected symlink in Windows runtime")
                put(entry.filename, lambda: arch.open(entry))
    else:
        with tarfile.open(source, "r:gz") as arch:
            for entry in arch:
                if entry.isfile() or entry.issym() or entry.islnk():
                    # extractfile follows links inside the verified archive. No host links are created.
                    put(entry.name, lambda: arch.extractfile(entry))
    worker = dest / ("llama-server.exe" if target.startswith("windows-") else "llama-server")
    if not worker.is_file():
        raise ValueError("Missing runtime executable")
    return worker


def package(args):
    target = args.target
    if target not in PINS["runtime"]:
        raise ValueError("Unsupported host. To package a cross-built binary, specify --binary and --target")
    if not args.binary and target != system():
        raise ValueError("Supply a cross-built --binary for a different target")
    if not args.complete and (args.model or args.runtime_archive):
        raise ValueError("Sidecars require --complete")
    if args.complete and args.offline and not (args.model and args.runtime_archive):
        raise ValueError("Offline Complete requires both --model and --runtime-archive")
    edition = "Complete" if args.complete else "Core"
    stem = f"AUTO-2.5-{target}" if not args.complete else f"AUTO-2.5-local-{target}"
    out = args.out or ROOT / "release" / f"{stem}.zip"
    if out.suffix.lower() != ".zip":
        raise ValueError("Use a .zip output filename")
    if out.exists():
        raise ValueError(f"Output already exists at {out}. Choose a new --out path")
    out.parent.mkdir(parents=True, exist_ok=True)
    binary = args.binary or build(args.offline)
    exe = "auto.exe" if target.startswith("windows-") else "auto"
    if not binary.is_file() or (binary.suffix.lower() == ".exe") != (exe == "auto.exe"):
        raise ValueError("Expected an AUTO executable matching the target OS")
    with tempfile.TemporaryDirectory(dir=out.parent) as temporary:
        tmp = Path(temporary).resolve()
        tree = tmp / stem
        tree.mkdir()
        shutil.copyfile(binary, tree / exe)
        (tree / exe).chmod(0o755)
        if (ROOT / "LICENSE").is_file():
            shutil.copyfile(ROOT / "LICENSE", tree / "LICENSE")
        if args.complete:
            rt = PINS["runtime"][target]
            archive = tmp / rt["name"]
            with archive.open("xb") as file:
                copy_verified(rt, args.runtime_archive, file)
            (tree / "models").mkdir()
            worker = unpack(archive, tree / "models/runtime", target)
            if target == system():
                env = dict(os.environ, LD_LIBRARY_PATH=str(worker.parent))
                subprocess.run([str(worker.resolve()), "--version"], cwd=worker.parent, env=env, check=True, timeout=30)
            for filename in ("Apache-2.0.txt", "llama.cpp-MIT.txt"):
                shutil.copyfile(ROOT / "docs/licenses" / filename, tree / filename)
            shutil.copyfile(ROOT / "docs/COMPLETE.md", tree / "COMPLETE.md")
            shutil.copyfile(ROOT / "scripts/complete.lock.json", tree / "complete.lock.json")
        archive = tmp / "payload.zip"
        with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED, allowZip64=True) as z:
            hashes = []
            for path in sorted(tree.rglob("*")):
                if path.is_file():
                    name = path.relative_to(tree).as_posix()
                    digest = hashlib.sha256()
                    with path.open("rb") as src:
                        for chunk in iter(lambda: src.read(CHUNK), b""):
                            digest.update(chunk)
                    hashes.append(f"{digest.hexdigest()}  {name}\n")
                    z.write(path, stem + "/" + name)
            if args.complete:
                model = PINS["model"]
                name = "models/" + model["name"]
                entry = zipfile.ZipInfo(stem + "/" + name)
                entry.compress_type = zipfile.ZIP_STORED
                entry.external_attr = (stat.S_IFREG | 0o644) << 16
                with z.open(entry, "w", force_zip64=True) as file:
                    copy_verified(model, args.model, file)
                hashes.append(f"{model['sha256']}  {name}\n")
            z.writestr(stem + "/SHA256SUMS", "".join(hashes))
        archive.rename(out)
    print(out.resolve())


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--complete", action="store_true", help="Bundle the pinned runtime and 2.74 GB local model")
    p.add_argument("--offline", action="store_true", help="Use local assets and offline dependency caches")
    p.add_argument("--binary", type=Path, help="Use a prebuilt AUTO executable and skip npm/Cargo")
    p.add_argument("--target", choices=tuple(PINS["runtime"]), default=system())
    p.add_argument("--runtime-archive", type=Path, help="Use an unmodified pinned llama.cpp archive")
    p.add_argument("--model", type=Path, help="Use a local copy of the pinned GGUF")
    p.add_argument("--out", type=Path, help="Write to a new ZIP file")
    try:
        package(p.parse_args())
    except (ValueError, OSError, subprocess.SubprocessError, zipfile.BadZipFile, tarfile.TarError) as e:
        p.exit(1, f"Packaging failed. {e}\n")


if __name__ == "__main__":
    main()
