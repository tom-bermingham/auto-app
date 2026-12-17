"""Black-box v2 assistant CLI checks. Pass a built AUTO binary as the first argument."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time


def check(binary, tmp):
    env = {k: v for k, v in os.environ.items() if not k.startswith("AUTO_")}
    launch = [str(binary), "--data-dir", str(tmp)]

    def execute(*args, body=""):
        result = subprocess.run(launch + list(args), env=env, input=body, capture_output=True,
                                timeout=30, text=True, check=False)
        if result.returncode:
            raise RuntimeError(f"{args[:2]} failed. {result.stderr[-1200:]}")
        return json.loads(result.stdout)

    host = subprocess.Popen(launch + ["serve", "--listen", "127.0.0.1:0", "--headless"],
                            env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    try:
        for _ in range(300):
            if host.poll() is not None:
                raise RuntimeError(host.stderr.read()[-1200:])
            if (tmp / "control/session.json").is_file():
                break
            time.sleep(0.05)
        else:
            raise TimeoutError("Owner did not start")
        assert "offline" in {m["key"] for m in execute("model", "list")["models"]}
        slug = execute("project", "create", "Northeast", "--example", "lease-offers")["slug"]
        thread = execute("chat", slug, "--subject", "Sample")["id"]
        execute("model", "configure", slug, "-", body='{"routes":["qwen"],"daily_requests":5}')
        execute("model", "use", slug, "offline")
        assert execute("model", "policy", slug)["preference"]["model"] == "offline"

        def ask(message, *args):
            return execute("ask", slug, thread, message, *args)

        def apply(p):
            return execute("proposal", "apply", slug, p["id"], "--expected-head",
                           p["expected_head"], "--digest", p["digest"])

        initial = ask("Prepare New York leases every weekday")
        assert initial["response"]["kind"] == "clarify", initial
        second = ask("The state")
        assert second["response"]["included"] == ["1", "2", "3"], second
        proposal = second["response"]["proposal"]
        assert execute("proposal", "show", slug, proposal["id"])["digest"] == proposal["digest"]
        assert apply(proposal)["branch"] != "main"
        assert ask("What if QX60 only?")["response"]["included"] == ["1"]
        for text in ("Group by market", "Filter status = active", "Move it to seven and skip tomorrow"):
            reply = ask(text)
            assert reply["response"]["kind"] == "propose", reply
            apply(reply["response"]["proposal"])
        assert ask("Why was row 5 excluded?")["response"]["kind"] == "answer"
        assert ask("Help", "--model", "qwen")["status"] == "confirmation_required"
        assert execute("thread", "share", slug, thread)["visibility"] == "project"
        assert execute("thread", "share", slug, thread, "--private")["visibility"] == "private"
        assert execute("turn", "show", slug, second["id"])["response"]["proposal"]["status"] == "applied"
        assert len(execute("thread", "show", slug, thread)["turns"]) == 7
        assert all(r["route"]["key"] == "offline" for r in execute("model", "usage", slug)["usage"])
        assert execute("thread", "delete", slug, thread)["ok"]
        print("Assistant CLI checks passed")
    finally:
        if host.poll() is None:
            host.terminate() if os.name == "nt" else host.send_signal(signal.SIGINT)
        try:
            host.communicate(timeout=15)
        except subprocess.TimeoutExpired:
            host.kill()
            host.communicate()
            raise


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/auto").resolve(), Path(directory))
