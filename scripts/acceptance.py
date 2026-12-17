"""Black-box API and CLI acceptance checks, using a fresh, offline host."""
import json, pathlib, uuid, tempfile, subprocess, time, os, sys, contextlib, urllib.request, urllib.error, signal, hashlib

exe = str(pathlib.Path(sys.argv[1] if len(sys.argv)>1 else "target/release/auto").absolute())
env = {k:v for k,v in os.environ.items() if not k.startswith("AUTO_")}
http = urllib.request.build_opener(urllib.request.ProxyHandler({}))

@contextlib.contextmanager
def host(path, headless=False):
    global address, token, base
    base = [exe, "--data-dir", str(path)]
    p = subprocess.Popen(base+["serve", "--listen", "127.0.0.1:0"]+(["--headless"] if headless else []),
        env=env,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE, text=True)
    try:
        control=path/"control/session.json"
        for _ in range(300):
            if p.poll() is not None: raise RuntimeError(p.stderr.read()[-1200:])
            if control.is_file():
                c=json.loads(control.read_text())
                address="http://"+c["address"]
                token=c["token"]
                break
            time.sleep(.05)
        else: raise TimeoutError("owner did not start")
        yield
    finally:
        if p.poll() is None:
            if os.name=="nt": p.terminate()
            else: p.send_signal(signal.SIGINT)
            try:p.wait(10)
            except subprocess.TimeoutExpired: p.kill();p.wait()
        (path/"control/session.json").unlink(missing_ok=True)

def api(endpoint, data=None, code=None, key=None):
    req = urllib.request.Request(address+"/api/v2/"+endpoint, None if data is None else json.dumps(data).encode(),
        headers={"Authorization":"Bearer "+token,"Content-Type":"application/json","Idempotency-Key":key or str(uuid.uuid4())})
    try:
        with http.open(req,timeout=10) as res:
            assert code is None or res.status==code, (endpoint,res.status)
            b=res.read()
            try:return json.loads(b)
            except ValueError:return b
    except urllib.error.HTTPError as e:
        msg=e.read().decode()
        if e.code==code:return msg
        raise AssertionError((endpoint,e.code,msg[:400])) from None

def cli(*cmd):
    result=subprocess.run(base+list(cmd),capture_output=True,text=True,env=env,timeout=15)
    assert result.returncode==0,(cmd,result.stderr[-500:])
    return result.stdout

def project(name):
    x=str(uuid.uuid4())
    obj={"name":name,"example":name}
    p=api("projects",obj,key=x)["id"]
    assert api("projects",obj,key=x)["id"]==p
    api("projects",dict(obj,name="another"),409,key=x)
    root="projects/"+p+"/"
    st=api(root+"state")
    assert not st["paused"]
    boxes={b["name"]:b["id"] for b in api(root+"graph")["boxes"]}
    api(root+"state",{"version":st["version"],"paused":False})
    assert not api(root+"state")["paused"]
    return root,boxes

def start(name):
    return api(root+"boxes/"+boxes[name]+"/runs",{})["execution_id"]

def wait(name, expected="succeeded", after=None):
    for _ in range(160):
        runs=api(root+"boxes/"+boxes[name]+"/executions")["executions"]
        runs=[i[0] if isinstance(i,list) else i for i in runs]
        if runs and runs[0]["id"]!=after:
            e=runs[0]
            if e["state"]==expected:return e["id"]
            if e["state"] in ("failed","cancelled","expired"):break
        time.sleep(.05)
    raise AssertionError((name, expected, runs[:1], [(e["state"],e.get("error_detail")) for e in api(root+"graph")["executions"][:6]]))

def served(name,version,at=""):
    r=api(root+"slots/"+name+at)
    assert r["version"]==version,r
    t=r["file"]
    data=api(root+"files/"+t["file_id"])
    return data,t["sha256"]

with tempfile.TemporaryDirectory(prefix="auto-acceptance-") as d:
    path=pathlib.Path(d)
    with host(path):
        assert json.loads(cli("status"))["ready"]
        root,boxes=project("river-levels")
        river=root
        plan=api(root+"activations")
        version=plan["version"]
        choices={x["box_id"]:dict(enabled=x["name"]!="River feed",revision=x["revision"]) for x in plan["effects"]}
        paused=api(root+"state",{"version":version,"paused":True})
        change={"version":paused["version"],"paused":False,"effects":choices}
        api(root+"activations",dict(change,effects={}),409)
        assert api(root+"state")["paused"]
        active=api(root+"activations",change)
        api(root+"activations",change,409)
        assert not next(x for x in active["effects"] if x["name"]=="River feed")["enabled"]
        plan=api(root+"state",{"version":active["version"],"paused":True})
        choices={x["box_id"]:dict(enabled=True,revision=x["revision"]) for x in plan["effects"]}
        assert not api(root+"activations",{"version":plan["version"],"paused":False,"effects":choices})["paused"]
        print("PASS  per-tool activation and stale and incomplete plan rejection")
        print("PASS  clean boot, live CLI, idempotent creation, local sample, activation")
        start("Stations");wait("Stations")
        old=None
        for i in range(3):
            if i==1:
                assert "Execution state: succeeded" in cli("run","river-levels","Gauge readings","--watch")
            else:
                start("Gauge readings")
            old=wait("Convert","failed" if i==1 else "succeeded",old)
            for _ in range(150):
                if api(root+"slots/river.json")["version"]==(2 if i==2 else 1):break
                time.sleep(.04)
            data,h=served("river.json",2 if i==2 else 1)
            assert next(row for row in data if row["name"]=="Mill Bridge")["m"]==(.96 if i==2 else .92), data
            if i==0:first=h
            if i==1:
                assert h==first
                cursor=api(root+"graph")["cursor"]
        assert served("river.json",1,"?at="+cursor)[1]==first
        assert served("river.json",2)[1]!=first
        print("PASS  River 92, offline, 96. Identical served bytes through failure and historical seek")
        root,boxes=project("lease-offers")
        start("Lease offers");eid=wait("Review","waiting_human")
        url=root+"executions/"+eid
        compare=api(url+"/review")
        assert compare["eligible"] and [str(x["id"]) for x in compare["proposed"]]==["1","2","3"],compare
        api(url+"/submit",{"version":1,"decision":"approve"})
        api(url+"/submit",{"version":1,"decision":"reject"},409)
        wait("Review")
        wait(next(n for n in boxes if n not in ("Weekdays at eight","Lease offers","New York leases","Review")))
        for _ in range(100):
            if api(root+"slots/offers.csv")["version"]==1:break
            time.sleep(.05)
        assert len(served("offers.csv",1)[0].splitlines())==4
        api(root+"slots/offers.csv/actions",{"expected_version":1,"action":"republish","version":1},409)
        print("PASS  leases 1,2,3. Approval wins once. Republish without fresh proof blocked")
        start("Lease offers");eid=wait("Review","waiting_human",eid)
        api(root+"slots/offers.csv/actions",{"expected_version":1,"action":"withdraw"})
        api(root+"executions/"+eid+"/submit",{"version":1,"decision":"approve"},409)
        assert api(root+"slots/offers.csv")["file"] is None
        print("PASS  stale approval after a publication change refused")
        timer=root+"boxes/"+boxes["Weekdays at eight"]+"/"
        schedule=api(timer+"occurrences")
        assert len(schedule["next"])==3 and schedule["calendar"]["zone"]=="America/New_York"
        exception=dict(schedule_version=schedule["schedule_version"],scheduled_at_ms=schedule["next"][0])
        api(timer+"exceptions",exception)
        api(timer+"exceptions",exception,409)
        assert api(timer+"occurrences")["next"][:2]==schedule["next"][1:]
        print("PASS  calendar next-three, single exception and stale version protection")
        from concurrent.futures import ThreadPoolExecutor
        from threading import Barrier
        start("Lease offers"); eid=wait("Review","waiting_human",eid)
        race=Barrier(2)
        def decide(vote):
            race.wait(timeout=5)
            try:
                api(root+"executions/"+eid+"/submit",{"version":1,"decision":vote})
                return True
            except AssertionError as err:
                assert err.args[0][1]==409 and "review_closed" in err.args[0][2], err
                return False
        with ThreadPoolExecutor(2) as pool:
            wins=list(pool.map(decide,["approve","reject"]))
        assert sum(wins)==1
        print("PASS  simultaneous approval and rejection yield one winner and one conflict")
        root,boxes=project("inventory-check")
        start("Warehouse receipts");wait("Warehouse receipts")
        assert api(root+"boxes/"+boxes["Discrepancies"]+"/executions")["executions"]==[]
        start("Inventory counts")
        eid=wait("Review","waiting_human")
        api(root+"executions/"+eid+"/submit",{"version":1,"decision":"reject"})
        assert api(root+"slots/stock.csv")["version"]==0
        print("PASS  reference waits for trigger, matched inventory, rejected bytes stay private")
    with host(path,True):
        assert api("status")["headless"]
        root=river
        assert served("river.json",1,"?at="+cursor)[1]==first
        assert served("river.json",2)[1]!=first
        print("PASS  headless restart, historical and live publication pointers recovered")
