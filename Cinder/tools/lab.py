"""Build a synthetic, self-contained entry lab. Only mocks may be launched here."""
from pathlib import Path
import json
import os
import re
import shutil
import subprocess
import sys
import time
import uuid

HOME=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(HOME))
import slot
import session
from tests import test_measurements as fixture
from tests.test_prepare import stream

def write(p,data):
    p.parent.mkdir(parents=True,exist_ok=True)
    if isinstance(data,bytes):
        p.write_bytes(data)
    else:
        p.write_text(data,"utf-8")

def read(p):
    return json.loads(p.read_text("utf-8-sig"))


def create():
    lab=HOME/"qa"/("stub-"+uuid.uuid4().hex[:8])
    lab.mkdir()
    loc=lab/"Cinder"
    loc.mkdir()
    for pattern in ("slot.py","tools/*.py","tools/Sample.ps1","seed.json","review/p01/replay.csv"):
        for p in HOME.glob(pattern):
            write(loc/p.relative_to(HOME),p.read_bytes())
    for name in ("parsers/report.py","parsers/cpu_report.py","src/tools/frame-report/frame_report.py"):
        write(loc/name,(HOME/name).read_bytes())
    bindir=lab/"Cinder/bin"
    (bindir/"sdl").mkdir(parents=True)
    for directory in ("data","cache","logs"):
        write(loc/directory/"untouched.txt","formal")
    spin=loc/"isolated"
    (spin/"cache/pipelines").mkdir(parents=True)
    write(bindir/"sdl/SDL3.dll","stub")
    write(lab/"stub game/game_scarlett_master.exe","stub")
    write(spin/"game-dir.txt",str(lab/"stub game"))
    write(spin/"options.ini","stub")
    write(spin/"baseline/seed.txt","initial")
    for name in ("controls.ini","user.env"):
        write(spin/name,"stub")
    seed=read(HOME/"seed.json")
    seed["files"]={p.relative_to(spin).as_posix():slot.sha(p) for p in spin.rglob("*") if p.is_file()}
    write(loc/"seed.json",json.dumps(seed))
    for mode in session.TRIALS:
        lines=[
            "settings       fixture.ini: 47 of 115 options set: "+", ".join(f"{k}={v}" for k,v in seed["settings"].items()),
            "settings       the title's own values: object_detail_distance=1, grass_lod=1, small_cull_threshold=1",
            "gpu            AMD Radeon RX 7900 XT (vendor 0x1002, device 0x744c), driver 1.2.3.4, stub",
            *fixture.example(mode)
        ]
        if mode=="pso":
            lines.extend(s.replace("pid=1 ","pid=777 ") for s in stream())
        write(spin/("template-"+mode+".txt"),"\n".join(lines)+"\n")
    pkg=loc/"package"
    pkg.mkdir(parents=True)
    csc=Path(os.environ["SystemRoot"])/"Microsoft.NET/Framework64/v4.0.30319/csc.exe"
    subprocess.run([csc,"/nologo","/codepage:65001","/out:"+str(bindir/slot.EXE),HOME/"tools/Stub.cs"],check=True)
    build=lab/"Cinder"/slot.BUILD
    write(build,"stub mainline")
    catalog={"seed":slot.sha(loc/"seed.json"),"next":{"runtime":slot.sha(bindir/slot.EXE),"build":slot.sha(build)}}
    write(pkg/"hashes.json",json.dumps(catalog))
    path=loc/"slot.py"
    code,n=re.subn(r'^MANIFEST_SHA = "[a-z0-9]+"$',f'MANIFEST_SHA = "{slot.sha(pkg/"hashes.json")}"',
                   path.read_text("utf-8"),flags=re.M)
    assert n==1
    write(path,code)
    return lab


def check_pair(lab,v):
    catalog=read(lab/"Cinder/package/hashes.json")
    for k,p in (("runtime",lab/"Cinder/bin"/slot.EXE),("build",lab/"Cinder"/slot.BUILD)):
        assert slot.sha(p)==catalog[v][k],(p,v)


def launch(lab,cmd,which="normal",expect=0,asynchronous=False):
    assert lab.parent==HOME/"qa"
    if not lab.name.startswith("stub-") or not (lab/"stub game/game_scarlett_master.exe").is_file():
        raise RuntimeError("not a test directory")
    env=dict(os.environ,NEXT_FIXTURE=which,CINDER_WAIT_SPIN_US="0",CINDER_SKIP_PIPELINES="1",
             CINDER_CARD_TIMES="1",CPU5_DIAG_MODE="cache",NEXT_PSO_OBSERVE="1",RUST_LOG="warn")
    mode=cmd.lower().removesuffix("_sendprep")
    args=[sys.executable,"-E","-s","-B","-X","utf8",lab/"Cinder/tools/entry.py","card" if mode=="play" else mode]
    if cmd.endswith("_SENDPREP"):
        args.append("--sendprep")
    if not cmd.isupper() and cmd!="first":
        args.append("--worker")
    p=subprocess.Popen(args,cwd=lab/"Cinder",env=env,stdin=subprocess.PIPE,
                       stdout=subprocess.PIPE,stderr=subprocess.STDOUT,creationflags=subprocess.CREATE_NO_WINDOW)
    if asynchronous:
        return p
    out,_=p.communicate(b"\r\n",timeout=60)
    text=out.decode("utf-8","replace")
    write(lab/f"{time.time_ns()}-{cmd}-{which}.txt",out)
    assert (p.returncode==expect if expect is not None else p.returncode!=0), (cmd,which,p.returncode,text[-1200:])
    print("PASS",cmd,which,p.returncode,flush=True)
    return text


def latest(lab):
    return max((lab/"Cinder/runs").iterdir(),key=lambda p:p.name)


def wait_until(test,timeout=30):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        try:
            if test():
                return
        except (ValueError,OSError,KeyError):
            pass
        time.sleep(.1)
    raise TimeoutError(test)


def wrappers():
    lab=create()
    print(lab,flush=True)
    loc=lab/"Cinder"
    check_pair(lab,"next")
    launch(lab,"CHECK")
    p=subprocess.run([sys.executable,"-E","-s","-B","-X","utf8",loc/"tools/entry.py","check","invalid"],
                     cwd=loc,creationflags=subprocess.CREATE_NO_WINDOW,stdin=subprocess.DEVNULL,
                     capture_output=True,timeout=10)
    assert p.returncode==2,(p.returncode,p.stderr)
    print("PASS unexpected check arguments rejected",flush=True)
    for invalid in ("invalid","restore","activate"):
        launch(lab,invalid,expect=2)
    assert not (loc/"runs").exists()
    launch(lab,"FIRST","sample")
    check_pair(lab,"next")
    run=latest(lab)
    assert read(run/"report.json")["accepted"]
    assert read(run/"report.json")["process"]["samples"]>=1
    launch(lab,"REPORT")
    check_pair(lab,"next")
    for cmd,mode in [("PLAY","card"),("UPLOAD","upload"),("CACHE","cache"),("CONTROL","control"),("PSO","pso")]:
        launch(lab,cmd,"cold" if mode=="card" else "normal")
        run=latest(lab)
        r=read(run/"result.json")
        assert len(r["attempts"])==(2 if mode=="card" else 1)
        assert r["trial"]==mode and r["status"]=="exited_zero"
        assert read(run/"report.json")["accepted"]
        assert read(run/"report.json")["mode"]==mode
        for f in run.glob("attempt-*"):
            assert "中文原始流。" in (f/"stdout.log").read_text("utf-8")
            assert (f/"stderr.log").is_file() and len(list(f.glob("sessions/*.log")))==1
            assert read(f/"state.json")["trial"]==mode
    matched=[next(loc.glob(f"runs/*-{mode}")) for mode in ("control","card")]
    result=subprocess.run([sys.executable,"-X","utf8","-B",loc/"tools/compare.py",*matched],
                          creationflags=subprocess.CREATE_NO_WINDOW,capture_output=True,timeout=25)
    assert result.returncode==0 and json.loads(result.stdout)["mode"]=="card",result.stderr[-400:]
    print("PASS validated CONTROL and CARD compared by load only",flush=True)
    for cmd,mode in [("CONTROL_SENDPREP","control"),("PLAY_SENDPREP","card")]:
        launch(lab,cmd,"cold" if mode=="card" else "normal")
        run=latest(lab)
        r=read(run/"result.json")
        assert r["trial"]==mode and r["experiments"]==["sendprep"] and r["status"]=="exited_zero"
        rep=read(run/"report.json")
        assert rep["accepted"] and rep["experiments"]==["sendprep"]
        for f in run.glob("attempt-*"):
            st=read(f/"state.json")
            assert st["experiments"]==["sendprep"]
            arc=(f/"sessions"/st["archive"]).read_text("utf-8")
            assert "CINDER_OPT_SENDPREP=1" in arc and "experiments=sendprep" in arc
    for mode in ("control","card"):
        base_run=next(loc.glob(f"runs/*-{mode}"))
        exp_run=next(loc.glob(f"runs/*-{mode}-sendprep"))
        ab=subprocess.run([sys.executable,"-X","utf8","-B",loc/"tools/compare.py",base_run,exp_run],
                          creationflags=subprocess.CREATE_NO_WINDOW,capture_output=True,timeout=25)
        assert ab.returncode==0 and json.loads(ab.stdout)["comparison_kind"]=="experiment_ab",ab.stderr[-400:]
    bad_exp=subprocess.run([sys.executable,"-X","utf8","-B",loc/"tools/entry.py","pso","--sendprep"],cwd=loc,
                           creationflags=subprocess.CREATE_NO_WINDOW,capture_output=True,timeout=10)
    assert bad_exp.returncode!=0
    print("PASS sendprep A/B isolated wrappers and compare.py validated",flush=True)
    for case,status,n,exit_code in [("twice","two_cold_holds",2,73),("gpu","gpu_failure",1,73),
                                  ("archive","failed",1,1),("timeout","drain_timeout",1,74),
                                  ("bare73","abnormal_exit",1,73),("abnormal","abnormal_exit",1,17),
                                  ("badgate","unverified_hold",1,73),("mismatch","identity_mismatch",1,73)]:
        launch(lab,"control",case,exit_code)
        run=latest(lab)
        assert read(run/"result.json")["status"]==status
        assert len(list(run.glob("attempt-*")))==n
        assert (run/"attempt-1/stdout.log").is_file() and (run/"attempt-1/stderr.log").is_file()
        if case=="archive":
            s=read(run/"attempt-1/state.json")
            assert s["state"]=="failed" and s["failed_at"]=="exited"
        else:
            assert not read(run/"report.json")["accepted"]
    check_pair(lab,"next")
    launch(lab,"FIRST","gpu",73)
    check_pair(lab,"next")
    p=launch(lab,"first","linger",asynchronous=True)
    wait_until(lambda: read(latest(lab)/"attempt-1/state.json")["state"]=="running")
    launch(lab,"control","duplicate",1)
    p.terminate()
    p.communicate(timeout=10)
    wait_until(lambda:read(latest(lab)/"report.json")["accepted"])
    check_pair(lab,"next")
    print("PASS closed display shell did not break wait/archive or change mainline",flush=True)
    before=latest(lab)
    p=launch(lab,"control","linger",asynchronous=True)
    wait_until(lambda: latest(lab)!=before and (latest(lab)/"attempt-1/stdout.log").stat().st_size>0)
    p.terminate()
    p.communicate(timeout=10)
    run=latest(lab)
    assert read(run/"attempt-1/state.json")["state"]=="running"
    launch(lab,"control","busy",expect=1)
    wait_until(lambda:not slot.busy())
    assert "running" in launch(lab,"CHECK")
    launch(lab,"REPORT",expect=2)
    assert not read(run/"report.json")["accepted"]
    assert (run/"attempt-1/stdout.log").stat().st_size>0 and (run/"attempt-1/stderr.log").stat().st_size>0
    assert not (run/"attempt-1/sessions").exists()
    check_pair(lab,"next")
    print("PASS worker termination leaves raw, no invented exit. Seed, controls and original pair intact.",flush=True)
    assert (loc/"isolated/baseline/seed.txt").read_text()=="initial"
    for directory in ("data","cache","logs"):
        marker=loc/directory/"untouched.txt"
        assert list(marker.parent.iterdir())==[marker] and marker.read_text()=="formal"
    print("PASS shared Cinder folder: formal data, cache and logs untouched",flush=True)


if __name__=="__main__":
    assert __debug__
    wrappers()
