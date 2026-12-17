"""Run one cold and one warm question through a real local Complete host."""
import json, subprocess, sys, tempfile, signal, os, time
from pathlib import Path

env={k:v for k,v in os.environ.items() if not k.startswith("AUTO_")}
with tempfile.TemporaryDirectory() as tmp:
    args=[str(Path(sys.argv[1]).resolve()),"--data-dir",tmp]
    host=subprocess.Popen(args+["serve","--listen","127.0.0.1:0","--headless"],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True)
    try:
        def run(*cmd):
            result=subprocess.run(args+list(cmd),env=env,timeout=150,capture_output=True,text=True)
            if result.returncode:raise RuntimeError(result.stderr[-300:])
            return json.loads(result.stdout)
        for _ in range(300):
            if host.poll() is not None:raise RuntimeError(host.stderr.read()[-600:])
            if Path(tmp,"control/session.json").is_file():break
            time.sleep(.05)
        assert run("status")["model"],"Install Complete with its pinned model and runtime first."
        p=run("project","create","Meters","--example","river-levels")["id"]
        box=next(b for b in run("inspect",p)["boxes"] if b["name"]=="Convert")["id"]
        thread=run("chat",p)["id"]
        for condition,question in (("cold","What is the name of the selected tool?"),("warm","Please rename this tool to Metres.")):
            start=time.monotonic()
            v=run("ask",p,thread,question,"--model","local","--box",box)
            r=v["response"]
            print(condition, round(time.monotonic()-start,3), "seconds",v["status"], r.get("kind"),r.get("text",""))
            assert v["receipt"]["route"]["key"]=="local",v
            assert r["kind"]==("answer" if condition=="cold" else "propose"),v
            if condition=="cold":assert "convert" in r["text"].lower(),r
            else:assert "Metres" in json.dumps(r["proposal"]),r
        assert next(b for b in run("inspect",p)["boxes"] if b["id"]==box)["name"]=="Convert"
        print("PASS  verified local model, scoped answer, validated proposal and unchanged main")
    finally:
        if os.name=="nt":host.terminate()
        else:host.send_signal(signal.SIGINT)
        try:host.wait(12)
        except subprocess.TimeoutExpired:host.kill();host.wait()
