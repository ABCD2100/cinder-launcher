"""Frozen baseline under Cinder/isolated. Raw handles survive loss of the observer."""
import ctypes
import datetime as dt
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import uuid
import time

import faults
import slot
from slot import HOME, SPIN, COMMIT, require, sha

TRIALS = ("control","card","upload","cache","pso")
EXPERIMENTS = {"sendprep": ("OPT_SENDPREP", "1")}
BASE = dict(AMD_NEIGHBOR_WARM=0,AUDIO_LOCK=1,D3D12_DRED=1,DISPLAY_MODE="borderless",
            DSTORAGE_STAGING_MB=128,DS_TRIGGERS=1,EVEN_PACING=1,KEEP_WORLD_LOAD=1,
            KEPT_MIPS_MB=2048,ONE_QUEUE=1,OPT_RECORD_PRIORITY="on",PACK_COPIES=0,
            PIPELINE_WAIT_MS=8,PRELOAD_SAFE_ENTRY=1,PROMPTS="playstation",RESIDENCY_ALIAS_POOL=0,
            SUBRENDER_WORKERS=6,TRAINER=1,WAIT_SPIN_US=50)
PATH_KEYS = ("CACHE_DIR","DATA_DIR","SDL_PATH","FSR_PATH","DLSS_PATH")


def now():
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="microseconds")


def stamp():
    return dt.datetime.now(dt.timezone.utc).strftime("%Y%m%d-%H%M%S-%f")[:-3]


def write_json(path, obj):
    tmp = path.with_name(path.name+"."+uuid.uuid4().hex+".tmp")
    with tmp.open("x",encoding="utf-8") as f:
        json.dump(obj,f,ensure_ascii=False,indent=2,allow_nan=False)
        f.flush()
        os.fsync(f.fileno())
    # Windows can deny a rename briefly while CHECK or a viewer holds
    # the old file. Retry only the same completed temp file, never the run.
    for attempt in range(6):
        try:
            tmp.replace(path)
            return
        except PermissionError:
            if attempt == 5:
                raise
            time.sleep(.01 * (2**attempt))


def normalize_experiments(experiments=()):
    require(not isinstance(experiments,(str,bytes)),"实验列表格式错误")
    out=[]
    for name in experiments:
        require(isinstance(name,str) and name in EXPERIMENTS,f"未知实验开关 {name!r}")
        if name not in out:
            out.append(name)
    return tuple(sorted(out))


def flags(trial,experiments=()):
    require(trial in TRIALS or trial=="visual","无效探针模式")
    exps = normalize_experiments(experiments)
    require(not exps or trial in ("control","card"),"实验开关仅支持 control 或 card 模式")
    cfg = dict(BASE,CARD_TIMES=int(trial=="card"))
    for name in exps:
        key,val = EXPERIMENTS[name]
        cfg[key] = val
    return {"CINDER_"+k:str(v) for k,v in cfg.items()}


def environment(run,trial,experiments=()):
    env = {k:v for k,v in os.environ.items() if not k.upper().startswith(("CINDER_", "NEXT_VISUAL_"))}
    env.update(flags(trial,experiments))
    env.update(NEXT_CAPTURE="1",RUST_LOG="info",CPU5_DIAG_MODE=trial if trial in ("upload","cache") else "control",
               NEXT_PSO_OBSERVE=str(int(trial=="pso")))
    for k,p in zip(PATH_KEYS,[SPIN/"cache",run/"data",*(HOME/"bin"/n for n in ("sdl","fsr","dlss"))]):
        env["CINDER_"+k] = str(p)
    return env


def check_auto_space(folder):
    require(shutil.disk_usage(folder).free >= 80 << 30, "自动采样要求归档盘至少剩余 80 GiB，未启动游戏")


def check_header(lines,trial,known,commit=None,experiments=(),*,private_controls=False,replay=None,probe=False,auto=False,archive_name=None):
    expected_commit = COMMIT if commit is None else commit
    require(lines and re.match(r"^(?:cinder|larp)\s+build .+, commit "+re.escape(expected_commit)+r"$",lines[0]),
            "日志首行构建身份不符")
    require(sum((s.startswith("cinder ") or s.startswith("larp ")) and "commit " in s for s in lines)==1,"存在重复程序头")
    exe = [s for s in lines if s.startswith("exe ")]
    require(len(exe)==1 and exe[0].endswith("SHA-256 "+known["next"]["runtime"]),"运行时哈希不符")
    launch = [s for s in lines if s.startswith("launch ")]
    require(len(launch)==1 and "--execute" in launch[0] and "no --console" in launch[0],"启动行不符")
    expected = dict(flags(trial,experiments),**{"CINDER_"+k:"<path>" for k in PATH_KEYS})
    if private_controls:
        expected["CINDER_CONTROLS_INI"] = "<path>"
    if probe or auto:
        import visual
        require(not (auto and (probe or replay is not None)), "自动采样不能混合手动采样或回放")
        require(trial=="visual" and private_controls and known["next"]==visual.identity("auto" if auto else "probe",archive=archive_name)[2],
                "诊断程序身份错误")
        expected["CINDER_CAPTURE"] = "<path>"
        armed = visual.AUTO_ARMED if auto else visual.PROBE_ARMED
        require(sum("r4 auto: armed" in line or "r4 probe: armed" in line for line in lines)==1,
                "GPU 采样模式冲突或未就绪")
        require(sum(armed in line for line in lines)==1, "缺少唯一的 GPU 采样准备确认")
    if replay is not None:
        require(trial=="visual" and private_controls and re.fullmatch("[0-9a-f]{64}",replay),
                "回放仅限隔离视觉会话")
        expected.update(CINDER_INPUT_SCRIPT="<path>",CINDER_CAPTURE="<path>",
                        CINDER_CAPTURE_WORLD="1",CINDER_CAPTURE_WORLD_EVERY="8")
        require(any("input script: played on pad slot 0" in line for line in lines),"未确认手柄回放")
    found = re.findall(r"\b((?:CINDER|LARP)_(\w+))=(\S+)", launch[0])
    prefixes = {full.split("_", 1)[0] for full, _, _ in found}
    require(len(prefixes) <= 1, "运行参数混用新旧前缀")
    norm_found = sorted((suffix, val) for _, suffix, val in found)
    norm_expected = sorted((k.split("_", 1)[1], v) for k, v in expected.items())
    require(norm_found == norm_expected, "运行参数与模式不符")
    require(not any(s.startswith("launcher session:") for s in lines),"原始流已有尾行")


def tail(s):
    base = (f"launcher session: utc={s['utc']} pid={s['pid']} trial={s['trial']} "
            f"attempt={s['attempt']} commit={s['commit']} priority_requested=abovenormal "
            f"priority_actual={s['priority']} exit={s['exit']}")
    exps = normalize_experiments(s.get("experiments") or ())
    return base + (f" experiments={','.join(exps)}" if exps else "")


def merged(out,err):
    return b"".join(b+(b"" if not b or b.endswith(b"\n") else b"\n") for b in (out,err))


def archive(folder,s,known,*,mip=False):
    out,err = [(folder/f).read_bytes() for f in ("stdout.log","stderr.log")]
    body = merged(out,err)
    lines = faults.clean(body.decode("utf-8-sig",errors="replace").splitlines())
    s["faults"] = faults.classify(lines,s["exit"])
    s["header_error"] = None
    try:
        expected_commit = COMMIT
        if s["trial"]=="visual":
            import visual
            profile = s["profile"]
            _,expected_commit,pair = visual.identity(profile)
            require(not mip and s["commit"]==expected_commit and s["pair"]==pair
                    and s["run"]==folder.parent.name and s["run"].endswith("-visual-"+profile),
                    "视觉候选身份不符")
            known = dict(known,next=pair)
        if mip:
            import mip_probe
            known = mip_probe.scoped(known,s["trial"],s.get("experiments"),folder.parent.name)
            expected_commit = mip_probe.COMMIT
            require(s["commit"]==expected_commit and s["pair"]==known["next"]
                    and s["run"]==folder.parent.name,"MIP 候选身份不符")
        check_header(lines,s["trial"],known,commit=expected_commit,experiments=s.get("experiments") or (),
                     private_controls="controls_sha" in s,replay=s.get("replay_sha"),probe=s.get("profile")=="probe",auto=s.get("profile")=="auto",
                     )
    except ValueError as e:
        s["header_error"] = str(e)
    name = f"play-{s['utc']}-{s['pid']}.log"
    dst = folder/"sessions"/name
    dst.parent.mkdir()
    with dst.open("xb") as f:
        f.write(body)
        f.write((tail(s)+"\n").encode())
        f.flush()
        os.fsync(f.fileno())
    require(dst.read_bytes()==body+(tail(s)+"\n").encode(),"归档内容不符")
    s["digests"] = {str(p.relative_to(folder).as_posix()):sha(p)
                    for p in (folder/"stdout.log",folder/"stderr.log",dst)}
    s["archive"] = name
    s["state"] = "archived"
    write_json(folder/"state.json",s)


def priority(p):
    fn = ctypes.WinDLL("kernel32").GetPriorityClass
    fn.argtypes=[ctypes.c_void_p]
    fn.restype=ctypes.c_uint32
    val = fn(int(p._handle))
    return {0x8000:"AboveNormal",0x20:"Normal",0x80:"High"}.get(val, "unknown")


def sample(folder,p):
    return subprocess.Popen([slot.POWERSHELL,"-NoProfile","-NonInteractive","-ExecutionPolicy","Bypass",
                             "-File",HOME/"tools/Sample.ps1","-TargetId",str(p.pid),"-Csv",folder/f"cpu-{p.pid}.csv"],
                            creationflags=subprocess.CREATE_NO_WINDOW,stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)


def attempt(run,trial,number,title,known,experiments=(),*,mip=False,profile=None,replay=None):
    exps = normalize_experiments(experiments)
    runtime,commit,pair = slot.TARGET["runtime"],COMMIT,known["next"]
    if trial=="visual":
        import visual
        require(not mip and not exps,"视觉会话不能混用探针或实验开关")
        runtime,commit,pair = visual.identity(profile)
    if mip:
        import mip_probe
        pair = mip_probe.scoped(known,trial,exps,run.name)["next"]
        runtime,commit = mip_probe.RUNTIME_PATH,mip_probe.COMMIT
    folder = run/f"attempt-{number}"
    folder.mkdir()
    state = folder/"state.json"
    s = dict(run=run.name,trial=trial,attempt=number,commit=commit,pair=pair,seed=known["seed"],
             utc=stamp(),started=now(),state="starting",pid=None,exit=None,priority="unknown")
    if trial=="visual":
        s["profile"] = profile
    if exps:
        s["experiments"] = list(exps)
    write_json(state,s)
    try:
        slot.idle()
        env = environment(run,trial,experiments=exps)
        if trial=="visual":
            files = visual.verify(profile)
            s["settings_sha"] = visual.check_data(run,profile)
            if profile == "drive":
                require(replay is None, "免采集试驾不接受回放")
                env.pop("NEXT_CAPTURE")
                env.pop("CPU5_DIAG_MODE")
                env.pop("NEXT_PSO_OBSERVE")
            else:
                env["NEXT_CAPTURE"] = "1" if profile=="r3" else "visual"
            if profile in ("probe", "auto"):
                if profile == "auto":
                    check_auto_space(folder)
                env["NEXT_VISUAL_PROBE"] = visual.AUTO_SPEC if profile == "auto" else visual.PROBE_SPEC
                if replay is None:
                    frames = slot.local(folder/"frames")
                    frames.mkdir()
                    env["CINDER_CAPTURE"] = str(frames)
        else:
            slot.verify_pair(slot.TARGET,known["next"])
            files = slot.check_seed()
        if mip:
            mip_probe.verify()
            mip_probe.check_data(run)
            env["CINDER_CACHE_DIR"] = str(mip_probe.prepare_cache())
        # F10 saves to the loaded file. Never let a retry inherit those edits.
        source = "visual-controls.ini" if trial=="visual" and "visual-controls.ini" in files else "controls.ini"
        controls = slot.local(folder/"controls.ini")
        with controls.open("xb") as dst:
            dst.write(slot.local(SPIN/source).read_bytes())
        slot.verify(controls,files[source])
        s["controls_sha"] = files[source]
        env["CINDER_CONTROLS_INI"] = str(controls)
        if replay is not None:
            require(trial=="visual" and not mip and isinstance(replay,bytes) and 0<len(replay)<=8192,
                    "回放仅限隔离视觉会话")
            script = slot.local(folder/"drive.txt")
            with script.open("xb") as dst:
                dst.write(replay)
            s["replay_sha"] = sha(script)
            frames = slot.local(folder/"frames")
            frames.mkdir()
            env.update(CINDER_INPUT_SCRIPT=str(script),CINDER_CAPTURE=str(frames),
                       CINDER_CAPTURE_WORLD="1",CINDER_CAPTURE_WORLD_EVERY="8")
        args = [runtime,"run",title,"--execute","--","-skipToIIS"]
        with (folder/"stdout.log").open("xb") as out,(folder/"stderr.log").open("xb") as err:
            p = subprocess.Popen(args,cwd=SPIN,env=env,stdin=subprocess.DEVNULL,
                                 stdout=out,stderr=err,creationflags=subprocess.ABOVE_NORMAL_PRIORITY_CLASS)
            observer = None
            try:
                s.update(pid=p.pid,state="running",priority=priority(p))
                write_json(state,s)
                tag = f" [实验: {','.join(exps)}]" if exps else ""
                print(f"第 {number} 次进程已启动，PID {p.pid}，模式 {trial}{tag}。",flush=True)
                if profile != "drive":
                    try:
                        observer = sample(folder,p)
                    except OSError as e:
                        s["sampler_error"] = str(e)
            finally:
                s.update(exit=p.wait(),ended=now(),state="exited")
                try:
                    write_json(state,s)
                finally:
                    # Always reap our own observer, even if saving exit state failed.
                    if observer is not None:
                        try:
                            s["sampler_exit"] = observer.wait(timeout=4)
                        except subprocess.TimeoutExpired:
                            s["sampler_error"] = "observer_timeout"
                            observer.terminate()
                            s["sampler_exit"] = observer.wait(timeout=4)
        try:
            s["sampler_sha"] = sha(folder/f"cpu-{p.pid}.csv")
        except OSError:
            s["sampler_sha"] = None
        if mip:
            archive(folder,s,known,mip=True)
        else:
            archive(folder,s,known)
        return s
    except Exception as e:
        s.update(failed_at=s["state"],state="failed",error=str(e))
        write_json(state,s)
        raise


def cold_allowed(f):
    if f["status"]!="cold_drained" or len(f["menu"])!=1:
        return False
    menu = f["menu"][0]
    # Use the exact driver sum. The two original fields are individually
    # rounded down and lose up to 1998 microseconds in combination.
    return (menu.get("wall_ms",0)>=90000 and menu.get("slow",0)>=32 and
            (f["cold_driver_us"] or 0)>=120000000 and menu["line"]<f["drained_lines"][0])


def result_status(s):
    if s["faults"]["gpu_failure"]:
        return "gpu_failure"
    if s["header_error"]:
        return "identity_mismatch"
    if s["faults"]["status"]=="cold_drained" and not cold_allowed(s["faults"]):
        return "unverified_hold"
    return s["faults"]["status"]


def run_test(trial,experiments=(),*,mip=False,profile=None,replay=None):
    require(replay is None or trial=="visual","回放只适用于视觉测试")
    exps = normalize_experiments(experiments)
    require((trial=="visual") == (profile is not None),"视觉配置与会话类型不符")
    require(not exps or trial in ("control","card"),"实验开关仅支持 control 或 card 模式")
    known = slot.manifest()
    if mip:
        import mip_probe
        require(trial=="upload" and not exps,"MIP 只接受 UPLOAD 基线")
        mip_probe.verify()
    if trial=="visual":
        import visual
        if profile == "drive":
            require(replay is None, "免采集试驾不接受回放")
        if profile == "auto":
            require(replay is None, "自动采样不混用回放")
            check_auto_space(HOME)
        files = visual.verify(profile,check_cache=False)
        _,commit,_ = visual.identity(profile)
    else:
        files = slot.check_seed()
        slot.verify_pair(slot.TARGET,known["next"])
    title = Path((SPIN/"game-dir.txt").read_text(encoding="utf-8-sig").strip())/"game_scarlett_master.exe"
    require(title.is_absolute() and title.is_file(),"找不到登记的游戏入口")
    require((HOME/"bin/sdl/SDL3.dll").is_file(),"缺少手柄运行库")
    suffix = "-" + trial + (("-" + "-".join(exps)) if exps else "")
    if trial=="visual":
        suffix += "-" + profile
    if mip:
        suffix = mip_probe.SUFFIX
    run = slot.local(HOME/"runs"/(stamp()+"-"+uuid.uuid4().hex[:8]+suffix))
    run.mkdir(parents=True)
    result = dict(run=run.name,trial=trial,started=now(),status="preparing",attempts=[])
    if trial=="visual":
        result.update(variant=commit,profile=profile)
    if mip:
        result["variant"] = mip_probe.COMMIT
    if exps:
        result["experiments"] = list(exps)
    write_json(run/"result.json",result)
    print("测试目录",run,flush=True)
    try:
        shutil.copytree(SPIN/"baseline",run/"data")
        for name,h in files.items():
            if name.startswith("baseline/"):
                slot.verify(run/"data"/name[9:],h)
        if trial=="visual":
            result["settings_sha"] = visual.check_data(run,profile,prepare=True)
        for n in (1,2):
            result.update(status="running",active_attempt=n)
            write_json(run/"result.json",result)
            if mip:
                s = attempt(run,trial,n,title,known,mip=True)
            elif trial=="visual":
                s = attempt(run,trial,n,title,known,profile=profile,replay=replay)
            else:
                s = attempt(run,trial,n,title,known,experiments=exps) if exps else attempt(run,trial,n,title,known)
            status = result_status(s)
            result["attempts"].append(dict(pid=s["pid"],exit=s["exit"],status=status,
                                           state_sha=sha(run/f"attempt-{n}/state.json")))
            result.update(status=status,ended=now())
            write_json(run/"result.json",result)
            if status!="cold_drained" or n==2:
                break
            print("冷启动已排空并归档，保护性重开一次。",flush=True)
        if status=="cold_drained":
            result["status"]="two_cold_holds"
            write_json(run/"result.json",result)
        print("收尾状态",result["status"],flush=True)
        return run, (0 if status=="exited_zero" else s["exit"] or 1)
    except Exception as e:
        result.update(status="failed",error=str(e),ended=now())
        write_json(run/"result.json",result)
        raise
