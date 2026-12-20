"""Stage 0 baseline, identity, cache state, and multi-run comparability audit."""
import argparse
import datetime as dt
import json
from pathlib import Path
import re
import statistics
import sys

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import events
import faults
import metrics
import timeline
from slot import require

SCENARIO_MATCH_KEYS = ("save", "route", "weather", "capture_window")
SCENARIO_KEYS = ("source_diff", *SCENARIO_MATCH_KEYS)
_UTC_RE = re.compile(r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,6})?Z)(?=\s|$)")
_KV_RE = re.compile(r"\b([a-z_]+)=([^\s]+)")
_SUMMARY_PHASES = ("entry_initial", "world", "raised", "heavy")
_DRIVING_PHASES = ("world", "raised", "heavy")
_CORE_DRIVING_METRICS = ("fps", "p95_ms", "p99_ms", "low1_fps", "over_33_33_pct", "streaks_ge2", "max_streak")
_ALL_PHASE_METRICS = ("fps", "p95_ms", "p99_ms", "low1_fps", "max_ms", "over_33_33_pct", "streaks_ge2", "max_streak")
_LOAD_BUCKET_BOUNDS = ((3000, 8000), (8000, 10000), (10000, float("inf")))
_LOAD_BUCKET_METRICS = ("ms", "p95_ms", "p99_ms", "low1_fps", "over_33_33_pct", "streaks_ge2", "max_streak")
_WORLD_LOAD_METRICS = (
    "hold_to_world_ms",
    "render_phases_ms",
    "world_load_marked",
    "world_load_kept",
    "world_load_commit_checks",
    "world_load_commit_check_us",
    "world_load_cap_skips",
)
_WORLD_LOAD_PERF_METRICS = ("hold_to_world_ms", "render_phases_ms")
_HIGHER_BETTER = {"fps", "low1_fps"}
_LOWER_BETTER = {
    "ms",
    "p95_ms",
    "p99_ms",
    "max_ms",
    "over_33_33_pct",
    "streaks_ge2",
    "max_streak",
    "hold_to_world_ms",
    "render_phases_ms",
    "world_load_commit_checks",
    "world_load_commit_check_us",
}


def _utc_prefix(line):
    m = _UTC_RE.match(line)
    return m[1] if m else None


def _parse_utc_iso(ts):
    if not isinstance(ts, str) or not ts:
        raise ValueError("无效 UTC 时间")
    norm = ts[:-1] + "+00:00" if ts.endswith("Z") else ts
    return dt.datetime.fromisoformat(norm)


def _parse_kv(line):
    return dict(_KV_RE.findall(line))


def _as_int(mapping, key):
    raw = mapping.get(key)
    if raw is None or not re.fullmatch(r"\d+", raw):
        return None
    return int(raw)


def _as_float(mapping, key):
    raw = mapping.get(key)
    if raw is None or not re.fullmatch(r"\d+(?:\.\d+)?", raw):
        return None
    return float(raw)


def _is_num(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def _clean_opt_str(v):
    if v is None:
        return None
    if isinstance(v, str):
        s = v.strip()
        return s if s else None
    require(False, f"场景字段必须为字符串: {v!r}")


def _parse_warm_manifest(cleaned):
    info = dict(status="missing", entries=None, mode=None, load_ms=None, manifest_skipped=None)
    for line in cleaned:
        if "pipeline warm manifest:" not in line:
            continue
        if "saved for the next start" in line or "pipeline warm manifest: written" in line:
            continue
        kv = _parse_kv(line)
        if "loaded, pipelines with a blob on disk are passed over undescribed" in line:
            info.update(
                status="loaded",
                entries=_as_int(kv, "entries"),
                mode=kv.get("mode"),
                load_ms=_as_int(kv, "ms"),
            )
        elif "made under another build, driver or another setting a pipeline depends on; not used, written anew" in line:
            info.update(
                status="stale_rebuilt",
                entries=0,
                mode=kv.get("mode"),
                load_ms=_as_int(kv, "ms"),
            )
        elif "pipeline warm manifest: off" in line:
            info.update(status="off", entries=None, mode=None, load_ms=None)
        elif "pipeline warm manifest: not read, written anew" in line:
            info.update(status="unreadable", entries=0, mode=kv.get("mode"), load_ms=None)
        elif "pipeline warm manifest: no entries" in line:
            info.update(
                status="empty",
                entries=0,
                mode=kv.get("mode"),
                load_ms=_as_int(kv, "ms"),
            )
    return info


def _compile_evidence(warm_manifest, pso_blob_cache, vsh1):
    created_wo = pso_blob_cache.get("created_without_blob")
    sh_misses = vsh1.get("misses")
    menu_uncached = pso_blob_cache.get("menu_uncached_ms")
    if (created_wo or 0) > 0 or (sh_misses or 0) > 0 or (menu_uncached or 0) > 0:
        heavy_compile = True
    elif created_wo == 0 and sh_misses == 0 and menu_uncached in (None, 0):
        heavy_compile = False
    else:
        heavy_compile = None
    return dict(
        shader_misses=sh_misses,
        created_without_blob=created_wo,
        menu_uncached_ms=menu_uncached,
        has_heavy_compile=heavy_compile,
    )


def _evidence_complete(warm_manifest, pso_blob_cache, vsh1):
    wm_status = warm_manifest.get("status")
    wm_entries = warm_manifest.get("entries")
    made = pso_blob_cache.get("made")
    created_wo = pso_blob_cache.get("created_without_blob")
    sh_misses = vsh1.get("misses")
    if wm_status in (None, "missing"):
        return False
    if made is None or created_wo is None or sh_misses is None:
        return False
    if wm_status == "loaded" and wm_entries is None:
        return False
    return True


def _classify_cache_phase(warm_manifest, pso_blob_cache, vsh1):
    wm_status = warm_manifest["status"]
    wm_entries = warm_manifest["entries"]
    made = pso_blob_cache["made"]
    created_wo = pso_blob_cache["created_without_blob"]
    sh_misses = vsh1["misses"]
    menu_uncached = pso_blob_cache["menu_uncached_ms"]
    if wm_status == "stale_rebuilt":
        if created_wo is None or sh_misses is None:
            return "unknown"
        if created_wo > 0 or sh_misses > 0 or (menu_uncached or 0) > 0:
            return "manifest_rebuild_compile"
        return "manifest_rebuild"
    if wm_status == "missing" and (created_wo or 0) > 0 and ((sh_misses or 0) > 0 or (menu_uncached or 0) > 0):
        return "cold_compile"
    if wm_status in ("missing", "off", "unreadable") or made is None or created_wo is None or sh_misses is None:
        return "unknown"
    if wm_status == "loaded" and wm_entries is None:
        return "unknown"
    if wm_status == "empty" or (created_wo > 0 and (sh_misses > 0 or (menu_uncached or 0) > 0)):
        return "cold_compile"
    if wm_status == "loaded" and (wm_entries or 0) > 0 and created_wo == 0 and sh_misses == 0:
        return "steady_warm"
    return "partial_warm"


def inspect_log(lines, *, pso=None, run_meta=None, scenario=None):
    """Extract comparable identity, split cache state, and world-load telemetry from log lines."""
    if isinstance(lines, (str, bytes)):
        raise TypeError("pass log lines sequence")
    cleaned = faults.clean(lines)
    classified = faults.classify(cleaned)
    pair = run_meta.get("pair") if isinstance(run_meta, dict) and isinstance(run_meta.get("pair"), dict) else {}

    identity = dict(
        commit=None,
        build_profile=None,
        exe_name=None,
        exe_bytes=None,
        exe_sha256=None,
        build_sha256=pair.get("build"),
        seed_sha256=run_meta.get("seed") if isinstance(run_meta, dict) else None,
        os=None,
        cpu=None,
        ram_mb=None,
        commit_limit_mb=None,
        adapter=classified.get("adapter"),
        driver=classified.get("driver"),
        recording_threads=None,
        pipeline_workers=None,
        env=None,
        settings=None,
        settings_count=None,
        title_defaults_ok=None,
    )

    vsh1 = dict(hits=None, misses=None, hit_pct=None, translating_s=None, waiting_for_translations_s=None)
    pso_blobs = dict(
        made=None,
        resident_graphics=None,
        loaded_with_blob=None,
        skipped_with_blob=None,
        created_without_blob=None,
        blob_writer_queue_peak=None,
        workers_making_s=None,
        menu_wall_ms=None,
        menu_driver_calls=None,
        menu_driver_slow=None,
        menu_cached_ms=None,
        menu_uncached_ms=None,
        menu_peak_ms=None,
    )
    warm_manifest = _parse_warm_manifest(cleaned)
    world_load = dict(
        hold_end_utc=None,
        render_phases_utc=None,
        render_phases_queued=None,
        render_phases_ms=None,
        render_phases_ms_note="仅自 wait_until_all_made 入口计时，不含前期管线创建成本",
        world_load_over_utc=None,
        world_load_marked=None,
        world_load_kept=None,
        world_load_commit_checks=None,
        world_load_commit_check_us=None,
        commit_check_us_note="包含锁等待、系统与分页文件查询的跨线程累计墙钟微秒，非 API 纯耗时",
        world_load_cap_skips=None,
        hold_to_world_ms=None,
        hold_to_world_note="包含菜单等待至世界加载结束的墙钟时间，非纯加载耗时",
    )

    for line in cleaned:
        if identity["commit"] is None:
            m = re.match(r"^(?:cinder|larp)\s+build\s+(.+?),\s+commit\s+(\S+)$", line)
            if m:
                identity["build_profile"] = m[1].strip()
                identity["commit"] = m[2]
        if identity["exe_sha256"] is None:
            m = re.match(r"^exe\s+(\S+)\s+(\d+)\s+bytes,\s+SHA-256\s+([0-9a-fA-F]{64})$", line)
            if m:
                identity["exe_name"] = m[1]
                identity["exe_bytes"] = int(m[2])
                identity["exe_sha256"] = m[3].lower()
        if identity["os"] is None:
            m = re.match(r"^os\s+(.+)$", line)
            if m:
                identity["os"] = m[1].strip()
        if identity["cpu"] is None:
            m = re.match(r"^cpu\s+(.+)$", line)
            if m:
                identity["cpu"] = m[1].strip()
        if identity["ram_mb"] is None:
            m = re.match(r"^memory\s+(\d+)\s+MB of RAM;\s+commit limit\s+(\d+)\s+MB\b", line)
            if m:
                identity["ram_mb"] = int(m[1])
                identity["commit_limit_mb"] = int(m[2])
        if identity["env"] is None and line.startswith("launch "):
            identity["env"] = dict(sorted(re.findall(r"\b((?:CINDER|LARP)_\w+)=(\S+)", line)))
        if identity["settings"] is None and line.startswith("settings ") and " options set: " in line:
            raw_opts = line.split(" options set: ", 1)[1]
            parsed = {}
            for pair_text in raw_opts.split(", "):
                if "=" in pair_text:
                    k, v = pair_text.split("=", 1)
                    parsed[k] = v
            identity["settings"] = parsed
            identity["settings_count"] = len(parsed)
        if identity["title_defaults_ok"] is None and "the title's own values:" in line:
            identity["title_defaults_ok"] = all(
                re.search(r"\b" + k + r"=1(?:\.0+)?(?:,|$)", line)
                for k in ("object_detail_distance", "grass_lod", "small_cull_threshold")
            )
        if identity["recording_threads"] is None:
            m = re.search(r"recording threads:\s+(\d+)\b", line)
            if m:
                identity["recording_threads"] = int(m[1])
        if identity["pipeline_workers"] is None:
            m = re.search(r"host pipeline workers:\s+started\s+workers=(\d+)\b", line)
            if m:
                identity["pipeline_workers"] = int(m[1])

        if "safe entry: menu driver calls" in line and "complete=true" in line:
            kv = _parse_kv(line)
            pso_blobs["menu_wall_ms"] = _as_int(kv, "wall_ms")
            pso_blobs["menu_driver_calls"] = _as_int(kv, "calls")
            pso_blobs["menu_driver_slow"] = _as_int(kv, "slow")
            pso_blobs["menu_cached_ms"] = _as_int(kv, "cached_ms")
            pso_blobs["menu_uncached_ms"] = _as_int(kv, "uncached_ms")
            pso_blobs["menu_peak_ms"] = _as_int(kv, "peak_ms")

        if "pipelines: every queued one is made, the title gets its input" in line:
            kv = _parse_kv(line)
            world_load["hold_end_utc"] = _utc_prefix(line)
            hits = _as_int(kv, "shader_cache_hits")
            misses = _as_int(kv, "shader_cache_misses")
            vsh1["hits"] = hits
            vsh1["misses"] = misses
            vsh1["hit_pct"] = (
                round(100.0 * hits / (hits + misses), 3)
                if hits is not None and misses is not None and (hits + misses) > 0
                else None
            )
            vsh1["translating_s"] = _as_float(kv, "translating_s")
            vsh1["waiting_for_translations_s"] = _as_float(kv, "waiting_for_translations_s")
            pso_blobs["made"] = _as_int(kv, "made")
            pso_blobs["resident_graphics"] = _as_int(kv, "resident_graphics")
            pso_blobs["loaded_with_blob"] = _as_int(kv, "loaded_with_blob")
            pso_blobs["skipped_with_blob"] = _as_int(kv, "skipped_with_blob")
            pso_blobs["created_without_blob"] = _as_int(kv, "created_without_blob")
            pso_blobs["blob_writer_queue_peak"] = _as_int(kv, "blob_writer_queue_peak")
            pso_blobs["workers_making_s"] = _as_float(kv, "workers_making_s")
            warm_manifest["manifest_skipped"] = _as_int(kv, "manifest_skipped")

        if "pipelines: the title's render phases are built" in line:
            kv = _parse_kv(line)
            world_load["render_phases_utc"] = _utc_prefix(line)
            world_load["render_phases_queued"] = _as_int(kv, "queued_at_its_start")
            world_load["render_phases_ms"] = _as_int(kv, "ms")

        if ("pipelines (CINDER_KEEP_WORLD_LOAD): the world's load is over" in line or "pipelines (LARP_KEEP_WORLD_LOAD): the world's load is over" in line):
            kv = _parse_kv(line)
            world_load["world_load_over_utc"] = _utc_prefix(line)
            world_load["world_load_marked"] = _as_int(kv, "world_load_marked")
            world_load["world_load_kept"] = _as_int(kv, "world_load_kept")
            world_load["world_load_commit_checks"] = _as_int(kv, "world_load_commit_checks")
            world_load["world_load_commit_check_us"] = _as_int(kv, "world_load_commit_check_us")
            world_load["world_load_cap_skips"] = _as_int(kv, "world_load_cap_skips")

    end_utc = world_load["world_load_over_utc"] or world_load["render_phases_utc"]
    if world_load["hold_end_utc"] and end_utc:
        start_dt = _parse_utc_iso(world_load["hold_end_utc"])
        end_dt = _parse_utc_iso(end_utc)
        world_load["hold_to_world_ms"] = round((end_dt - start_dt).total_seconds() * 1000.0, 1)

    pso_data = events.analyze(cleaned) if pso is None else pso
    in_play = dict(
        slow_events=len(pso_data["events"]),
        budget_miss=sum(1 for e in pso_data["events"] if e.get("budget_miss") is True),
        wait_count=pso_data["wait_count"],
        wait_union_ms=pso_data["wait_union_ms"],
        uncached_driver_events=sum(1 for e in pso_data["events"] if (e.get("uncached_driver_ms") or 0) > 0),
    )

    cache_state = dict(
        vsh1_shader_cache=vsh1,
        pso_blob_cache=pso_blobs,
        warm_manifest=warm_manifest,
        in_play_pipelines=in_play,
        manifest_state=warm_manifest["status"],
        compile_evidence=_compile_evidence(warm_manifest, pso_blobs, vsh1),
        evidence_complete=_evidence_complete(warm_manifest, pso_blobs, vsh1),
        cache_phase=_classify_cache_phase(warm_manifest, pso_blobs, vsh1),
    )
    scenario_meta = {k: _clean_opt_str((scenario or {}).get(k)) for k in SCENARIO_KEYS}
    return dict(
        identity=identity,
        cache_state=cache_state,
        world_load=world_load,
        scenario=scenario_meta,
    )


def inspect_path(path, *, scenario=None):
    """Read-only inspection of either an archived run directory or a raw log file."""
    p = Path(path)
    if p.is_dir() and (p / "result.json").is_file():
        import report

        validated = report.validate(p, scenario=scenario)
        return dict(
            source_kind="validated_run",
            accepted=validated["accepted"],
            run=validated["run"],
            mode=validated["mode"],
            experiments=validated.get("experiments", []),
            identity=validated["identity"],
            cache_state=validated["cache_state"],
            world_load=validated["world_load"],
            interval_stats=validated["interval_stats"],
            scenario=validated["scenario"],
        )
    require(p.is_file(), f"找不到可检查的日志或会话目录: {p}")
    lines = p.read_text("utf-8-sig", errors="replace").splitlines()
    audit = inspect_log(lines, scenario=scenario)
    interval_stats = None
    try:
        table = timeline.analyze(lines, "control", strict=False)
        if sum("next sample:" in s for s in lines) == len(table["windows"]) and table["windows"]:
            pid_match = next(
                (re.search(r"next sample: pid=(\d+)\b", s) for s in lines if "next sample:" in s),
                None,
            )
            if pid_match:
                metrics.attach(lines, table, int(pid_match[1]), "control")
                interval_stats = table["interval_stats"]
    except ValueError:
        interval_stats = None
    return dict(
        source_kind="raw_log",
        accepted=False,
        path=str(p),
        interval_stats=interval_stats,
        **audit,
    )


def validate_strict_evidence(report_obj, *, label="样本"):
    """Validate that a report carries complete identity, env, cache, and FSR size evidence."""
    require(isinstance(report_obj, dict), f"{label}格式无效")
    ident = report_obj.get("identity")
    require(isinstance(ident, dict), f"{label}缺少 identity 证据")
    pair = report_obj.get("pair")
    require(
        isinstance(pair, dict) and isinstance(pair.get("runtime"), str) and pair["runtime"],
        f"{label}缺少 pair.runtime 证据",
    )
    exe_sha = ident.get("exe_sha256")
    require(
        isinstance(exe_sha, str) and bool(exe_sha) and exe_sha == pair["runtime"],
        f"{label}日志 EXE 哈希缺失或与 runtime 不符",
    )
    env = ident.get("env")
    require(isinstance(env, dict), f"{label}缺少生效环境变量证据")

    cache = report_obj.get("cache_state")
    require(isinstance(cache, dict), f"{label}缺少 cache_state 证据")
    cache_phase = cache.get("cache_phase")
    require(
        isinstance(cache_phase, str) and bool(cache_phase) and cache_phase != "unknown",
        f"{label}缓存阶段未知或不可比",
    )
    require(cache.get("evidence_complete") is True, f"{label}缓存证据不完整")

    sizes = report_obj.get("sizes")
    require(isinstance(sizes, dict) and bool(sizes), f"{label}缺少有效 FSR 尺寸证据")

    info = report_obj.get("info") or {}
    info_adapter = info.get("adapter")
    info_driver = info.get("driver")
    ident_adapter = ident.get("adapter")
    ident_driver = ident.get("driver")
    if info_adapter and ident_adapter:
        require(info_adapter == ident_adapter, f"{label}适配器元数据不一致")
    if info_driver and ident_driver:
        require(info_driver == ident_driver, f"{label}驱动版本元数据不一致")
    adapter = info_adapter or ident_adapter
    driver = info_driver or ident_driver
    require(bool(adapter) and bool(driver), f"{label}适配器或驱动不明")

    compile_ev = cache.get("compile_evidence") or {}
    return dict(
        commit=report_obj.get("commit"),
        exe_sha256=exe_sha,
        build_sha256=pair.get("build"),
        adapter=adapter,
        driver=driver,
        mode=report_obj.get("mode"),
        experiments=tuple(report_obj.get("experiments") or ()),
        settings=report_obj.get("settings"),
        seed=report_obj.get("seed"),
        env=env,
        cache_phase=cache_phase,
        has_heavy_compile=compile_ev.get("has_heavy_compile"),
        size_keys=tuple(sorted(sizes.keys())),
    )


def size_distribution_drift(sizes_a, sizes_b, *, threshold=0.05):
    """Warn when matching FSR size keys have a shifted sample distribution across runs."""
    if not isinstance(sizes_a, dict) or not isinstance(sizes_b, dict) or sizes_a.keys() != sizes_b.keys():
        return None
    tot_a = sum(v for v in sizes_a.values() if _is_num(v) and v > 0)
    tot_b = sum(v for v in sizes_b.values() if _is_num(v) and v > 0)
    if tot_a <= 0 or tot_b <= 0:
        return None
    max_diff = max(abs((sizes_a[k] / tot_a) - (sizes_b[k] / tot_b)) for k in sizes_a)
    if max_diff > threshold:
        return f"FSR 尺寸占比存在 {max_diff * 100:.1f}% 偏移，需核对分辨率与动态缩放窗口"
    return None


def _extract_scenario(report_obj, scenario_override=None):
    raw = dict(report_obj.get("scenario") or {})
    if scenario_override:
        require(isinstance(scenario_override, dict), "scenario 参数格式无效")
        raw.update(scenario_override)
    return {k: _clean_opt_str(raw.get(k)) for k in SCENARIO_KEYS}


def validate_scenario_pair(scen_a, scen_b):
    """Reject conflicting scenario metadata and report whether full scenario matching is verified."""
    matched = {}
    for k in SCENARIO_MATCH_KEYS:
        va = _clean_opt_str((scen_a or {}).get(k))
        vb = _clean_opt_str((scen_b or {}).get(k))
        if va is not None or vb is not None:
            require(va is not None and vb is not None and va == vb, f"场景字段不匹配或单侧缺失: {k}")
        matched[k] = va
    verified = all(matched[k] is not None for k in SCENARIO_MATCH_KEYS)
    return dict(
        verified=verified,
        matched=matched,
        source_diff=dict(
            control=_clean_opt_str((scen_a or {}).get("source_diff")),
            probe=_clean_opt_str((scen_b or {}).get("source_diff")),
        ),
    )


def _metric_summary(values):
    if not values:
        return None
    lo = min(values)
    hi = max(values)
    return dict(
        n=len(values),
        min=round(lo, 3),
        median=round(float(statistics.median(values)), 3),
        mean=round(float(statistics.mean(values)), 3),
        max=round(hi, 3),
        spread=round(hi - lo, 3),
    )


def _phase_metric(st, key):
    if key == "over_33_33_pct":
        return (st.get("over_pct") or {}).get("33.33")
    if key == "streaks_ge2":
        return ((st.get("consecutive_slow") or {}).get("33.33") or {}).get("streaks_ge2")
    if key == "max_streak":
        return ((st.get("consecutive_slow") or {}).get("33.33") or {}).get("max_streak")
    return st.get(key)


def _bucket_metric(b, key):
    if key in ("p95_ms", "p99_ms", "low1_fps"):
        return (b.get("distribution") or {}).get(key)
    if key in ("streaks_ge2", "max_streak"):
        cs = b.get("consecutive_slow") or {}
        if isinstance(cs.get("33.33"), dict):
            return cs["33.33"].get(key)
        return cs.get(key)
    return b.get(key)


def _metric_summary_val(v):
    if _is_num(v):
        return float(v)
    return None


def summarize_group(reports, *, min_samples=3, allow_exploratory=False, scenario=None):
    """Aggregate repeated runs of a single build/configuration with strict evidence checks."""
    require(
        isinstance(min_samples, int) and not isinstance(min_samples, bool) and min_samples >= 1,
        "min_samples 必须为正整数",
    )
    if not allow_exploratory:
        require(min_samples >= 3, "正式多样本对照至少需要 min_samples >= 3（探索性筛查请使用 allow_exploratory=True）")
    require(isinstance(reports, (list, tuple)) and len(reports) > 0, "样本组不能为空")
    runs = [r.get("run") for r in reports]
    require(
        all(r.get("accepted") is True and isinstance(r.get("run"), str) and r["run"] for r in reports)
        and len(set(runs)) == len(reports),
        "样本组包含未通过验收或重复样本",
    )

    first_id = validate_strict_evidence(reports[0], label=f"样本 {runs[0]}")
    first_scen = _extract_scenario(reports[0], scenario_override=scenario)
    for r in reports[1:]:
        cur = validate_strict_evidence(r, label=f"样本 {r['run']}")
        for k in (
            "commit",
            "exe_sha256",
            "build_sha256",
            "adapter",
            "driver",
            "mode",
            "experiments",
            "settings",
            "seed",
            "env",
            "cache_phase",
            "has_heavy_compile",
            "size_keys",
        ):
            require(cur[k] == first_id[k], f"组内样本不可比字段 {k}")
        cur_scen = _extract_scenario(r, scenario_override=scenario)
        for sk in SCENARIO_MATCH_KEYS:
            require(cur_scen[sk] == first_scen[sk], f"组内场景字段不一致: {sk}")
        if cur_scen["source_diff"] is not None and first_scen["source_diff"] is not None:
            require(cur_scen["source_diff"] == first_scen["source_diff"], "组内 source_diff 不一致")
        elif first_scen["source_diff"] is None:
            first_scen["source_diff"] = cur_scen["source_diff"]

    phases = {}
    for phase in _SUMMARY_PHASES:
        bucket = {}
        for metric_key in _ALL_PHASE_METRICS:
            vals = []
            for r in reports:
                st = (r.get("interval_stats") or {}).get(phase)
                if st is not None:
                    v = _metric_summary_val(_phase_metric(st, metric_key))
                    if v is not None:
                        vals.append(v)
            bucket[metric_key] = _metric_summary(vals)
        phases[phase] = bucket

    import compare as _compare

    load_buckets = {}
    sizes_total = {}
    for r in reports:
        for sk, sv in (r.get("sizes") or {}).items():
            if _is_num(sv):
                sizes_total[sk] = sizes_total.get(sk, 0) + sv
    for lo, _ in _LOAD_BUCKET_BOUNDS:
        load_buckets[str(lo)] = {m: None for m in _LOAD_BUCKET_METRICS}
    for lo, hi in _LOAD_BUCKET_BOUNDS:
        key = str(lo)
        per_run = []
        for r in reports:
            wins = r.get("windows")
            if isinstance(wins, list) and wins:
                b = _compare.bucket(wins, lo, hi, all_windows=wins)
                if b is not None:
                    per_run.append(b)
        b_summary = {}
        for m in _LOAD_BUCKET_METRICS:
            vals = [
                v for v in (_metric_summary_val(_bucket_metric(b, m)) for b in per_run) if v is not None
            ]
            b_summary[m] = _metric_summary(vals)
        b_summary["active_runs"] = len(per_run)
        load_buckets[key] = b_summary

    world_load = {}
    for key in _WORLD_LOAD_METRICS:
        vals = []
        for r in reports:
            wl = r.get("world_load") or {}
            v = _metric_summary_val(wl.get(key))
            if v is not None:
                vals.append(v)
        world_load[key] = _metric_summary(vals)

    scenario_verified = all(first_scen[k] is not None for k in SCENARIO_MATCH_KEYS)
    return dict(
        n=len(reports),
        min_samples=min_samples,
        sufficient=len(reports) >= min_samples,
        runs=runs,
        group_identity=dict(
            first_id,
            experiments=list(first_id["experiments"]),
            size_keys=list(first_id["size_keys"]),
        ),
        sizes_total=sizes_total,
        scenario=first_scen,
        scenario_verified=scenario_verified,
        phases=phases,
        load_buckets=load_buckets,
        world_load=world_load,
    )


def _noise_threshold(aa_spread, domain, metric):
    if aa_spread is None:
        return None
    if isinstance(aa_spread, dict):
        nested = aa_spread.get(domain)
        if isinstance(nested, dict) and _is_num(nested.get(metric)):
            return float(nested[metric])
        for k in (f"{domain}.{metric}", metric):
            v = aa_spread.get(k)
            if _is_num(v):
                return float(v)
    return None


def _direction(metric_key, delta, within_noise):
    if within_noise:
        return "within_noise"
    if delta == 0:
        return "unchanged"
    if metric_key in _HIGHER_BETTER:
        return "improved" if delta > 0 else "regressed"
    if metric_key in _LOWER_BETTER:
        return "improved" if delta < 0 else "regressed"
    return "observed"


def _make_delta(sa, sb, *, min_samples, aa_spread, domain, metric_key):
    if sa is None or sb is None:
        return None
    delta = round(sb["median"] - sa["median"], 3)
    natural_spread = max(sa["spread"], sb["spread"])
    ext_noise = _noise_threshold(aa_spread, domain, metric_key)
    noise_bound = max(natural_spread, ext_noise) if ext_noise is not None else natural_spread
    within_noise = abs(delta) <= noise_bound
    a_n = sa["n"]
    b_n = sb["n"]
    sufficient = a_n >= min_samples and b_n >= min_samples
    return dict(
        a_n=a_n,
        b_n=b_n,
        sufficient=sufficient,
        a_median=sa["median"],
        b_median=sb["median"],
        delta_median=delta,
        natural_spread=round(natural_spread, 3),
        noise_bound=round(noise_bound, 3),
        within_noise=within_noise,
        direction=_direction(metric_key, delta, within_noise),
    )


def _assess_metric_entries(entries, *, total_present, min_samples, domain_name):
    if total_present == 0:
        return dict(status="missing_metrics", sufficient_metrics=0, improved=[], regressed=[], within_noise=[])
    sufficient_entries = [(label, item) for label, item in entries if item["sufficient"]]
    if not sufficient_entries:
        return dict(status="insufficient_samples", sufficient_metrics=0, improved=[], regressed=[], within_noise=[])
    improved = [label for label, item in sufficient_entries if item["direction"] == "improved"]
    regressed = [label for label, item in sufficient_entries if item["direction"] == "regressed"]
    within_noise = [label for label, item in sufficient_entries if item["direction"] in ("within_noise", "unchanged")]
    if improved and regressed:
        status = "mixed"
    elif improved:
        status = "improved"
    elif regressed:
        status = "regressed"
    else:
        status = "undetermined"
    return dict(
        status=status,
        sufficient_metrics=len(sufficient_entries),
        improved=improved,
        regressed=regressed,
        within_noise=within_noise,
        note=f"{domain_name}仅统计双方有效样本数均 ≥{min_samples} 且量纲独立的指标",
    )


def _assess_stage1_correctness(sum_a, sum_b, *, min_samples):
    wb = sum_b["world_load"]
    wa = sum_a["world_load"]
    marked = wb.get("world_load_marked")
    checks = wb.get("world_load_commit_checks")
    skips = wb.get("world_load_cap_skips")
    if marked is None and checks is None and skips is None:
        return dict(status="not_present", checks_bounded=None, marked_bounded=None, note="未包含 #6845 世界加载计数（可能未启用 CINDER_KEEP_WORLD_LOAD=1 或为旧版基线）")
    min_eff = min(x["n"] for x in (marked, checks, skips) if x is not None)
    if not (sum_a["sufficient"] and sum_b["sufficient"] and min_eff >= min_samples):
        return dict(
            status="insufficient_samples",
            b_marked_max=marked["max"] if marked else None,
            b_checks_max=checks["max"] if checks else None,
            b_cap_skips_median=skips["median"] if skips else None,
        )
    marked_ok = marked is None or marked["max"] <= 256
    checks_ok = checks is None or checks["max"] <= 4
    status = "verified_bound" if (marked_ok and checks_ok) else "needs_review"
    a_checks = wa.get("world_load_commit_checks")
    return dict(
        status=status,
        marked_bounded=marked_ok,
        checks_bounded=checks_ok,
        b_marked_max=marked["max"] if marked else None,
        b_checks_max=checks["max"] if checks else None,
        a_checks_median=a_checks["median"] if a_checks else None,
        b_checks_median=checks["median"] if checks else None,
        b_cap_skips_median=skips["median"] if skips else None,
    )


def compare_groups(
    group_a,
    group_b,
    *,
    aa_spread=None,
    min_samples=3,
    allow_exploratory=False,
    scenario=None,
):
    """Compare two multi-sample groups while guarding evidence completeness, load overlap, and per-metric A/A spread."""
    if _is_num(aa_spread) or isinstance(aa_spread, bool):
        require(False, "aa_spread 必须按指标提供字典（如 {'world.fps': 1.0}），禁止跨量纲共用标量")
    require(aa_spread is None or isinstance(aa_spread, dict), "aa_spread 必须为字典或 None")

    sum_a = summarize_group(group_a, min_samples=min_samples, allow_exploratory=allow_exploratory, scenario=scenario)
    sum_b = summarize_group(group_b, min_samples=min_samples, allow_exploratory=allow_exploratory, scenario=scenario)
    require(not (set(sum_a["runs"]) & set(sum_b["runs"])), "两组之间存在重复样本 run")

    ida = sum_a["group_identity"]
    idb = sum_b["group_identity"]
    for k in (
        "mode",
        "experiments",
        "settings",
        "seed",
        "adapter",
        "driver",
        "env",
        "cache_phase",
        "has_heavy_compile",
        "size_keys",
    ):
        require(ida[k] == idb[k], f"两组不可比字段 {k}")
    require(ida["adapter"] and ida["driver"], "适配器或驱动不明")
    require(ida["cache_phase"] != "unknown", "缓存阶段未知，禁止不可比对照")

    scen_check = validate_scenario_pair(sum_a["scenario"], sum_b["scenario"])
    size_warning = size_distribution_drift(sum_a["sizes_total"], sum_b["sizes_total"])

    identity_diff = {
        k: dict(a=ida[k], b=idb[k], changed=ida[k] != idb[k])
        for k in ("commit", "exe_sha256", "build_sha256")
    }

    phase_deltas = {}
    driving_phase_entries = []
    driving_phase_present = 0
    world_load_perf_entries = []
    world_load_present = 0
    insufficient_items = []

    for phase in _SUMMARY_PHASES:
        phase_deltas[phase] = {}
        for metric_key, sa in sum_a["phases"][phase].items():
            sb = sum_b["phases"][phase][metric_key]
            d = _make_delta(sa, sb, min_samples=min_samples, aa_spread=aa_spread, domain=phase, metric_key=metric_key)
            phase_deltas[phase][metric_key] = d
            if d is None:
                continue
            if not d["sufficient"]:
                insufficient_items.append(f"{phase}.{metric_key} (a_n={d['a_n']}, b_n={d['b_n']})")
            if phase in _DRIVING_PHASES and metric_key in _CORE_DRIVING_METRICS:
                driving_phase_present += 1
                driving_phase_entries.append((f"{phase}.{metric_key}", d))
            elif phase == "entry_initial" and metric_key in ("fps", "p95_ms", "p99_ms", "over_33_33_pct", "streaks_ge2", "max_streak"):
                world_load_present += 1
                world_load_perf_entries.append((f"entry_initial.{metric_key}", d))

    load_bucket_deltas = {}
    common_load_buckets = []
    load_bucket_entries = []
    load_bucket_present = 0
    for lo, _ in _LOAD_BUCKET_BOUNDS:
        bkey = str(lo)
        ba = sum_a["load_buckets"][bkey]
        bb = sum_b["load_buckets"][bkey]
        has_both_runs = ba.get("active_runs", 0) > 0 and bb.get("active_runs", 0) > 0
        if has_both_runs:
            common_load_buckets.append(bkey)
        bucket_delta = {}
        for metric_key in _LOAD_BUCKET_METRICS:
            sa = ba.get(metric_key)
            sb = bb.get(metric_key)
            if not has_both_runs:
                bucket_delta[metric_key] = None
                continue
            d = _make_delta(
                sa,
                sb,
                min_samples=min_samples,
                aa_spread=aa_spread,
                domain=f"load_{bkey}",
                metric_key=metric_key,
            )
            bucket_delta[metric_key] = d
            if d is not None:
                load_bucket_present += 1
                load_bucket_entries.append((f"load_{bkey}.{metric_key}", d))
                if not d["sufficient"]:
                    insufficient_items.append(f"load_{bkey}.{metric_key} (a_n={d['a_n']}, b_n={d['b_n']})")
        load_bucket_deltas[bkey] = bucket_delta
    require(bool(common_load_buckets), "两组不存在共同有效负载档（by_draws_lower_bound 无重叠）")

    world_load_deltas = {}
    for key in _WORLD_LOAD_METRICS:
        sa = sum_a["world_load"][key]
        sb = sum_b["world_load"][key]
        d = _make_delta(sa, sb, min_samples=min_samples, aa_spread=aa_spread, domain="world_load", metric_key=key)
        world_load_deltas[key] = d
        if d is not None and not d["sufficient"]:
            insufficient_items.append(f"world_load.{key} (a_n={d['a_n']}, b_n={d['b_n']})")
        if d is not None and key in _WORLD_LOAD_PERF_METRICS:
            world_load_present += 1
            world_load_perf_entries.append((f"world_load.{key}", d))

    # Require non-empty driving phase stats (world/raised/heavy); if all interval_stats were cleared, fail closed to missing_metrics.
    driving_total_present = driving_phase_present if driving_phase_present > 0 else 0
    if driving_phase_present == 0:
        driving_assessment = _assess_metric_entries([], total_present=0, min_samples=min_samples, domain_name="同负载驾驶性能")
    else:
        driving_assessment = _assess_metric_entries(
            driving_phase_entries + load_bucket_entries,
            total_present=driving_total_present + load_bucket_present,
            min_samples=min_samples,
            domain_name="同负载驾驶性能",
        )
    world_load_assessment = _assess_metric_entries(
        world_load_perf_entries,
        total_present=world_load_present,
        min_samples=min_samples,
        domain_name="世界加载与入场首段性能",
    )
    stage1_assessment = _assess_stage1_correctness(sum_a, sum_b, min_samples=min_samples)

    if allow_exploratory and min_samples < 3:
        qualification = "exploratory_screening"
    elif not scen_check["verified"]:
        qualification = "preliminary_screening"
    else:
        qualification = "formal_eligible"

    if driving_assessment["status"] == "missing_metrics" and world_load_assessment["status"] == "missing_metrics":
        verdict = "missing_metrics"
    elif driving_assessment["status"] == "missing_metrics":
        verdict = "missing_metrics"
    elif not (sum_a["sufficient"] and sum_b["sufficient"]) or driving_assessment["status"] == "insufficient_samples":
        verdict = "insufficient_samples"
    elif driving_assessment["status"] == "undetermined" and world_load_assessment["status"] in ("undetermined", "missing_metrics", "insufficient_samples"):
        verdict = "undetermined"
    else:
        verdict = "signal_observed"

    assessments = dict(
        comparability=dict(
            status="pass",
            cache_phase=ida["cache_phase"],
            size_keys=list(ida["size_keys"]),
            common_load_buckets=common_load_buckets,
            size_distribution_warning=size_warning,
            scenario_verified=scen_check["verified"],
            qualification=qualification,
        ),
        effective_samples=dict(
            a_reports=sum_a["n"],
            b_reports=sum_b["n"],
            min_samples=min_samples,
            driving_sufficient_metrics=driving_assessment["sufficient_metrics"],
            world_load_sufficient_metrics=world_load_assessment["sufficient_metrics"],
            insufficient_items=insufficient_items,
        ),
        stage1_correctness=stage1_assessment,
        world_load_performance=world_load_assessment,
        driving_performance=driving_assessment,
    )

    return dict(
        verdict=verdict,
        qualification=qualification,
        min_samples=min_samples,
        cache_phase=ida["cache_phase"],
        scenario=scen_check,
        common_load_buckets=common_load_buckets,
        identity_diff=identity_diff,
        assessments=assessments,
        group_a=sum_a,
        group_b=sum_b,
        phase_deltas=phase_deltas,
        load_bucket_deltas=load_bucket_deltas,
        world_load_deltas=world_load_deltas,
    )


def _parse_aa_spread_args(json_path, metric_pairs):
    if not json_path and not metric_pairs:
        return None
    out = {}
    if json_path:
        loaded = json.loads(Path(json_path).read_text("utf-8-sig"))
        require(isinstance(loaded, dict), "--aa-spread-json 必须包含 JSON 对象")
        out.update(loaded)
    for item in metric_pairs or ():
        require("=" in item, f"无效 --aa-spread-metric 参数（应为 domain.metric=float）: {item}")
        k, v = item.split("=", 1)
        require(k.strip(), f"无效 --aa-spread-metric 键: {item}")
        try:
            out[k.strip()] = float(v)
        except ValueError as e:
            raise ValueError(f"无效 --aa-spread-metric 数值: {item}") from e
    return out


def _cli_scenario(save, route, weather, capture_window, source_diff=None):
    data = dict(
        save=save,
        route=route,
        weather=weather,
        capture_window=capture_window,
        source_diff=source_diff,
    )
    return {k: v for k, v in data.items() if v is not None} or None


def main(argv=None):
    parser = argparse.ArgumentParser(allow_abbrev=False)
    sub = parser.add_subparsers(dest="cmd", required=True)
    p_inspect = sub.add_parser("inspect")
    p_inspect.add_argument("path", type=Path)
    p_inspect.add_argument("--save", default=None)
    p_inspect.add_argument("--route", default=None)
    p_inspect.add_argument("--weather", default=None)
    p_inspect.add_argument("--capture-window", default=None)
    p_inspect.add_argument("--source-diff", default=None)

    p_cmp = sub.add_parser("compare-groups")
    p_cmp.add_argument("--a", type=Path, nargs="+", required=True)
    p_cmp.add_argument("--b", type=Path, nargs="+", required=True)
    p_cmp.add_argument("--min-samples", type=int, default=3)
    p_cmp.add_argument("--exploratory", action="store_true")
    p_cmp.add_argument("--aa-spread-json", default=None)
    p_cmp.add_argument("--aa-spread-metric", action="append", default=[])
    p_cmp.add_argument("--save", default=None)
    p_cmp.add_argument("--route", default=None)
    p_cmp.add_argument("--weather", default=None)
    p_cmp.add_argument("--capture-window", default=None)
    p_cmp.add_argument("--source-diff-a", default=None)
    p_cmp.add_argument("--source-diff-b", default=None)
    args = parser.parse_args(argv)
    if args.cmd == "inspect":
        scen = _cli_scenario(args.save, args.route, args.weather, args.capture_window, args.source_diff)
        out = inspect_path(args.path, scenario=scen)
    else:
        import report

        scen_a = _cli_scenario(args.save, args.route, args.weather, args.capture_window, args.source_diff_a)
        scen_b = _cli_scenario(args.save, args.route, args.weather, args.capture_window, args.source_diff_b)
        ga = [report.validate(p, scenario=scen_a) for p in args.a]
        gb = [report.validate(p, scenario=scen_b) for p in args.b]
        aa_spread = _parse_aa_spread_args(args.aa_spread_json, args.aa_spread_metric)
        out = compare_groups(
            ga,
            gb,
            aa_spread=aa_spread,
            min_samples=args.min_samples,
            allow_exploratory=args.exploratory,
        )
    print(json.dumps(out, ensure_ascii=False, indent=2, allow_nan=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
