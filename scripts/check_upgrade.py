"""Exercise an active and a suspended 2.3 database with the 2.5 host, in a temporary directory."""
import contextlib, json, os, pathlib, signal, subprocess, sys, tempfile, time, urllib.request, uuid

@contextlib.contextmanager
def run(binary, directory):
    env={k:v for k,v in os.environ.items() if not k.startswith("AUTO_") and k!="OPENROUTER_API_KEY"}
    proc=subprocess.Popen([str(binary),"--data-dir",str(directory),"serve","--headless","--listen","127.0.0.1:0"],
                          env=env,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
    try:
        control=directory/"control/session.json"
        for _ in range(350):
            if proc.poll() is not None:raise RuntimeError("Host stopped")
            if control.exists():break
            time.sleep(.025)
        auth=json.loads(control.read_text())
        http=urllib.request.build_opener(urllib.request.ProxyHandler({}))
        def call(route, change=None):
            req=urllib.request.Request("http://"+auth["address"]+"/api/v2/"+route,
                None if change is None else json.dumps(change).encode(),
                headers={"Authorization":"Bearer "+auth["token"],"Content-Type":"application/json","Idempotency-Key":str(uuid.uuid4())})
            return json.load(http.open(req,timeout=10))
        yield call
    finally:
        if proc.poll() is None:
            if os.name=="nt":proc.terminate()
            else:proc.send_signal(signal.SIGINT)
            try:proc.wait(timeout=10)
            except subprocess.TimeoutExpired:proc.kill();proc.wait()
        (directory/"control/session.json").unlink(missing_ok=True)

def test(before,after,directory):
    with run(before,directory) as call:
        root="projects/"+call("projects",{"name":"Active","example":"river-levels"})["id"]+"/"
        other="projects/"+call("projects",{"name":"Suspended","example":"lease-offers"})["id"]+"/"
        state=call(root+"state")
        call(root+"state",{"version":state["version"],"paused":False})
        assert call(other+"state")["paused"]
        boxes={b["name"]:b["id"] for b in call(root+"graph")["boxes"]}
        for label,target in [("Stations","Stations"),("Gauge readings","River feed")]:
            call(root+"boxes/"+boxes[label]+"/runs",{})
            for _ in range(300):
                if any(e["box_id"]==boxes[target] and e["state"]=="succeeded" for e in call(root+"graph")["executions"]):break
                time.sleep(.05)
            else:raise AssertionError(target)
        file=call(root+"slots/river.json")["file"]
        at=call(root+"graph")["cursor"]
    for i in range(2):
        with run(after,directory) as call:
            assert {b["name"]:b["id"] for b in call(root+"graph")["boxes"]}==boxes
            assert not call(other+"state")["paused"]
            assert all(not b["enabled"] for b in call(other+"graph")["boxes"] if b["app_id"] in ("timer","publish_files"))
            assert call(root+"slots/river.json")["file"]["sha256"]==file["sha256"]
            assert call(root+"slots/river.json?at="+at)["file"]["sha256"]==file["sha256"]
            assert next(x for x in call(root+"files/"+file["file_id"]) if x["name"]=="Mill Bridge")["m"]==.92
    print("PASS  Active and suspended 2.3 samples, IDs, historical and served bytes, disabled effects, two restarts")

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as directory:
        test(pathlib.Path(sys.argv[1]).resolve(),pathlib.Path(sys.argv[2]).resolve(),pathlib.Path(directory))
