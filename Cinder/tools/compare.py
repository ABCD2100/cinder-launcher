"""Matched-load navigation for one CONTROL and one independently validated probe."""
from pathlib import Path
import argparse
import json

import sys
if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from slot import require
import baseline
import metrics
import report
import slot


def bucket(rows, low, high, *, all_windows=None):
    rows=[r for r in rows if r["valid"] and r["raised"] and low<=r["draws"]<high]
    if not rows:
        return None
    n=sum(r["frames"] for r in rows)
    def mean(fn):
        return sum(fn(r)*r["frames"] for r in rows)/n
    dist = metrics.stats([s for r in rows for s in r["raw"]["intervals_us"]])
    if all_windows is not None:
        pos_map = {id(w): idx for idx, w in enumerate(all_windows)}
        indexed = [(pos_map[id(r)], r["raw"]["intervals_us"]) for r in rows if id(r) in pos_map]
    else:
        indexed = [(idx * 2, r["raw"]["intervals_us"]) for idx, r in enumerate(rows)]
    res = dict(windows=len(rows),frames=n,lines=[r["line"] for r in rows],
               draws=mean(lambda r:r["draws"]),ms=mean(lambda r:r["ms"]),
               uploads_ms=mean(lambda r:r["submit"]["uploads_ms"]),
               direct=sum(r["cpu"]["dropped_total"] for r in rows),
               indirect=sum(r["cpu"]["indirect_total"] for r in rows),
               distribution=dist,
               over_33_33_pct=dist["over_pct"]["33.33"] if dist else None,
               consecutive_slow=metrics.slow_streaks(indexed, 33.33))
    if all(isinstance(r.get("gpu"),dict) and r["gpu"].get("queues") for r in rows):
        gpu_metrics={}
        for k in ("ms","gap_ms","unsent_ms","queued_ms","copy_wait_ms"):
            vals=[r["gpu"]["queues"][0].get(k) for r in rows]
            if all(v is not None for v in vals):
                gpu_metrics[k]=sum(v*r["frames"] for v,r in zip(vals,rows))/n
        if gpu_metrics:
            res["gpu"]=gpu_metrics
    return res


def _check_pair(a,b,known=None):
    if a["pair"]==b["pair"]:
        return None
    if known is None:
        known = slot.manifest()
    pa, pb = a.get("pair"), b.get("pair")
    require(isinstance(pa,dict) and isinstance(pb,dict)
            and isinstance(pa.get("runtime"),str) and pa["runtime"]
            and isinstance(pa.get("build"),str) and pa["build"]
            and isinstance(pb.get("runtime"),str) and pb["runtime"]
            and isinstance(pb.get("build"),str) and pb["build"]
            and pa["runtime"]==pb["runtime"],"不可比字段 pair")
    archived = known.get("archived") or {}
    migrated = [x for x in (a, b) if x["run"] in archived and archived[x["run"]].get("migrated_to") is not None]
    require(len(migrated) == 1,"不可比字段 pair")
    arch = migrated[0]
    other = b if arch is a else a
    entry = archived[arch["run"]]
    mig = entry.get("migrated_to")
    require(isinstance(mig,dict) and mig.get("runtime")==entry["pair"]["runtime"]
            and isinstance(mig.get("build"),str) and mig["build"]
            and mig["build"]!=entry["pair"]["build"]
            and isinstance(mig.get("reason"),str) and mig["reason"],"不可比字段 pair")
    expected_meta = dict(run=arch["run"],result_sha=entry["result_sha"],
                         pair=entry["pair"],migrated_to=mig)
    require(arch.get("result_sha")==entry["result_sha"]
            and arch.get("archived_migration")==expected_meta,"不可比字段 pair")
    require(arch["pair"]==entry["pair"]
            and other["pair"]=={"runtime":mig["runtime"],"build":mig["build"]},"不可比字段 pair")
    if other["run"] in archived:
        other_entry = archived[other["run"]]
        require(other.get("result_sha")==other_entry["result_sha"]
                and other["pair"]==other_entry["pair"],"不可比字段 pair")
    return dict(
        kind="archived_build_metadata_migration",
        archived_run=arch["run"],
        result_sha=entry["result_sha"],
        runtime=entry["pair"]["runtime"],
        archived_build=entry["pair"]["build"],
        target_build=mig["build"],
        reason=mig["reason"],
    )


def _phase_compare(a, b):
    phases = {}
    a_stats = a.get("interval_stats") or {}
    b_stats = b.get("interval_stats") or {}
    for phase in ("entry_initial", "world", "raised", "heavy"):
        sa = a_stats.get(phase)
        sb = b_stats.get(phase)
        if not sa or not sb:
            phases[phase] = None
            continue
        phases[phase] = dict(
            control=sa,
            probe=sb,
            delta_fps=round(sb["fps"] - sa["fps"], 3),
            delta_p95_ms=round(sb["p95_ms"] - sa["p95_ms"], 3),
            delta_p99_ms=round(sb["p99_ms"] - sa["p99_ms"], 3),
            delta_low1_fps=round(sb["low1_fps"] - sa["low1_fps"], 3),
        )
    return phases


def compare(a,b,*,known=None,kind="auto"):
    require(kind in ("auto","aa","build_ab"),"无效对照类型")
    require(a["accepted"] and b["accepted"] and a["run"]!=b["run"],"拒绝片段或重复样本")
    a_exps = tuple(a.get("experiments") or ())
    b_exps = tuple(b.get("experiments") or ())
    if kind == "auto":
        if a_exps == b_exps:
            require(a["mode"]=="control" and b["mode"] in ("card","cache","upload","pso"), "首项必须是 CONTROL，次项必须是独立探针")
            comparison_kind = "probe_overhead"
        else:
            require(a_exps==() and bool(b_exps) and a["mode"]==b["mode"] and a["mode"] in ("control","card"),
                    "实验 A/B 对照要求基线无实验开关、次项启用实验且二者同为 control 或同为 card")
            comparison_kind = "experiment_ab"
        for k in ("commit","settings","seed"):
            require(a[k]==b[k],"不可比字段 "+k)
        pair_exception = _check_pair(a,b,known=known)
        scen_check = None
        size_warning = None
    else:
        require(a_exps == b_exps and a["mode"] == b["mode"], "对照组实验开关或模式不一致")
        for k in ("settings","seed"):
            require(a[k]==b[k],"不可比字段 "+k)
        ev_a = baseline.validate_strict_evidence(a, label="A")
        ev_b = baseline.validate_strict_evidence(b, label="B")
        require(ev_a["env"] == ev_b["env"], "生效环境变量不一致")
        require(ev_a["cache_phase"] == ev_b["cache_phase"], "缓存阶段不一致（禁止热跑对比冷跑/重建）")
        require(ev_a["has_heavy_compile"] == ev_b["has_heavy_compile"], "实际编译证据冲突，禁止跨阶段对照")
        scen_check = baseline.validate_scenario_pair(a.get("scenario"), b.get("scenario"))
        if kind == "aa":
            require(a["commit"] == b["commit"], "不可比字段 commit")
            require(ev_a["exe_sha256"] == ev_b["exe_sha256"], "A/A 对照要求相同 EXE")
            pair_exception = _check_pair(a,b,known=known)
            comparison_kind = "aa_repeat"
        else:
            has_build_diff = (
                a["commit"] != b["commit"]
                or (a.get("pair") or {}).get("runtime") != (b.get("pair") or {}).get("runtime")
                or (a.get("pair") or {}).get("build") != (b.get("pair") or {}).get("build")
            )
            require(has_build_diff, "build_ab 对照要求至少存在 commit、runtime 或 build 差异（同版本请使用 --kind aa）")
            pair_exception = None
            comparison_kind = "build_ab"

    for k in ("adapter","driver"):
        require(a["info"][k] and a["info"][k]==b["info"][k],"适配器或驱动不明或不一致")
    require(a["sizes"] and a["sizes"].keys()==b["sizes"].keys(),"实际 FSR 尺寸不同")
    if kind != "auto":
        size_warning = baseline.size_distribution_drift(a["sizes"], b["sizes"])
    by_load={}
    for lo,hi in [(3000,8000),(8000,10000),(10000,float("inf"))]:
        control,trial=[bucket(t["windows"],lo,hi,all_windows=t["windows"]) for t in (a,b)]
        gap=None
        unsent_delta=None
        if control and trial:
            gap=trial["ms"]-control["ms"]
            if "gpu" in control and "gpu" in trial and "unsent_ms" in control["gpu"] and "unsent_ms" in trial["gpu"]:
                unsent_delta=trial["gpu"]["unsent_ms"]-control["gpu"]["unsent_ms"]
        by_load[str(lo)]=dict(control=control,probe=trial,observed_delta_ms=gap,unsent_delta_ms=unsent_delta)
    require(any(v["observed_delta_ms"] is not None for v in by_load.values()),"不存在重叠负载档")
    result = dict(control=a["run"],probe=b["run"],mode=b["mode"],
                  comparison_kind=comparison_kind,
                  experiments=dict(control=list(a_exps),probe=list(b_exps)),
                  pairs=dict(control=a["pair"],probe=b["pair"]),
                  pair_exception=pair_exception,
                  by_draws_lower_bound=by_load,
                  attempts=[len(a["attempts"]),len(b["attempts"])],sizes=[a["sizes"],b["sizes"]],
                  warning="同档窗口均时差只供探针开销或同版本实验 A/B 筛查。路线、天气、热度、驱动预热、重开与尺寸分布需要另核。不得跨趟逐帧相减。")
    if kind != "auto":
        result["identity_diff"] = dict(
            commit=dict(control=a["commit"], probe=b["commit"], changed=a["commit"] != b["commit"]),
            runtime=dict(
                control=(a.get("pair") or {}).get("runtime"),
                probe=(b.get("pair") or {}).get("runtime"),
                changed=(a.get("pair") or {}).get("runtime") != (b.get("pair") or {}).get("runtime"),
            ),
            build=dict(
                control=(a.get("pair") or {}).get("build"),
                probe=(b.get("pair") or {}).get("build"),
                changed=(a.get("pair") or {}).get("build") != (b.get("pair") or {}).get("build"),
            ),
        )
        result["cache_states"] = dict(control=a.get("cache_state"), probe=b.get("cache_state"))
        result["world_load"] = dict(control=a.get("world_load"), probe=b.get("world_load"))
        result["phases"] = _phase_compare(a, b)
        result["scenario"] = scen_check
        result["scenario_verified"] = scen_check["verified"]
        result["size_distribution_warning"] = size_warning
        result["warning"] = "单对 A/A 或 A/B 对照只供初步筛查。正式结论需先做同版本 A/A 估计波动，再交替跑 A/B 与 B/A 每组至少 3 次样本，并核对路线、天气与存档一致。"
    return result


if __name__=="__main__":
    parser=argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("control",type=Path)
    parser.add_argument("probe",type=Path)
    parser.add_argument("--kind",choices=("auto","aa","build_ab"),default="auto")
    args=parser.parse_args()
    print(json.dumps(compare(report.validate(args.control),report.validate(args.probe),kind=args.kind),ensure_ascii=False,
                     indent=2,allow_nan=False))
