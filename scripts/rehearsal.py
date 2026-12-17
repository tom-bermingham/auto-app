"""Rehearse branch recovery and an online host backup with the native AUTO CLI.

Run python3 scripts/rehearsal.py path/to/auto. Uses temporary data only.
"""
import hashlib
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/auto").resolve()
ENV = {k: v for k, v in os.environ.items() if not k.startswith("AUTO_")}
PROJECT = "river-levels"


def command(home, *args, rejected=False):
    proc = subprocess.run(
        [BINARY, "--data-dir", home, *args], capture_output=True, env=ENV, timeout=45
    )
    if (proc.returncode != 0) != rejected:
        raise RuntimeError((args[0], proc.returncode, proc.stderr[-360:]))
    return proc.stdout


@contextmanager
def host(home):
    """Start a host with a new ephemeral port. Keep owner credentials private."""
    args = [BINARY, "--data-dir", home, "serve", "--headless", "--listen", "127.0.0.1:0"]
    process = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=ENV)
    def cli(*args):
        return json.loads(command(home, *args))

    try:
        for _ in range(1800):
            if process.poll() is not None:
                raise RuntimeError(f"host exited during startup ({process.returncode})")
            if (home / "control/session.json").is_file():
                if cli("status")["ready"]:
                    break
            time.sleep(0.05)
        else:
            raise TimeoutError("host did not become ready")
        yield cli
    finally:
        if process.poll() is None:
            if os.name == "nt":
                process.terminate()
            else:
                process.send_signal(signal.SIGINT)
            try:
                process.wait(15)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        # Windows termination can leave stale local transports in this fixture.
        (home / "control/session.json").unlink(missing_ok=True)


def mill_bridge(data):
    return next(row["m"] for row in data if row["name"] == "Mill Bridge")


def published(home, cli, version, value, at=None):
    for _ in range(100):
        current = cli("publication", PROJECT, "river.json", *(["--at", at] if at else []))
        if current["version"] >= version:
            assert current["version"] == version
            metadata = current["file"]
            data = command(home, "file", PROJECT, metadata["file_id"])
            assert hashlib.sha256(data).hexdigest() == metadata["sha256"]
            assert mill_bridge(json.loads(data)) == value
            return data
        time.sleep(0.05)
    raise TimeoutError("publication did not reach expected version")


def run(root):
    home, work = root / "source", root / "my checkout"
    backup, restored = root / "copy", root / "destination"
    with host(home) as cli:
        cli("project", "create", PROJECT, "--example", PROJECT)
        assert not cli("project", "enable", PROJECT)["paused"]
        command(home, "run", PROJECT, "Stations", "--watch")
        command(home, "run", PROJECT, "Gauge readings", "--watch")
        first = published(home, cli, 1, 0.92)
        gauge = next(b["id"] for b in cli("inspect", PROJECT)["boxes"]
                     if b["name"] == "Gauge readings")
        receipt = cli("api", "POST", f"projects/{PROJECT}/boxes/{gauge}/runs", "{}")
        for _ in range(100):
            graph = cli("inspect", PROJECT)
            convert = next(b for b in graph["boxes"] if b["name"] == "Convert")
            failure = next((e for e in graph["executions"]
                            if e["box_id"] == convert["id"] and e["state"] == "failed"), None)
            if failure:
                break
            time.sleep(0.05)
        else:
            raise TimeoutError("expected a failed conversion")
        assert any(e["id"] == receipt["execution_id"] and e["state"] == "succeeded"
                   for e in graph["executions"])
        assert "offline" in failure["error_detail"]
        mark = cli("commit", PROJECT, "outage", "-m", "Station reading unavailable")
        assert mark["marked_cursor"] == graph["cursor"]
        command(home, "run", PROJECT, "Gauge readings", "--watch")
        live = published(home, cli, 2, 0.96)
        assert live != first == published(home, cli, 1, 0.92, "outage")
        before = cli("inspect", PROJECT)
        print("PASS  Named failure cursor returns original file bytes while the live slot advances")

        branch = cli("branch", PROJECT, "fix", "--at", "outage")
        assert branch["origin"] == graph["cursor"]
        command(home, "export", PROJECT, "--directory", work, "--at", "fix")
        competing = root / "second checkout"
        shutil.copytree(work, competing)
        competing_rule = next((competing / "expressions").iterdir())
        competing_rule.write_text("[]", encoding="utf-8")
        expression = next((work / "expressions").iterdir())
        old = expression.read_text(encoding="utf-8")
        fixed = old.replace(".cm / 100", "try (.cm / 100) catch null")
        assert fixed != old
        expression.write_text(fixed, encoding="utf-8")
        dry = cli("apply", PROJECT, "--directory", work, "--dry-run")
        assert dry["dry_run"] and len(dry["changes"]) == 1 and not dry["conflicts"]
        assert cli("inspect", PROJECT, "--at", "fix")["head"] == branch["head"]
        applied = cli("apply", PROJECT, "--directory", work)
        assert applied["head"] != branch["head"]
        command(home, "apply", PROJECT, "--directory", competing, rejected=True)
        assert competing_rule.read_text(encoding="utf-8") == "[]"
        assert cli("inspect", PROJECT, "--at", "fix")["head"] == applied["head"]
        print("PASS  Competing stale checkout refused with local edits preserved")
        assert cli("diff", PROJECT, "outage", "fix")["changes"] == dry["changes"]
        assert cli("inspect", PROJECT)["head"] == before["head"]
        test = cli("test", PROJECT, "--at", "fix", "--box-id", convert["id"],
                   "--execution", failure["id"])
        assert test["execution_id"] == failure["id"] and test["status"] == "passed"
        assert mill_bridge(test["value"]) is None
        assert published(home, cli, 2, 0.96) == live
        print("PASS  Checkout, isolated transform against the failed input, consistent live bytes")

        plan = cli("merge", PROJECT, "fix", "--dry-run")
        assert plan["changes"] == dry["changes"] and not plan["conflicts"]
        approved = ["merge", PROJECT, "fix", "--expected-head", plan["expected_head"],
                    "--source-head", plan["source_head"]]
        merged = cli(*approved)
        assert merged["branch"] == "main"
        command(home, *approved, rejected=True)
        assert cli("inspect", PROJECT)["head"] == merged["head"]
        assert cli("revert", PROJECT, "outage", "--dry-run")["changes"][0]["after"] == old
        reverted = cli("revert", PROJECT, "outage")
        assert reverted["head"] not in (merged["head"], mark["marked_head"])
        after = cli("inspect", PROJECT)
        assert {e["id"] for e in before["executions"]} == {e["id"] for e in after["executions"]}
        assert published(home, cli, 2, 0.96) == live
        print("PASS  Two-head merge, stale merge refused, revert stored, zero new executions")

        command(home, "backup", backup)
        assert not (backup / "master.key").exists()

    damaged = root / "damaged"
    shutil.copytree(backup, damaged)
    snapshot = damaged / "auto.sqlite3"
    contents = bytearray(snapshot.read_bytes())
    contents[-1] ^= 1
    snapshot.unlink()
    snapshot.write_bytes(contents)
    command(home, "restore", damaged, restored, rejected=True)
    assert not restored.exists() or not list(restored.iterdir())
    print("PASS  One-byte backup corruption rejected before destination writes")
    command(home, "restore", backup, restored)
    command(home, "restore", backup, restored, rejected=True)
    # The backup excludes vault key material. Supply this fixture's key separately.
    shutil.copy(home / "master.key", restored / "master.key")
    for attempt in range(2):
        with host(restored) as cli:
            plan = cli("resume", "--plan")
            assert plan["restored_paused"] and plan["plan"]
            command(restored, "run", PROJECT, "Gauge readings", rejected=True)
            assert cli("inspect", PROJECT)["head"] == reverted["head"]
            assert cli("inspect", PROJECT, "--at", "fix")["head"] == applied["head"]
            assert published(restored, cli, 1, 0.92, "outage") == first
            assert published(restored, cli, 2, 0.96) == live
            if attempt == 1:
                command(restored, "resume", "--apply", "0" * 64, rejected=True)
                assert cli("resume", "--plan")["restored_paused"]
                assert cli("resume", "--apply", plan["plan"])["resumed"]
    print("PASS  Backup, protected restore, branch retention, paused across two starts, plan checked")
    with host(restored) as cli:
        assert not cli("resume", "--plan")["restored_paused"]
        command(restored, "run", PROJECT, "Stations", "--watch")
        assert published(restored, cli, 2, 0.96) == live
        print("PASS  Resume persisted, operational admission recovered, reference-only update")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="auto-rehearsal-") as tmp:
        run(Path(tmp))
