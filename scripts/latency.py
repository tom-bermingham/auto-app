"""Sample end-to-end loopback latency on a real paused-then-enabled fixture.
Runs a new temporary host. This includes the HTTP client's own I/O overhead.
"""
import http.client, json, math, platform, sys, tempfile, time, uuid
from pathlib import Path
from rehearsal import host, BINARY

def report(samples):
    ordered = sorted(samples)
    def nearest(n):
        return ordered[math.ceil(len(ordered)*n/100)-1]
    return {"n":len(samples),"p50_ms":nearest(50),"p95_ms":nearest(95),
            "p99_ms":nearest(99),"max_ms":ordered[-1],"samples_ms":samples}

def benchmark(home):
    with host(home) as cli:
        info = json.loads((home/"control/session.json").read_text())
        c = http.client.HTTPConnection(info["address"], timeout=15)
        def call(method, path, body=None):
            payload = json.dumps(body).encode() if body is not None else None
            headers = {"Authorization":"Bearer "+info["token"],"Content-Type":"application/json",
                       "Idempotency-Key":str(uuid.uuid4())}
            start = time.perf_counter_ns()
            c.request(method, "/api/v2/projects/river-levels/"+path, payload, headers)
            response = c.getresponse()
            raw = response.read()
            milliseconds = round((time.perf_counter_ns()-start)/1e6, 4)
            assert 200 <= response.status < 300, (path, response.status)
            return json.loads(raw), milliseconds
        cli("project", "create", "river-levels", "--example", "river-levels")
        cli("project","enable","river-levels")
        graph = cli("inspect","river-levels")
        ref = next(b["id"] for b in graph["boxes"] if b["name"] == "Stations")
        past = graph["cursor"]
        admission, seek = [], []
        for i in range(105):
            receipt, ms = call("POST", "boxes/"+ref+"/runs", {})
            for _ in range(100):
                r, _ms = call("GET","executions/"+receipt["execution_id"])
                state = r.get("execution",r).get("state")
                if state == "succeeded":
                    break
                time.sleep(.02)
            else:
                raise AssertionError("Reference did not succeed")
            snap, elapsed = call("GET","graph?at="+past)
            assert snap["cursor"] == past
            if i >= 5:
                admission.append(ms)
                seek.append(elapsed)
        c.close()
        print(json.dumps({"machine":platform.machine(),"system":platform.system(),"client":"Python HTTP/1.1 localhost",
                          "warmups":5,"fixture":"River levels, 4 tools, 105 Stations runs",
                          "reference_admission":report(admission),
                          "historical_graph":report(seek)},indent=2))

if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        benchmark(Path(d))
