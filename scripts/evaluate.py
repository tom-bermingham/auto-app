"""Run AUTO's frozen extraction cases on an installed Complete model without network access."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import secrets
import socket
import subprocess
import time
import urllib.error
import urllib.request

HERE = Path(__file__).resolve().parent


def unique(items):
    obj = dict(items)
    if len(obj) != len(items):
        raise ValueError("Duplicate JSON key")
    return obj


def compare(expected, got):
    if not isinstance(got, dict):
        raise ValueError("Expected an object")
    errors = []
    for key in sorted(expected.keys() | got.keys()):
        if key not in expected or key not in got:
            errors.append(key)
            continue
        a, b = expected[key], got[key]
        if key == "sky" and isinstance(b, str):
            b = b.casefold()
        if a != b or isinstance(a, bool) != isinstance(b, bool):
            errors.append(key)
    return errors


class LoopbackOnly(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise ValueError("Worker redirect refused")


def run(models, output, threads):
    cfg = json.loads((HERE / "complete.lock.json").read_text())["model"]
    fixture = (HERE / "extraction-cases.json").read_bytes()
    data = json.loads(fixture)
    model = models / cfg["name"]
    digest = hashlib.sha256()
    with model.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 ** 2), b""):
            digest.update(chunk)
    if model.stat().st_size != cfg["size"] or digest.hexdigest() != cfg["sha256"]:
        raise ValueError("Unverified model")
    runtime = models / "runtime"
    exe = runtime / ("llama-server.exe" if os.name == "nt" else "llama-server")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = str(sock.getsockname()[1])
    key = secrets.token_hex(32)
    http = urllib.request.build_opener(urllib.request.ProxyHandler({}), LoopbackOnly())
    url = "http://127.0.0.1:" + port
    env = {k: os.environ[k] for k in ["SystemRoot", "WINDIR", "HOME", "TEMP", "TMP", "PATH"] if k in os.environ}
    env.update(LLAMA_API_KEY=key, LD_LIBRARY_PATH=str(runtime))
    cmd = [str(exe), "-m", str(model), "--host", "127.0.0.1", "--port", port, "-c", "4096",
           "-np", "1", "-t", str(threads), "-tb", str(threads), "--threads-http", "2",
           "--jinja", "--reasoning", "off", "--no-warmup", "--no-webui", "--offline"]
    start = time.perf_counter()
    proc = subprocess.Popen(cmd, env=env, cwd=runtime, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        while proc.poll() is None and time.perf_counter() - start < 90:
            try:
                with http.open(url + "/health", timeout=1) as r:
                    if r.status == 200:
                        break
            except OSError:
                pass
            time.sleep(.2)
        else:
            raise RuntimeError("Local worker unavailable")
        opts = dict(temperature=0, seed=42, max_tokens=192, response_format={"type":"json_object"})
        rows = []
        report = dict(model=cfg["name"], sha256=digest.hexdigest(), fixtures_sha256=hashlib.sha256(fixture).hexdigest(),
                      platform=platform.system() + "-" + platform.machine(), threads=threads, reasoning="off",
                      worker_ready_seconds=round(time.perf_counter()-start, 3), parameters=opts,
                      total=len(data["cases"]), results=rows)
        for name, case in data["cases"].items():
            payload = dict(opts, messages=[dict(role="system", content=data["system"]), dict(role="user", content=case["prompt"])])
            req = urllib.request.Request(url+"/v1/chat/completions", data=json.dumps(payload).encode(),
                                         headers={"Authorization": "Bearer "+key, "Content-Type":"application/json"})
            row = dict(case=name, passed=False)
            t = time.perf_counter()
            try:
                with http.open(req, timeout=90) as r:
                    response = json.load(r)
                first = response["choices"][0]
                row.update(finish_reason=first["finish_reason"], usage=response["usage"])
                if first["finish_reason"] != "stop":
                    raise ValueError("Incomplete output")
                result = json.loads(first["message"]["content"], object_pairs_hook=unique)
                errors = compare(case["expected"], result)
                row.update(actual=result, mismatch=errors, passed=not errors)
            except (OSError, ValueError, KeyError, IndexError, TypeError) as exc:
                row["error"] = str(exc)
            row["seconds"] = round(time.perf_counter()-t, 3)
            rows.append(row)
            report["passed"] = sum(r["passed"] for r in rows)
            output.write_text(json.dumps(report, indent=2)+"\n", encoding="utf-8")
            print(name, row["seconds"], row.get("mismatch", row.get("error")), flush=True)
        print(f'{report["passed"]}/{report["total"]} cases passed')
        return report["passed"] == report["total"]
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("models", type=Path, help="Complete models directory, including runtime/")
    p.add_argument("--out", type=Path, default=Path("evaluation.json"))
    p.add_argument("--threads", type=int, default=6)
    args = p.parse_args()
    if args.out.suffix.lower() != ".json" or args.out.exists():
        p.error("--out must be a new JSON file")
    if not 1 <= args.threads <= 64:
        p.error("--threads must be between 1 and 64")
    raise SystemExit(0 if run(args.models.resolve(), args.out, args.threads) else 1)
