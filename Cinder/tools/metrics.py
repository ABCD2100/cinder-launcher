"""Validate Next's ordered intervals and exact one-second counters against the meter."""
import json
import re
from collections import Counter
from slot import require

COSTS = {"tight","texture","slab_lock","slab_make","heap_drain","completed","tile_update"}
CLASSES = ["heap","object","taken","pieces"]
ENTRY_INITIAL_WINDOWS = 6


def stats(samples):
    if not samples:
        return None
    t = sorted(samples)
    n = len(t)
    elapsed = sum(t)
    require(elapsed>0,"无有效的呈现间隔")
    def low(divisor):
        count = (n+divisor-1)//divisor
        return round(1e6*count/sum(t[-count:]),3)
    pct = {f"p{p}_ms":t[((n-1)*p+50)//100]/1000 for p in (50,95,99)}
    thresholds = (33.33,50,100,500,1000)
    over = {str(ms):sum(x>round(ms*1000) for x in t) for ms in thresholds}
    return dict(samples=n, seconds=elapsed/1e6, fps=round(n*1e6/elapsed,3), **pct,
                low1_fps=low(100),low01_fps=low(1000),max_ms=t[-1]/1000,
                over_ms=over,over_pct={k:round(100*v/n,3) for k,v in over.items()},
                per_minute={k:round(v*60e6/elapsed,3) for k,v in over.items()})


def slow_streaks(indexed_windows, threshold_ms=33.33):
    threshold_us = round(threshold_ms * 1000)
    prev_idx = None
    cur_streak = 0
    streaks_ge2 = 0
    max_streak = 0
    frames_in_streaks_ge2 = 0
    total_over = 0

    def flush():
        nonlocal cur_streak, streaks_ge2, max_streak, frames_in_streaks_ge2
        if cur_streak > max_streak:
            max_streak = cur_streak
        if cur_streak >= 2:
            streaks_ge2 += 1
            frames_in_streaks_ge2 += cur_streak
        cur_streak = 0

    for idx, intervals_us in indexed_windows:
        if not intervals_us:
            flush()
            prev_idx = None
            continue
        if prev_idx is not None and idx != prev_idx + 1:
            flush()
        for x in intervals_us:
            if x > threshold_us:
                total_over += 1
                cur_streak += 1
            else:
                flush()
        prev_idx = idx
    flush()
    return dict(
        threshold_ms=threshold_ms,
        streaks_ge2=streaks_ge2,
        max_streak=max_streak,
        frames_in_streaks_ge2=frames_in_streaks_ge2,
        total_over=total_over,
    )


def number(v):
    require(type(v) is int and 0<=v<2**64, "负数或溢出的计数")
    return v


def fields(line,keys):
    pairs = re.findall(r"\b(\w+)=(\d+)(?=\s|$)",line)
    require(sorted(k for k,v in pairs)==sorted(keys.split()),f"计数字段错误 {keys}")
    return {k:number(int(v)) for k,v in pairs}


def seconds(lines, start, end, frames):
    samples, completions = [], []
    for line in range(start,end):
        s = lines[line-1]
        if "next heap completions " in s:
            completions.append(dict(line=line, **fields(s.split("next heap completions ")[1],
                                                       "frames ranges bytes all_held_us all_refused_b")))
        if "next copy:" not in s:
            continue
        m = re.search(r"next copy: frames=(\d+) values=(\[.*\]) lists=(\d+) signals=(\d+) waits=(\d+) unreached=(\d+)$",s)
        require(m,f"复制行格式错误 L{line}")
        values = json.loads(m[2])
        require(isinstance(values,list) and len(values)==4 and all(isinstance(x,list) and len(x)==2 for x in values),
                "复制类别不完整")
        row = dict(zip(("frames","lists","signals","waits","unreached"), map(int,[m[1],m[3],m[4],m[5],m[6]])))
        for v in row.values():
            number(v)
        require(row["frames"] and row["unreached"]<=row["waits"],"复制等待数或采样帧数无效")
        for k,(count,b) in zip(CLASSES,values):
            row[k] = number(count)
            row[k+"_b"] = number(b)
        samples.append(dict(line=line, **row))
    require(samples and sum(s["frames"] for s in samples)==frames,"秒级复制汇总与呈现窗帧数不符")
    sums = {k:sum(s[k] for s in samples) for k in samples[0] if k!="line"}
    return dict(samples=samples,totals=sums,completions=completions)


def sample(lines,r,pid):
    rows = [(n,lines[n-1]) for n in range(r["start_line"],r["end_line"]) if "next sample:" in lines[n-1]]
    require(len(rows)==1, f"原始间隔缺失或重复 L{r['line']}")
    n,line = rows[0]
    m = re.search(r"next sample: pid=(\d+) end_us=(\d+) count=(\d+) sizes=\[([0-9x:,]*)\] overflow=(\d+) "
                  r"resets=(\d+) no_reactive=(\d+) no_transparency=(\d+) intervals_us=(\[.*\])$",line)
    require(m and int(m[1])==pid and int(m[3])==r["frames"], f"采样格式、进程或数量错误 L{n}")
    times = json.loads(m[9])
    require(isinstance(times,list) and len(times)==r["frames"] and
            all(type(t) is int and 0<=t<2**32-1 for t in times),f"间隔越界或缺项 L{n}")
    sizes = {}
    for pair in m[4].split(",") if m[4] else []:
        k,v = pair.split(":")
        require(k not in sizes and re.fullmatch(r"[1-9]\d*x[1-9]\d*",k) and int(v)>0,"FSR 分桶错误")
        sizes[k] = number(int(v))
    d = sum(sizes.values())
    require(not int(m[5]) and max(map(int,[m[6],m[7],m[8]]))<=d,"FSR 尺寸桶溢出或附加计数错误")
    st = stats(times)
    for a,b in (("p50_ms","p50"),("p95_ms","p95"),("p99_ms","p99"),("max_ms","worst")):
        require(abs(st[a]-r[b])<=.050001,f"逐帧与窗口统计不符 L{n} {a}")
    r["raw"] = dict(line=n,end_us=number(int(m[2])),sizes=sizes,resets=int(m[6]),no_reactive=int(m[7]),
                    no_transparency=int(m[8]),stats=st,intervals_us=times)
    r["copy_exact"] = seconds(lines,r["start_line"],r["end_line"],r["report_frames"])
    if r.get("copy"):
        old = r["copy"]["seconds"]
        exact = r["copy_exact"]["samples"]
        require(len(old)==len(exact),"CARD 秒级样本数不符")
        for a,b in zip(old,exact):
            require(a["frames"]==b["frames"] and a["copy_commands"]==sum(b[k] for k in CLASSES)
                    and a["copied_bytes"]==sum(b[k+"_b"] for k in CLASSES),"CARD 精确复制计数不符")
    return times



MIP_KEYS = ("frames batches unique_sum unique_max ge96 lookups comparisons "
            "eligible_lookups eligible_comparisons barrier_calls transitions "
            "lookup_samples lookup_ns eligible_samples eligible_ns barrier_samples barrier_ns").split()


def mip_counts(row, frames):
    parts = row.split()
    require(len(parts)==len(MIP_KEYS), "MIP 诊断字段不全")
    result = {}
    for part, key in zip(parts, MIP_KEYS):
        m = re.fullmatch(re.escape(key)+r"=([0-9]{1,20})",part)
        require(m, f"MIP 诊断字段错误 {key}")
        result[key] = number(int(m[1]))
    r = result
    require(r["frames"]==frames and r["ge96"]<=r["batches"]
            and r["unique_max"]<=r["unique_sum"]<=r["lookups"]
            and r["unique_sum"]<=r["batches"]*r["unique_max"]
            and r["ge96"]*96<=r["unique_sum"]
            and bool(r["ge96"])==(r["unique_max"]>=96)
            and r["eligible_lookups"]<=r["lookups"]
            and r["eligible_comparisons"]<=r["comparisons"]
            and (not r["eligible_lookups"] or r["ge96"])
            and r["barrier_calls"]<=r["transitions"]
            and r["eligible_samples"]<=min(r["lookup_samples"],r["eligible_lookups"])
            and r["lookup_samples"]<=r["lookups"]
            and r["eligible_ns"]<=r["lookup_ns"]
            and r["barrier_samples"]<=r["barrier_calls"]
            and all(r[k+"_samples"] or not r[k+"_ns"] for k in ("lookup","eligible","barrier"))
            and (r["batches"] or not any(v for k,v in r.items() if k!="frames")),
            "MIP 诊断错窗或计数不一致")
    return result


def costs(lines,r,stop,mode):
    kinds, geo, mip = {}, None, None
    for line in lines[r["line"]:stop-1]:
        if "next cost:" in line:
            k = re.search(r"\bkind=(\w+)\b",line)
            require(k and k[1] in COSTS and k[1] not in kinds,"上传细项名称错误或重复")
            row = fields(line.split("next cost:")[1],"frames calls ns peak_ns bytes lost")
            require(row["frames"]==r["report_frames"] and row["peak_ns"]<=row["ns"],"上传细项错窗")
            row["complete"] = row["lost"]==0
            kinds[k[1]] = row
        if "next geometry:" in line:
            require(geo is None,"几何计数重复")
            geo = fields(line.split("next geometry:")[1],
                         "frames buffers reserved_b held_b mapped maps_total unmaps_total copy_waits")
            require(geo["frames"]==r["report_frames"],"几何计数错窗")
        if "cpu5 mip:" in line:
            require(mip is None,"MIP 诊断重复")
            mip = mip_counts(line.split("cpu5 mip:",1)[1],r["report_frames"])
    if mode=="upload":
        require(kinds.keys()==COSTS and geo is not None,"缺少上传细项")
        r.update(costs=kinds,geometry=geo)
        if mip is not None:
            r["mip_probe"] = mip
    else:
        require(not kinds and geo is None and mip is None,"混入 UPLOAD")


BOUND_KEYS = "self_copy same_region empty_clear resolve arguments count rt_grant rt_span rt_fallback".split()


def boundaries(lines,r,stop,mode,prior):
    found=[s for s in lines[r["line"]:stop-1] if "next boundaries:" in s]
    require(len(found)==int(mode=="card"),"边界探针组数错误")
    if not found:
        return
    s=found[0].split("next boundaries: ")[1]
    pairs=re.findall(r"\b(\w+)=(\d+)/(\d+)(?=\s|$)",s)
    require(s.startswith(f"frames={r['report_frames']} ") and sorted(k for k,_,_ in pairs)==sorted(BOUND_KEYS),
            "边界探针组不完整")
    cur={}
    for k,a,b in pairs:
        a,b=number(int(a)),number(int(b))
        require(a<=b and a>=prior.get(k,(0,0))[0] and b>=prior.get(k,(0,0))[1],"边界累积量异常")
        cur[k]=[a,b]
    r["bounds_total"]=cur
    prior.update(cur)


def attach(lines,table,pid,mode):
    windows = table["windows"]
    require(sum("next sample:" in s for s in lines)==len(windows),"逐帧采样与窗口数不一致")
    names = ("all_complete","entry_initial","world","raised","heavy")
    buckets = {k:[] for k in names}
    bucket_windows = {k:[] for k in names}
    sizes = Counter()
    previous = -1
    prior = {}
    entry_count = 0
    for i,r in enumerate(windows):
        raw = sample(lines,r,pid)
        require(r["raw"]["end_us"]>previous,"单调时钟逆序")
        previous = r["raw"]["end_us"]
        stop = windows[i+1]["line"] if i+1<len(windows) else len(lines)+1
        costs(lines,r,stop,mode)
        boundaries(lines,r,stop,mode,prior)
        sizes.update(r["raw"]["sizes"])
        buckets["all_complete"].extend(raw)
        bucket_windows["all_complete"].append((i, raw))
        if r["in_world"] and entry_count < ENTRY_INITIAL_WINDOWS:
            entry_count += 1
            buckets["entry_initial"].extend(raw)
            bucket_windows["entry_initial"].append((i, raw))
        if r["is_3d"]:
            buckets["world"].extend(raw)
            bucket_windows["world"].append((i, raw))
            if r["raised"]:
                buckets["raised"].extend(raw)
                bucket_windows["raised"].append((i, raw))
                if r["draws"]>=10000:
                    buckets["heavy"].extend(raw)
                    bucket_windows["heavy"].append((i, raw))
    require(sizes,"无成功 FSR 调度证据")
    table["bounds_total"] = prior or None
    table["sizes"] = dict(sizes)
    interval_stats = {}
    for k,values in buckets.items():
        st = stats(values)
        if st is not None:
            st["consecutive_slow"] = {
                "33.33": slow_streaks(bucket_windows[k], 33.33),
                "50": slow_streaks(bucket_windows[k], 50),
            }
            if k == "entry_initial":
                first_idx = bucket_windows[k][0][0]
                last_idx = bucket_windows[k][-1][0]
                st["window_count"] = len(bucket_windows[k])
                st["window_indices"] = [idx for idx, _ in bucket_windows[k]]
                st["first_window_utc"] = windows[first_idx].get("utc")
                st["last_window_utc"] = windows[last_idx].get("utc")
                st["definition"] = "进入世界后的前6个完整统计窗（不要求连续或已提权）"
        interval_stats[k] = st
    table["interval_stats"] = interval_stats
