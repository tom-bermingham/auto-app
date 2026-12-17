"""Launch isolated hosts with synthetic credentials. No chat request leaves the computer."""
import json,os,signal,subprocess,sys,tempfile,time,urllib.request
from pathlib import Path

binary=Path(sys.argv[1]).resolve()
test_key="sk-or-only-for-the-offline-startup-test-749e"
http=urllib.request.build_opener(urllib.request.ProxyHandler({}))
def start(directory,mode,args=(),key=None,stdin=None,tty=None):
    env={k:v for k,v in os.environ.items() if not k.startswith("AUTO_") and k!="OPENROUTER_API_KEY"}
    if key:env["OPENROUTER_API_KEY"]=key
    base=[str(binary),"--data-dir",str(directory),"serve","--listen","127.0.0.1:0",*args]
    master=slave=None
    if tty is not None:
        import pty
        master,slave=pty.openpty()
    log=directory.parent/"check.log"
    control=directory/"control/session.json"
    with log.open("w") as sink:
        proc=subprocess.Popen(base,env=env,stdin=slave if tty is not None else subprocess.PIPE,stdout=sink,stderr=sink)
        try:
            if tty is None:
                proc.stdin.write(((stdin or "")+"\n").encode())
                proc.stdin.close()
            answered=False
            for _ in range(500):
                if proc.poll() is not None:raise RuntimeError("Startup failed")
                if tty is not None and not answered and "OpenRouter key to save" in log.read_text():
                    time.sleep(.1)
                    os.write(master,(tty+"\n").encode())
                    answered=True
                if control.is_file():break
                time.sleep(.02)
            assert control.exists(),"Host didn't start"
            if tty is not None:assert answered or tty=="skip-already-saved"
            info=json.loads(control.read_text())
            req=urllib.request.Request("http://"+info["address"]+"/api/v2/assistant",headers={"Authorization":"Bearer "+info["token"]})
            state=json.load(http.open(req,timeout=5))
            assert state["mode"]==mode,state
            if mode=="openrouter":assert state["default_model"]=="ember"
            assert test_key not in json.dumps(state)
        finally:
            if proc.poll() is None:
                if os.name=="nt":proc.terminate()
                else:proc.send_signal(signal.SIGINT)
                try:proc.wait(timeout=10)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()
            for fd in (master,slave):
                if fd is not None:os.close(fd)
            control.unlink(missing_ok=True)
    assert test_key not in log.read_text()
    assert all(test_key.encode() not in p.read_bytes() for p in directory.glob("auto.sqlite3*"))
    if tty=="skip-already-saved":assert not answered

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp);d=root/"data"
        start(d,"manual",["--headless"])
        start(d,"openrouter",key=test_key)
        start(d,"manual")
        start(d,"off",["--ai","off"],key=test_key)
        start(d,"local",["--ai","local"],key=test_key)
        start(d,"openrouter",["--openrouter-key-stdin"],key="short",stdin=test_key)
        start(d,"manual")
        f=root/"synthetic-key"
        f.write_text(test_key+"\n");f.chmod(0o600)
        start(d,"openrouter",["--openrouter-key-file",str(f),"--save-key"],key="short")
        f.unlink()
        start(d,"openrouter")
        print("PASS  Headless startup, environment, AI modes, stdin, file, temporary keys and vault restart")
        if os.name=="posix":
            start(root/"skip","manual",tty="")
            start(root/"skip","manual",tty="skip-already-saved")
            start(root/"enter","openrouter",tty=test_key)
            start(root/"enter","openrouter")
            print("PASS  Interactive prompt, remembered Skip and saved credential")
