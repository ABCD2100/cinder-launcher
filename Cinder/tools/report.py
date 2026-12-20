"""Validate one local run and produce a human timeline plus machine-readable detail."""
import argparse
import csv
import datetime as dt
import json
from pathlib import Path
import re

import sys
if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import baseline
import events
import faults
import metrics
import session
import slot
import timeline
from slot import HOME, COMMIT, require, sha

def read(path):
    return json.loads(path.read_text("utf-8-sig"))


def text_lines(path):
    return path.read_text("utf-8-sig",errors="replace").splitlines()


def check_attempt(folder,item,run,mode,number,known,commit=COMMIT,experiments=()):
    state = folder/"state.json"
    require(sha(state)==item["state_sha"],"尝试状态摘要不符")
    s = read(state)
    exps = session.normalize_experiments(experiments)
    require(s["state"]=="archived" and s["run"]==run.name and s["attempt"]==number and
            s["trial"]==mode and s["commit"]==commit and s["pair"]==known["next"] and
            s["seed"]==known["seed"] and session.normalize_experiments(s.get("experiments") or ())==exps
            and not s["header_error"],"运行身份、模式或收尾状态不符")
    require(type(s["pid"]) is int and s["pid"]>0 and s["pid"]==item["pid"] and
            type(s["exit"]) is int and s["exit"]==item["exit"],"PID 或退出信息不符")
    require(re.fullmatch(r"\d{8}-\d{6}-\d{3}",s["utc"]) and
            dt.datetime.fromisoformat(s["ended"])>=dt.datetime.fromisoformat(s["started"]),"无效时间")
    name = f"play-{s['utc']}-{s['pid']}.log"
    log = folder/"sessions"/name
    require(s["archive"]==name and list((folder/"sessions").glob("*.log"))==[log],"归档命名错误或重复")
    files = [folder/"stdout.log",folder/"stderr.log",log]
    require({p.relative_to(folder).as_posix():sha(p) for p in files}==s["digests"],"原始流或归档摘要不符")
    body = session.merged(files[0].read_bytes(),files[1].read_bytes())
    require(log.read_bytes()==body+(session.tail(s)+"\n").encode(),"尾行或流合并不符")
    lines = faults.clean(body.decode("utf-8-sig",errors="replace").splitlines())
    if "replay_sha" in s:
        slot.verify(folder/"drive.txt",s["replay_sha"])
    session.check_header(lines,mode,known,commit=commit,experiments=exps,
                         private_controls="controls_sha" in s,replay=s.get("replay_sha"),probe=s.get("profile")=="probe",auto=s.get("profile")=="auto",archive_name=run.name)
    observed = faults.classify(lines,s["exit"])
    require(observed==s["faults"] and observed["status"]==item["status"],"故障分类不符")
    require(observed["status"] in ("cold_drained","exited_zero"),"无正常退出或发生 GPU 故障")
    require(len(observed["menu"])==1, "缺少完整入场统计或重复入场")
    if observed["status"]=="cold_drained":
        require(session.cold_allowed(observed),"保护条件或排空证据不足")
    else:
        require(observed["entered"] and s["priority"]=="AboveNormal","未进入世界或进程优先级不符")
    lines.append(session.tail(s))
    return s,lines


def profile(lines):
    seed = read(HOME/"seed.json")["settings"]
    settings = [s for s in lines if s.startswith("settings ") and "options set: " in s]
    require(len(settings)==1,"缺少唯一的启动设置行")
    items = [z.split("=",1) for z in settings[0].split("options set: ",1)[1].split(", ")]
    require(len(items)==len(seed) and dict(items)==seed, "启动设置与固定混合画质不符")
    defaults = [s for s in lines if "the title's own values:" in s]
    require(len(defaults)==1 and all(re.search(r"\b"+k+r"=1(?:\.0+)?(?:,|$)",defaults[0])
                                    for k in ("object_detail_distance","grass_lod","small_cull_threshold")),
            "三项距离或剔除基线缺失或改变")
    require(any("recording threads: 6 " in s for s in lines),"录制线程数不符")
    require(any("host pipeline workers: started workers=" in s for s in lines),"未知预热池")
    return seed


_PSO_KEY_RE = re.compile(r"^[0-9a-f]{32}$")


def _parse_utc(value):
    if not isinstance(value,str) or not value:
        return None
    try:
        parsed=dt.datetime.fromisoformat(value)
    except ValueError:
        return None
    if parsed.tzinfo is None:
        parsed=parsed.replace(tzinfo=dt.timezone.utc)
    return parsed


def _parse_bool(value):
    if isinstance(value,bool):
        return value
    if value in ("1","True","true"):
        return True
    if value in ("0","False","false"):
        return False
    return None


def _parse_float(value):
    if value in (None,""):
        return None
    try:
        return float(value)
    except (TypeError,ValueError):
        return None


def _parse_int(value):
    if value in (None,""):
        return None
    try:
        return int(value)
    except (TypeError,ValueError):
        return None


def collect_prior_risks(before_utc=None,exclude_run=None,runs_dir=None,legacy_csv=None,include_legacy=True):
    # No key is baked into the program. Historical slow keys only provide
    # scenario inputs. 4 MiB is a stated sensitivity point, not a measured cost.
    cutoff=None
    if before_utc is not None:
        cutoff=_parse_utc(before_utc)
        require(cutoff is not None,"无效的比较时间截点")
    base_runs=HOME/"runs" if runs_dir is None else Path(runs_dir)
    samples=[]
    sources={}
    by_build={}
    by_adapter_driver={}
    if base_runs.is_dir():
        for run_dir in sorted(base_runs.iterdir(),key=lambda p:p.name):
            if not run_dir.is_dir() or run_dir.name==exclude_run:
                continue
            res_path=run_dir/"result.json"
            rep_path=run_dir/"report.json"
            if not (res_path.is_file() and rep_path.is_file()):
                continue
            try:
                res=read(res_path)
                rep=read(rep_path)
            except (OSError,ValueError):
                continue
            if (res.get("run")!=run_dir.name or res.get("status")!="exited_zero"
                    or rep.get("accepted") is not True or rep.get("run")!=run_dir.name):
                continue
            ended_dt=_parse_utc(res.get("ended"))
            if ended_dt is None:
                continue
            if cutoff is not None and not (ended_dt<cutoff):
                continue
            attempts=res.get("attempts")
            if not isinstance(attempts,list) or not attempts or rep.get("attempts")!=attempts:
                continue
            pso_block=rep.get("pso")
            if not isinstance(pso_block,dict) or pso_block.get("issues"):
                continue
            verified=True
            for idx,item in enumerate(attempts,1):
                st_path=run_dir/f"attempt-{idx}/state.json"
                if not isinstance(item,dict) or not st_path.is_file() or sha(st_path)!=item.get("state_sha"):
                    verified=False
                    break
            if not verified:
                continue
            info=rep.get("info") if isinstance(rep.get("info"),dict) else {}
            pair=rep.get("pair") if isinstance(rep.get("pair"),dict) else {}
            adapter=info.get("adapter") or "unknown"
            driver=info.get("driver") or "unknown"
            build_id=pair.get("build") or rep.get("commit") or "unknown"
            src_name=f"run:{run_dir.name}"
            for e in pso_block.get("events",[]):
                key=e.get("pso")
                if not isinstance(key,str) or not _PSO_KEY_RE.fullmatch(key):
                    continue
                samples.append(dict(
                    source=src_name,run=run_dir.name,ended=res["ended"],
                    commit=rep.get("commit"),build=build_id,adapter=adapter,driver=driver,
                    pso=key,generation=e.get("generation"),quad=_parse_bool(e.get("quad")),
                    build_ms=_parse_float(e.get("build_ms")),
                    wait_union_ms=_parse_float(e.get("wait_union_ms")),
                    title_lead_ms=_parse_float(e.get("title_lead_ms")),
                    listed=_parse_bool(e.get("listed")),warmed=_parse_bool(e.get("warmed")),
                    world_load=_parse_bool(e.get("world_load")),cache_path=e.get("cache_path"),
                ))
    if include_legacy:
        csv_path=HOME/"review/p01/replay.csv" if legacy_csv is None else Path(legacy_csv)
        if csv_path.is_file():
            with csv_path.open(encoding="utf-8-sig") as f:
                rows=list(csv.DictReader(f))
            for r in rows:
                key=(r.get("pso") or "").strip().lower()
                if not _PSO_KEY_RE.fullmatch(key):
                    continue
                samples.append(dict(
                    source="legacy:review/p01/replay.csv",run=None,ended=None,
                    commit=r.get("sample") or "legacy",build=r.get("sample") or "legacy",
                    adapter="legacy",driver="legacy",pso=key,
                    generation=_parse_int(r.get("generation")),quad=_parse_bool(r.get("quad")),
                    build_ms=_parse_float(r.get("build_ms")),
                    wait_union_ms=_parse_float(r.get("wait_union_ms")),
                    title_lead_ms=_parse_float(r.get("title_lead_ms")),
                    listed=_parse_bool(r.get("listed")),warmed=_parse_bool(r.get("warmed")),
                    world_load=_parse_bool(r.get("world_load")),cache_path=r.get("cache_path") or None,
                ))
    prior={}
    quad_counts={"non_quad":0,"quad":0,"unknown":0}
    non_quad_keys=set()
    quad_keys=set()
    for s in samples:
        src=s["source"]
        sources[src]=sources.get(src,0)+1
        b=s["build"]
        by_build[b]=by_build.get(b,0)+1
        ad=f"{s['adapter']} | {s['driver']}"
        by_adapter_driver[ad]=by_adapter_driver.get(ad,0)+1
        q=s["quad"]
        if q is False:
            quad_counts["non_quad"]+=1
            non_quad_keys.add(s["pso"])
            if s["build_ms"] is not None and s["build_ms"]>0:
                est_us=max(1,int(round(s["build_ms"]*1000)))
                prev=prior.get(s["pso"])
                if prev is None or est_us>prev[0]:
                    prior[s["pso"]]=(est_us,4<<20)
        elif q is True:
            quad_counts["quad"]+=1
            quad_keys.add(s["pso"])
        else:
            quad_counts["unknown"]+=1
    summary=dict(
        samples=len(samples),prior_keys=len(prior),
        non_quad_keys=len(non_quad_keys),quad_keys=len(quad_keys),
        by_source=sources,by_build=by_build,by_adapter_driver=by_adapter_driver,
        by_quad=quad_counts,memory_assumption_b=4<<20,
    )
    return dict(prior=prior,samples=samples,summary=summary)


def prior_risks(*args,**kwargs):
    return collect_prior_risks(*args,**kwargs)["prior"]


def validate(run, *, scenario=None):
    known = slot.manifest()
    slot.verify(HOME/"seed.json",known["seed"])
    # Archived sessions keep their exact recorded result, attempt digests, commit and pair.
    # Cross-version comparisons remain blocked unless compare.py registers same-EXE metadata migration.
    old = known.get("archived",{}).get(run.name)
    archived_meta = None
    expected_commit = COMMIT
    if old:
        require(sha(run/"result.json")==old["result_sha"],"历史会话摘要有变")
        pair = old.get("pair")
        require(isinstance(pair,dict) and isinstance(pair.get("runtime"),str) and pair["runtime"]
                and isinstance(pair.get("build"),str) and pair["build"],"历史配对格式错误")
        archived_commit = old.get("commit", COMMIT)
        require(isinstance(archived_commit,str) and archived_commit,"历史构建标识无效")
        expected_commit = archived_commit
        mig = old.get("migrated_to")
        if mig is not None:
            require(isinstance(mig,dict) and mig.get("runtime")==pair["runtime"]
                    and isinstance(mig.get("build"),str) and mig["build"]
                    and mig["build"]!=pair["build"]
                    and isinstance(mig.get("reason"),str) and mig["reason"],"历史迁移关系无效")
        archived_meta = dict(run=run.name,result_sha=old["result_sha"],pair=dict(pair),
                             migrated_to=dict(mig) if mig is not None else None)
        known = dict(known,next=pair)
    obj = read(run/"result.json")
    result_sha = sha(run/"result.json")
    mode = obj["trial"]
    exps = session.normalize_experiments(obj.get("experiments") or ())
    require(not exps or mode in ("control","card"),"实验开关与模式不符")
    suffix = "-" + mode + (("-" + "-".join(exps)) if exps else "")
    mip = run.name.endswith("-upload-mip")
    if mip:
        import mip_probe
        require(not old and obj.get("variant")==mip_probe.COMMIT,"MIP 会话标记不符")
        known = mip_probe.scoped(known,mode,exps,run.name)
        expected_commit = mip_probe.COMMIT
        suffix = mip_probe.SUFFIX
    else:
        require("variant" not in obj,"错误的候选会话标记")
    require(obj["run"]==run.name and mode in session.TRIALS and run.name.endswith(suffix)
            and obj["status"]=="exited_zero","会话非正常收尾或身份不符")
    attempts = obj["attempts"]
    n = len(attempts)
    require(n in (1,2) and obj["active_attempt"]==n and len(list(run.glob("attempt-*")))==n,
            "尝试数量不符")
    prev = []
    for i,item in enumerate(attempts,1):
        folder = run/f"attempt-{i}"
        state,lines = check_attempt(folder,item,run,mode,i,known,commit=expected_commit,experiments=exps)
        require(item["status"]==("exited_zero" if i==n else "cold_drained"),"尝试顺序错误")
        require(not prev or prev[-1]["ended"]<=state["started"],"重开与前一进程重叠")
        prev.append(state)
    settings = profile(lines)
    table = timeline.analyze(lines,mode,strict=True)
    require(all(r["priority"] is not None and r.get("refresh") is not None for r in table["windows"]),
            "缺录制线程或刷新窗")
    require(table["summary"]["raised"]["windows"]>0,"无提权后的合格窗口")
    metrics.attach(lines,table,state["pid"],mode)
    if mip:
        mip_probe.check_windows(lines,table["windows"])
        table["variant"] = expected_commit
    pso = events.analyze(lines)
    require(not pso["issues"],"慢管线记录损坏")
    observation = any("NEXT_PSO " in s for s in lines)
    require(observation==(mode=="pso"),"PSO 观测模式不符")
    if observation:
        import prepare
        observed = prepare.analyze(lines,state["pid"],pso)
        collected = collect_prior_risks(before_utc=obj["started"],exclude_run=run.name)
        table["pso_observation"] = observed
        table["prior_risks"] = collected["summary"]
        table["screening"] = prepare.scenario(observed,collected["prior"])
    warnings = []
    csv_path = folder/f"cpu-{state['pid']}.csv"
    process = None
    if state.get("sampler_exit")!=0:
        warnings.append("进程采样不完整，进程占用只供参考")
    try:
        require(state.get("sampler_sha")==sha(csv_path),"采样文件哈希不符")
        with csv_path.open("r",encoding="utf-8-sig",newline="") as f:
            samples = list(csv.DictReader(f))
        if samples:
            aligned = timeline.align_cpu(table["windows"],samples)
            process = dict(samples=len(samples),private_peak_b=max(int(s["private_b"]) for s in samples))
            for r,s in zip(table["windows"],aligned):
                r["process"] = s
        else:
            warnings.append("无可用 CPU 采样")
    except (OSError,KeyError,ValueError,TypeError):
        warnings.append("CPU 采样文件缺失或不可用")
    counts = {}
    for r in table["windows"]:
        for tr in r["transitions"]:
            if tr.get("target")==tr.get("actual")==2 and "tid" in tr:
                counts[tr["tid"]] = counts.get(tr["tid"],0)+1
        # The line at which a slow build is logged is an end-of-build marker.
        # Also preserve waits and driver callbacks reported in adjacent windows.
        r["events"] = [idx for idx,e in enumerate(pso["events"])
                       if any(r["start_line"]<=line<=r["end_line"] for line in
                              [e["line"],e.get("build_line") or 0,*(a["line"] for a in e["waits"]+e["drivers"])])]
    if not counts:
        warnings.append("提权请求有效，未见线程实际变更记录。不能确认线程实际优先级。")
    if mode=="upload":
        for k in sorted(metrics.COSTS):
            missing=sum(r["costs"][k]["lost"] for r in table["windows"])
            if missing:
                warnings.append(f"UPLOAD {k} 有 {missing} 次并发采样未记录，仅保留观测值。")
    if table["bounds_total"] and any(pair[0] for k,pair in table["bounds_total"].items() if k!="rt_fallback"):
        warnings.append("CARD 观察到边界条件，核对相邻窗口与原始命令。不可作为稳定性通过。")
    scenario_meta = {}
    scenario_path = run / "scenario.json"
    if scenario_path.is_file():
        loaded_scenario = read(scenario_path)
        require(isinstance(loaded_scenario, dict), "scenario.json 格式无效")
        scenario_meta.update(loaded_scenario)
    if scenario:
        require(isinstance(scenario, dict), "scenario 参数格式无效")
        scenario_meta.update(scenario)
    audit = baseline.inspect_log(
        lines,
        pso=pso,
        run_meta=dict(pair=known["next"], seed=known["seed"]),
        scenario=scenario_meta or None,
    )
    table.update(raised_threads=sorted(counts),run=run.name,commit=expected_commit,pair=known["next"],seed=known["seed"],
                 experiments=list(exps),
                 pid=state["pid"],attempts=attempts,info=state["faults"],settings=settings,
                 archived=state["archive"],result_sha=result_sha,started=obj["started"],ended=obj["ended"],
                 archived_migration=archived_meta,pso=pso,process=process,warnings=warnings,
                 identity=audit["identity"],cache_state=audit["cache_state"],world_load=audit["world_load"],
                 scenario=audit["scenario"],accepted=True)
    return table


def fragment(path,mode):
    lines = text_lines(path)
    result = dict(source=path.name,sha256=sha(path),accepted=False,faults=faults.historical(lines))
    for name,analyzer in (("timeline",lambda:timeline.analyze(lines,mode)),("pso",lambda:events.analyze(lines))):
        try:
            result[name]=analyzer()
        except (TypeError,ValueError,IndexError,KeyError) as e:
            result[name]={"error":str(e)}
    return result


def describe(t):
    st = t["interval_stats"]
    info = t["info"]
    menu=info["menu"][0]
    exps = t.get("experiments") or []
    exp_tag = f" · exp={','.join(exps)}" if exps else ""
    out = [f"# {t['commit']} · {t['mode']}{exp_tag} · PID {t['pid']}", "",
           f"最终进程菜单预热 {menu.get('wall_ms','—')} ms。看见 {len(t['raised_threads'])} 个线程实际转到目标优先级。",
           f"会话 {t['run']}，{len(t['attempts'])} 次进程尝试。归档和测量结构通过。", ""]
    if exps:
        out.extend(["启用的实验开关：" + ", ".join(exps), ""])
    out.extend([
           f"适配器 {info['adapter']}，驱动 {info['driver']}。成功 FSR 调度输入分布 {t['sizes']}。",
           "统计只覆盖完整报告窗的连续呈现间隔，末尾不足一窗不外推。入场首段为进入世界后的前 6 个完整统计窗（不要求连续或等价于 6 秒）。光栅负载按绘制次数分组，地理位置需人工核对。",
           "帧时分位数按最接近的有序样本取值。Low 用最慢样本数向上取整后的均时换算。", "",
           "|范围|间隔|FPS|P50 / P95 / P99 ms|1% / 0.1% Low|最长 ms|>33.33 / 50 / 100 / 500 / 1000 ms|>33.33% / 连续慢帧(>=2段/最长)|",
           "|---|---:|---:|---|---|---:|---|---|"])
    for k,title in [("all_complete","完整窗含菜单"),("entry_initial","入场首段"),("world","世界 ≥3000"),("raised","已提权合格"),("heavy","提权 ≥10000")]:
        s=st.get(k)
        if s:
            pct = (s.get("over_pct") or {}).get("33.33")
            cs = ((s.get("consecutive_slow") or {}).get("33.33") or {})
            pct_str = f"{pct:.2f}%" if isinstance(pct, (int, float)) else "—"
            if isinstance(cs, dict) and cs.get("streaks_ge2") is not None and cs.get("max_streak") is not None:
                cs_str = f"{cs['streaks_ge2']} / {cs['max_streak']}"
            else:
                cs_str = "—"
            out.append(f"|{title}|{s['samples']}|{s['fps']:.2f}|{s['p50_ms']:.2f} / {s['p95_ms']:.2f} / {s['p99_ms']:.2f}|"
                       f"{s['low1_fps']:.2f} / {s['low01_fps']:.2f}|{s['max_ms']:.2f}|{' / '.join(map(str,s['over_ms'].values()))}|{pct_str} / {cs_str}|")
        else:
            out.append(f"|{title}|0|—|—|—|—|—|—|")
    out += ["","## 时间线（UTC+8）","",
            "行号对应当前尝试 sessions 下归档。数字均为毫秒，同窗和相邻事件只能帮助定位。COPY 等待标记不代表整段都在等复制。空项表示未观测。",
            "","|结束|归档行|绘制/帧|最长|上传|图形 / 未发 / 已发未开始 / COPY 相关|堆命令/帧|直接 / 间接丢弃|回退 / 全遮罩|PSO 事件行|",
            "|---|---:|---:|---:|---:|---|---:|---|---|---|"]
    for w in t["windows"]:
        when = (timeline.fr.timestamp(w["utc"])+dt.timedelta(hours=8)).strftime("%H:%M:%S")
        gpu = w.get("gpu")
        q = gpu["queues"][0] if gpu else {}
        g = " / ".join(str(q.get(k) if q.get(k) is not None else "—") for k in ("ms","unsent_ms","queued_ms","copy_wait_ms"))
        cpu = w["cpu"]
        f = w.get("first_use",{})
        h = w["copy_exact"]["totals"]["heap"]/w["report_frames"]
        hits = ", ".join(str(t["pso"]["events"][i]["line"]) for i in w["events"])
        out.append(f"|{when}|{w['line']}|{w['draws']}|{w['worst']}|{w['submit']['uploads_ms']}|{g}|{h:.1f}|"
                   f"{cpu['dropped_total']} / {cpu['indirect_total']}|{f.get('quad_fallback','—')} / {f.get('zero_mask','—')}|{hits}|")
    out += ["","## 慢管线事件","",
            "表内为记录到的慢事件，各条等待不可相加。整趟可见等待并集为 "+str(t["pso"]["wait_union_ms"])+" ms。","",
            "|行|键|观测代次|队列→构建|缓存驱动|无缓存驱动|等待并集|","|---:|---|---:|---:|---:|---:|---:|"]
    for e in t["pso"]["events"]:
        out.append("|"+"|".join(str(e.get(k) if e.get(k) is not None else "—") for k in
                                ("line","pso","generation","queue_to_make_ms","cached_driver_ms","uncached_driver_ms","wait_union_ms"))+"|")
    complete = [w for w in t["windows"] if w["valid"] and w["is_3d"]]
    completions = [s for w in complete for s in w["copy_exact"]["completions"]]
    out += ["","## 新增堆写与观测范围",""]
    if completions:
        out.append(f"世界段记录了 {len(completions)} 个秒级样本，完成通知排入 "
                   f"{sum(s['ranges'] for s in completions)} 段、{sum(s['bytes'] for s in completions):,} 字节。"
                   "这些是裁剪后的排队范围，可能在后续合并。非 CARD 模式仅打印有新增工作的秒。")
    else:
        out.append("未观察到堆写完成计数。没有据此推断耗时。")
    if t["mode"]=="upload":
        out += ["","各线程计时可能重叠。几何等待按调用计数，非 GPU 实际等待时长。",
                "","|工作|观测次数|累计 ms|单次最大 ms|未采到|","|---|---:|---:|---:|---:|"]
        for k in sorted(metrics.COSTS):
            rows=[w["costs"][k] for w in complete]
            out.append(f"|{k}|{sum(x['calls'] for x in rows)}|{sum(x['ns'] for x in rows)/1e6:.3f}|"
                       f"{max(x['peak_ns'] for x in rows)/1e6:.3f}|{sum(x['lost'] for x in rows)}|")
        mip_rows = [w["mip_probe"] for w in complete if "mip_probe" in w]
        if mip_rows:
            total = {k:sum(r[k] for r in mip_rows) for k in metrics.MIP_KEYS if k!="unique_max"}
            unique_max = max(r["unique_max"] for r in mip_rows)
            out.extend(["", "### MIP 批次探针", "",
                        f"完整世界窗 {len(mip_rows)}/{len(complete)}，"
                        f"不同纹理 ≥96 的非空批次 {total['ge96']:,}/{total['batches']:,}，"
                        f"单批最大 {unique_max:,}。"
                        f"达门槛后的查找 {total['eligible_lookups']:,}/{total['lookups']:,}，"
                        f"比较 {total['eligible_comparisons']:,}/{total['comparisons']:,}。"
                        f"屏障调用 {total['barrier_calls']:,} 次，转换 {total['transitions']:,} 条。"])
            for k,label in (("lookup","查找"),("eligible","达门槛后的查找"),("barrier","屏障 CPU 调用")):
                n = total[k+"_samples"]
                mean = f"平均 {total[k+'_ns']/n:.0f} ns" if n else "未采到"
                out.append(f"- {label}：{n:,} 个样本，{mean}。")
            out.append("仅为抽样耗时；达门槛后的样本包含在查找总计中，不能相加，也不是 GPU 耗时。")
        else:
            out.extend(["", "MIP 批次探针：完整世界窗无采集数据。"])
        split=t["summary"]["world"]["upload"]
        out.extend(["","六阶段每帧加权耗时为 "+"，".join(f"{k} {split[k]:.3f} ms" for k in timeline.cpu5.STAGES)+"。"])
    if t["mode"]=="cache":
        out += ["", "CACHE 按线程累计，锁计时包括时钟调用。slot 63 是溢出合并项。","",
                "|槽 / 线程|命中|未命中|track 读锁 ns|shadow 读锁 ns|", "|---|---:|---:|---:|---:|"]
        for c in t["summary"]["world"]["cache"]:
            out.append(f"|{c['slot']} / {c['tid']}|{c['hits']}|{c['misses']}|{c['mean_read_ns']}|{c['mean_shadow_ns']}|")
    if t.get("bounds_total"):
        shape=t["summary"]["world"]["copy"]["per_frame"].get("heap_shape")
        if shape:
            out.append(f"合并前每帧约 {shape['ranges']:.1f} 个范围，其中目标与上传源都相邻 {shape['both_touch']:.1f}，"
                       f"重叠 {shape['overlap']:.1f}。覆盖 {shape['observed_frames']} 帧。")
        cover=t["coverage"]["queues"][0]
        out.append(f"图形队列检查 {cover['landed']} 个完成列表，有效 {cover['valid']} 个。另有主动排除 {cover['discarded']} 个，不进入有效率分母。")
        out += ["","## CARD 观察到的边界条件","","累计触发次数与检查次数。rt_fallback 仅表示更新转为完整构建。"] + [
            f"- {key}　{a}/{b}" for key,(a,b) in t["bounds_total"].items()]
    if t.get("pso_observation"):
        obs=t["pso_observation"]
        scr=t["screening"]
        bd=obs.get("breakdown",{})
        lc=obs.get("lifecycle",{})
        out += ["","## PSO 分母与实验约束","",
                (f"总登记 {bd.get('total_registered',obs['keys'])} 个键（eligible {len(obs['eligible'])}），"
                 f"已绘历史 {bd.get('drawn_history',0)}（有历史但仍等待 {bd.get('drawn_history_waited',0)}，"
                 f"并集 {bd.get('drawn_history_wait_union_us',0)} us），"
                 f"自然就绪 {bd.get('naturally_ready',0)}，缓存命中但仍慢 {bd.get('cached_but_slow',0)}，"
                 f"新键 {bd.get('new_keys',0)}，合格未用 {bd.get('eligible_unused',0)}，"
                 f"提前量不足 {bd.get('insufficient_lead',0)}，未知数 {bd.get('unknown',0)}。"),
                (f"生命周期：磁盘跳过 {lc.get('disk_skip',0)}，清单跳过 {lc.get('manifest_skip',0)}，"
                 f"释放 {lc.get('released',0)}（无驱动 {lc.get('released_without_driver',0)} / 有驱动 {lc.get('released_after_driver',0)}），"
                 f"首队列 {lc.get('first_queue',0)}，重入队 {lc.get('requeued_generations',0)}，"
                 f"驱动调用 {lc.get('driver_calls_total',0)} 次，发布 {lc.get('published',0)}，失败 {lc.get('failed',0)}，"
                 f"跨代复用 {lc.get('cross_gen_reused',0)}。"),
                f"系统采样提交峰值 {obs['peak_commit_b']} B，进程私有提交峰值 {obs['peak_private_b']} B。",
                (f"估算状态 {scr['status']}，先验交集 {scr.get('prior_intersection',0)}，"
                 f"单项超总预算拒绝 {len(scr.get('rejected_over_budget',[]))}。实际预建未启用。"),
                *obs["limitations"]]
    if t.get("cache_state"):
        cs = t["cache_state"]
        vsh = cs.get("vsh1_shader_cache") or {}
        blobs = cs.get("pso_blob_cache") or {}
        wm = cs.get("warm_manifest") or {}
        inp = cs.get("in_play_pipelines") or {}
        wl = t.get("world_load") or {}
        fmt = lambda v: "缺失" if v is None else str(v)
        out += ["", "## 缓存与世界加载状态", "",
                f"- 缓存阶段：{fmt(cs.get('cache_phase'))}（manifest_state={fmt(cs.get('manifest_state', wm.get('status')))}，evidence_complete={fmt(cs.get('evidence_complete'))}）",
                f"- VSH1 翻译缓存：hits={fmt(vsh.get('hits'))}，misses={fmt(vsh.get('misses'))}",
                f"- PSO Blob：loaded_with_blob={fmt(blobs.get('loaded_with_blob'))}，skipped_with_blob={fmt(blobs.get('skipped_with_blob'))}，created_without_blob={fmt(blobs.get('created_without_blob'))}",
                f"- Warm Manifest：status={fmt(wm.get('status'))}，entries={fmt(wm.get('entries'))}，manifest_skipped={fmt(wm.get('manifest_skipped'))}",
                f"- 运行中慢管线：slow_events={fmt(inp.get('slow_events'))}，budget_miss={fmt(inp.get('budget_miss'))}，wait_union_ms={fmt(inp.get('wait_union_ms'))}",
                f"- 世界加载：world_load_marked={fmt(wl.get('world_load_marked'))}，world_load_kept={fmt(wl.get('world_load_kept'))}，commit_checks={fmt(wl.get('world_load_commit_checks'))}，commit_check_us={fmt(wl.get('world_load_commit_check_us'))}，cap_skips={fmt(wl.get('world_load_cap_skips'))}"]
    out.extend(["",*t["warnings"],"","原始间隔、每分钟超时率、CPU 采样、探针明细与未知值见 report.json。单趟不能判断增益。"])
    return "\n".join(out)+"\n"


def rejected(run,error):
    detail = dict(accepted=False,run=run.name,error=str(error),attempts=[])
    for f in sorted(run.glob("attempt-*")):
        try:
            s = read(f/"state.json")
        except (ValueError,OSError):
            s = {}
        streams = {}
        for name in ("stdout.log","stderr.log"):
            p=f/name
            if p.is_file():
                streams[name] = faults.historical(text_lines(p))
        part = dict(attempt=f.name,state=s.get("state"),exit=s.get("exit"),
                    pid=s.get("pid"),raw=streams,faults=s.get("faults"))
        mode=s.get("trial")
        if mode in session.TRIALS and (f/"stderr.log").is_file():
            part["exploratory_only"] = fragment(f/"stderr.log",mode)
        detail["attempts"].append(part)
    return detail


def save(run):
    try:
        t=validate(run)
        md=describe(t)
    except (ValueError,KeyError,TypeError,OSError,IndexError,OverflowError) as e:
        t=rejected(run,e)
        md="# 未通过归档或测量验收\n\n"+str(e)+"\n\n保留原始流、状态和异常证据。禁止纳入性能对照。\n"
    session.write_json(run/"report.json",t)
    (run/"report.md").write_text(md,"utf-8")
    print(md.split("## 时间线")[0],run/"report.md")
    return 0 if t["accepted"] else 2


def latest():
    runs = [p for p in slot.local(HOME/"runs").glob("*") if slot.local(p).is_dir()]
    require(runs,"尚无 Next 会话")
    with slot.exclusive():
        run = max(runs,key=lambda p:p.name)
        if "-visual-" in run.name:
            import visual_report
            return visual_report.save(run)
        return save(run)


if __name__=="__main__":
    a=argparse.ArgumentParser(allow_abbrev=False)
    g=a.add_mutually_exclusive_group(required=True)
    g.add_argument("--fragment",type=Path)
    g.add_argument("--run",type=Path)
    a.add_argument("--mode",choices=session.TRIALS,default="control")
    opt=a.parse_args()
    data = fragment(opt.fragment,opt.mode) if opt.fragment else validate(opt.run)
    print(json.dumps(data,ensure_ascii=False,allow_nan=False,indent=2))
