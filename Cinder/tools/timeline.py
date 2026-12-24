"""G01. Analyse one ordered log stream. The caller owns identity, exit and PSO checks."""
from collections import Counter, defaultdict
from importlib.util import module_from_spec, spec_from_file_location
from math import isfinite
from pathlib import Path
import re
import sys


def _parsers():
    # GPU1 imports its CPU5 port and frame-report by bare name, modifying sys.path.
    # Keep these imports local even when the caller also has a report.py.
    folder = Path(__file__).resolve().parents[1] / "parsers"
    paths = sys.path[:]
    saved = {k: sys.modules.pop(k, None) for k in ("cpu_report", "frame_report")}
    try:
        sys.path.insert(0, str(folder))
        spec = spec_from_file_location("_g01_gpu1", folder / "report.py")
        gpu = module_from_spec(spec)
        spec.loader.exec_module(gpu)
        return gpu, gpu.cpu, gpu.cpu.fr
    finally:
        sys.path[:] = paths
        for name, module in saved.items():
            if module is None:
                sys.modules.pop(name, None)
            else:
                sys.modules[name] = module


gpu1, cpu5, fr = _parsers()
PRESENT = "times between presents over "
WORLD = "the world's load is over"
COPY = "copy queue window totals and latest video memory figures"
CLASSES = "the copy queue per frame:"
CARD = "the card's time by what ran"
WAITS = "the time submissions stood sent and not begun"
PRIORITY = "record priority: previous window"
CPU = "cpu window:"
SUBMIT = "submit window:"
REFRESH = "refresh window:"
UPLOAD = "cpu5 upload:"
WORK = "cpu5 work:"
CACHE = "cpu5 cache window:"
SLOT = "cpu5 cache:"
SETUP = "gpu1 setup:"
QUEUE = "gpu1 queue:"
HOST = "dropped per frame:"
NUM = r"[0-9]{1,20}(?:\.[0-9]+)?"
COPY_KEYS = ("watch_calls", "requested_copies", "copy_commands", "copied_bytes")
CLASS_KEYS = ("heap_count", "heap_mb", "objects_count", "objects_mb", "taken_count",
              "taken_mb", "pieces_count", "pieces_mb", "lists", "signals", "behind", "unreached")
COPY_DETAIL = re.compile(
    rf"copies sent \(MB\) of the fed graphics heap ({NUM}) \(({NUM})\), "
    rf"of buffer objects ({NUM}) \(({NUM})\), of taken buffers ({NUM}) \(({NUM})\), "
    rf"of pieces ({NUM}) \(({NUM})\); ({NUM}) lists, ({NUM}) fence signals; "
    rf"host submissions put behind it ({NUM}), of them ({NUM}) it had not reached"
)


def _number(value):
    if not re.fullmatch(NUM, value) or int(value.partition(".")[0]) > gpu1.LIMIT:
        raise ValueError("invalid nonnegative measurement")
    return float(value)


def _utc(line):
    return fr.timestamp(line.split()[0]).isoformat(timespec="microseconds").replace("+00:00", "Z")


def _pairs(line, label):
    # CPU5.values accepts duplicate fields and a numeric prefix alone is not
    # sufficient to validate an unsigned counter. Validate the original tokens.
    pairs = {}
    for word in line.split(label, 1)[1].split():
        key, sep, value = word.partition("=")
        if not sep or not value or key in pairs:
            raise ValueError(f"bad or duplicate field in {label}")
        pairs[key] = value
    return pairs


def _one(group, label):
    if len(group[label]) != 1:
        raise ValueError(f"expected one {label} (found {len(group[label])})")
    return group[label][0][1]


def _cpu_fields(line, label, frames, required, *, exact=False):
    pairs = _pairs(line, label)
    if exact and set(pairs) != {"frames", *required}:
        raise ValueError(f"unexpected or missing {label} fields")
    result = {}
    for key, value in pairs.items():
        if key in ("idle_submit_ms", "idle_other_ms") and value == "na":
            result[key] = None
        elif key.endswith("_ms") or key in ("batches", "jobs"):
            result[key] = _number(value)
        else:
            result[key] = gpu1.integer(value)
    result.update(cpu5.values(line, required, frames))
    return result


def _cpu(row, group, frames, probe, cache_tids):
    submit = _cpu_fields(_one(group, SUBMIT), SUBMIT, frames, ["uploads_ms"])
    row["submit"] = submit
    cpu = _cpu_fields(_one(group, CPU), CPU, frames, ["dropped_total", "indirect_total"])
    row["cpu"] = cpu
    if "watched" in cpu and cpu["watched"] != frames:
        raise ValueError("CPU watched frame count mismatch")
    if "idle_submit_ms" in cpu or "idle_other_ms" in cpu:
        if cpu.get("idle_submit_ms") is None or cpu.get("idle_other_ms") is None:
            raise ValueError("incomplete idle measurements")
    if group[REFRESH]:
        row["refresh"] = _cpu_fields(_one(group, REFRESH), REFRESH, frames, [])
    if probe == "upload":
        stages = _cpu_fields(_one(group, UPLOAD), UPLOAD, frames,
                             [*cpu5.STAGES, "submissions"], exact=True)
        work = _cpu_fields(_one(group, WORK), WORK, frames, cpu5.WORK, exact=True)
        stages["split_delta_ms"] = sum(stages[k] for k in cpu5.STAGES) - submit["uploads_ms"]
        row["upload"] = dict(stages, work=work)
    if probe == "cache":
        _cpu_fields(_one(group, CACHE), CACHE, frames, [], exact=True)
        samples = []
        seen = set()
        for no, line in group[SLOT]:
            sample = _cpu_fields(line, SLOT, frames, cpu5.CACHE, exact=True)
            slot, tid = sample["slot"], sample["tid"]
            if slot in seen or slot > 63 or tid >= 2**32 or (slot == 63) != (tid == 0):
                raise ValueError(f"line {no}: invalid or repeated cache slot")
            if cache_tids.get(slot, tid) != tid:
                raise ValueError(f"line {no}: cache slot changed thread")
            seen.add(slot)
            samples.append(dict(sample, line=no, overflow=slot == 63, **_rates(sample)))
        cache_tids.update({s["slot"]: s["tid"] for s in samples})
        row["cache"] = samples  # An empty window marker is legal for inactive threads.


def _rates(sample):
    calls = sample["hits"] + sample["misses"]
    result = {"hit_pct": 100 * sample["hits"] / calls if calls else None}
    for key, count in (("read_ns", "samples"), ("shadow_ns", "shadow_samples"),
                       ("reset_ns", "reset_samples")):
        result["mean_" + key] = sample[key] / sample[count] if sample[count] else None
    return result


def _priority(line):
    labels = ("raised", "failed", "eligible", "next", "in_world")
    fields = _pairs(line.replace("(requested)", ""), PRIORITY)
    if set(fields) != set(labels) or set(fields.values()) - {"true", "false"}:
        raise ValueError("bad record priority report")
    return {k: fields[k] == "true" for k in labels}


HEAP_SHAPE = "the fed graphics heap's copies by where they lie (CINDER_CARD_TIMES), per frame:"
HEAP_SHAPE_LEGACY = "the fed graphics heap's copies by where they lie (LARP_CARD_TIMES), per frame:"
HEAP_FIELDS = ("sends", "ranges", "overlap", "touch", "both_touch", "near64", "near64_b",
               "near4096", "near4096_kb", "far", "blocks")
HEAP_LAYOUT = re.compile(
    rf"({NUM}) sends of ({NUM}) copies; .*?reach: ({NUM}) begin\s+before it, ({NUM}) at it "
    rf"\(({NUM}) of them with their upload pieces touching too\), ({NUM}) within 64 bytes\s+"
    rf"behind it \(({NUM}) bytes between\), ({NUM}) within 4096 \(({NUM}) KB between\), "
    rf"({NUM}) further; the first of\s+each send and those further make ({NUM}) blocks$"
)


def heap_shape(lines, start, seconds):
    """The before-elision distribution, not the number of actual copy commands."""
    used = start
    for s in seconds:
        n = s["line"]
        group=[(i,lines[i-1]) for i in range(used,n) if (HEAP_SHAPE in lines[i-1] or HEAP_SHAPE_LEGACY in lines[i-1])]
        used = n+1
        if not group:
            continue
        if len(group)!=1:
            raise ValueError(f"line {n}: duplicate heap layout")
        loc,line=group[0]
        sep = HEAP_SHAPE if HEAP_SHAPE in line else HEAP_SHAPE_LEGACY
        m = HEAP_LAYOUT.fullmatch(line.split(sep,1)[1].strip())
        if not m:
            raise ValueError(f"line {loc}: malformed heap layout")
        counts = dict(zip(HEAP_FIELDS,map(_number,m.groups())))
        total=sum(counts[k] for k in ("sends","overlap","touch","near64","near4096","far"))
        if (abs(counts["ranges"]-total)>.351 or counts["both_touch"]>counts["touch"]
                or abs(counts["blocks"]-counts["far"]-counts["sends"])>.151):
            raise ValueError(f"line {loc}: inconsistent heap distribution")
        s["heap_shape"] = dict(line=loc,**counts)


def _seconds(lines, start, end, previous, current):
    """COPY is flushed before intervals_line(). A long frame can mean <5 reports."""
    seconds = []
    last = previous
    for no in range(start, end):
        line = lines[no - 1]
        if COPY not in line and CLASSES not in line:
            continue
        utc = _utc(line)
        if (last and (utc < last or (COPY in line and utc == last))) or (current and utc > current):
            raise ValueError(f"line {no}: out-of-order or misplaced copy sample")
        last = utc
        if COPY in line:
            pairs = _pairs(line, COPY)
            if not {"frames", *COPY_KEYS} <= pairs.keys():
                raise ValueError(f"line {no}: incomplete copy counters")
            n = gpu1.integer(re.sub(r"\.0+$", "", pairs["frames"]))
            if not n:
                raise ValueError(f"line {no}: zero copy frames")
            seconds.append(dict(line=no, utc=utc, frames=n, classes=None,
                                **{k: gpu1.integer(pairs[k]) for k in COPY_KEYS}))
        else:
            match = COPY_DETAIL.fullmatch(line.split(CLASSES, 1)[1].strip())
            if not match or not seconds or seconds[-1]["classes"] is not None:
                raise ValueError(f"line {no}: bad, duplicate or orphan copy classes")
            sample = seconds[-1]
            sample["detail_line"] = no
            detail = dict(zip(CLASS_KEYS, map(_number, match.groups())))
            # The four classes are rounded to 0.1 commands and 0.01 decimal MB.
            for suffix, key, scale, tolerance in (("_count", "copy_commands", 1, 0.2),
                                                  ("_mb", "copied_bytes", 1e6, 0.02)):
                total = sum(v for k, v in detail.items() if k.endswith(suffix))
                if abs(total - sample[key] / scale / sample["frames"]) > tolerance + 1e-8:
                    raise ValueError(f"line {no}: class totals disagree with {key}")
            sample["classes"] = detail
    for sample in seconds:
        if sample["classes"] is None and (sample["copy_commands"] or sample["copied_bytes"]):
            raise ValueError(f"line {sample['line']}: missing copy classes")
    heap_shape(lines,start,seconds)
    return seconds


def _copy_summary(seconds):
    n = sum(s["frames"] for s in seconds)
    totals = {k: sum(s[k] for s in seconds) for k in COPY_KEYS}
    rates = {k: v / n for k, v in totals.items()}
    observed = [s for s in seconds if "heap_shape" in s]
    frames_seen = sum(s["frames"] for s in observed)
    if frames_seen:
        rates["heap_shape"] = {k:sum(s["frames"]*s["heap_shape"][k] for s in observed)/frames_seen
                               for k in HEAP_FIELDS}
        rates["heap_shape"]["observed_frames"] = frames_seen
    for key in CLASS_KEYS:
        # host::copy_line suppresses a completely empty detail line. A raw zero
        # total establishes zero class work but cannot tell us the wait counts.
        if key in CLASS_KEYS[8:] and any(s["classes"] is None for s in seconds):
            rates[key] = None
        else:
            rates[key] = sum(s["classes"][key] * s["frames"] for s in seconds if s["classes"]) / n
    rates["heap_pct"] = 100 * rates["heap_count"] / rates["copy_commands"] if totals["copy_commands"] else None
    return dict(samples=len(seconds), frames=n, totals=totals, per_frame=rates)


GAPS = {
    "gap_ms": "between lists",
    "unsent_ms": "between lists: a submission not yet sent",
    "queued_ms": "between lists: a submission sent and not begun",
    "inside_ms": "between lists: lists of one submission",
    "unknown_ms": "between lists: when a submission was sent not read",
    "copy_wait_ms": "between lists: a submission sent and not begun, behind a wait for the copy queue",
    "stamp_ms": "between lists: the lists' read-backs of their timestamps, by one in",
}
WAIT = re.compile(
    r"(no wait put on the queue|behind a wait for the copy queue|behind a wait for the other queue|"
    r"behind a wait for the relay's fetch|behind waits of several kinds)( \(compute queue\))? "
    rf"({NUM}) ms in ({NUM}) stretches"
)
QUEUE_TIMES = re.compile(
    rf"graphics queue ({NUM}) ms in (\d+) kinds, compute queue ({NUM}) ms in (\d+) kinds, "
    rf"({NUM}) marks not taken"
)


def _gpu(row, group, frames):
    probe_lines = [line for label in (SETUP, QUEUE) for _, line in group[label]]
    setup, queues, issues, measured = gpu1.combine(probe_lines, frames)
    data = {"setup": setup, "queues": [], "issues": issues}
    row["gpu"] = data
    row["issues"].extend(issues)
    for q in queues:
        index = q["queue"]
        reading = {k: q[k] for k in (*gpu1.COUNTERS, "status")}
        reading.update(valid_fraction=q["valid"] / q["landed"] if q["landed"] else None,
                       stages={}, waits=[], peaks_ms={}, ms=None, **dict.fromkeys(GAPS))
        for key in gpu1.STAGES:
            value = q[key]
            duration = measured.get((index, key))
            reading["stages"][key] = None if value is None else dict(
                spans=value[0], ticks=value[1], ms_per_frame=duration[1] / frames if duration else None)
        data["queues"].append(reading)
    card = _one(group, CARD)
    if not re.search(rf"per frame over {frames} frames\b", card):
        raise ValueError("card report frame mismatch")
    match = QUEUE_TIMES.search(card)
    if not match:
        raise ValueError("missing queue durations or kinds")
    for index, reading in enumerate(data["queues"]):
        ms = _number(match[1 + 2 * index])
        kinds = gpu1.integer(match[2 + 2 * index])
        reading["reported_ms"] = ms
        if reading["status"] in ("ok", "idle") and kinds != reading["kinds"]:
            raise ValueError(f"queue {index} kinds mismatch")
        if reading["status"] == "idle" and (ms or kinds):
            raise ValueError(f"queue {index} idle with reported work")
        if not issues and reading["status"] == "ok":
            reading["ms"] = ms
        # A top-40 label is optional. The compute suffix is part of its identity.
        for metric, label in GAPS.items():
            name = re.escape(label)
            if metric == "stamp_ms":
                name += r" (?P<stride>\d+) measured"
            tag = r" \(compute queue\)" if index == 1 else ""
            item = re.search(name + tag + rf" (?P<ms>{NUM}) \({NUM}, (?P<peak>{NUM})\)", card)
            if item and not issues:
                reading[metric] = _number(item["ms"])
                reading["peaks_ms"][metric] = _number(item["peak"])
                if metric == "stamp_ms":
                    reading["stamp_stride"] = gpu1.integer(item["stride"])
    if group[WAITS] or any(q["queued_ms"] is not None or q["copy_wait_ms"] is not None
                           for q in data["queues"]):
        line = _one(group, WAITS)
        waits = list(WAIT.finditer(line))
        if not waits or not re.search(rf"per frame over {frames} frames\b", line):
            raise ValueError("invalid queue wait breakdown")
        for item in waits:
            q = data["queues"][int(bool(item[2]))]
            ms = _number(item[3])
            q["waits"].append(dict(label=item[1], ms=ms, stretches=_number(item[4])))
            if not issues and item[1] == "behind a wait for the copy queue":
                if q["copy_wait_ms"] not in (None, ms):
                    raise ValueError("inconsistent COPY wait")
                q["copy_wait_ms"] = ms
        for q in data["queues"]:
            items = q["waits"]
            if items and q["status"] == "idle":
                raise ValueError("waits attributed to idle queue")
            if q["queued_ms"] is not None and (
                    not items or abs(q["queued_ms"] - sum(w["ms"] for w in items)) >
                    (1 + len(items)) * 0.0005 + 1e-8):
                raise ValueError("inconsistent queued time by wait class")


def _presentation(row, line, group):
    intervals = re.search(
        rf"times between presents over (\d+) frames: shortest ({NUM}) ms, median ({NUM}), 95th percentile ({NUM}), "
        rf"99th ({NUM}), longest ({NUM})(?=;|\s|$)", line)
    if not intervals:
        raise ValueError("invalid interval fields")
    count = gpu1.integer(intervals[1])
    times = list(map(_number, intervals.groups()[1:]))
    row.update(frames=count, shortest=times[0], p50=times[1], p95=times[2], p99=times[3], worst=times[4])
    host = _one(group, HOST)
    draws = re.search(r"(?<![\w.-])(\d+) draws/frame", host)
    if not draws:
        raise ValueError("invalid draws/frame")
    row["draws"] = gpu1.integer(draws[1])
    parsed = list(fr.windows([line, host, *(s for _, s in group["card memory, the system's count:"])]))
    if len(parsed) != 1:
        raise ValueError("incomplete presentation report")
    values = parsed[0]
    if any(v is not None and not isfinite(v) for k, v in values.items() if k != "utc"):
        raise ValueError("nonfinite presentation data")
    if not all(values.get(k) is not None for k in fr.HOST) or not 0 < values["ms"] <= gpu1.LIMIT:
        raise ValueError("invalid FPS fields")
    row.update(ms=values["ms"], prep=values["prep"], memory={k: values.get(k) for k in fr.MEMORY})
    if count != values["frames"] or times != sorted(times):
        raise ValueError("invalid frames or percentile order")


LABELS = (HOST, CPU, SUBMIT, REFRESH, PRIORITY, UPLOAD, WORK, CACHE, SLOT, SETUP, QUEUE,
          CARD, WAITS, "card memory, the system's count:", "pipeline: first use window")


def _group(lines, start, stop):
    group = defaultdict(list)
    for no in range(start, stop):
        line = lines[no - 1]
        for label in LABELS:
            if label in line:
                group[label].append((no, line))
    return group


def _sides(lines, row, frames):
    """Cross-check every extra per-frame CARD_TIMES report that was printed."""
    seen = set()
    for no in row["source_lines"].get("card_aux", []):
        line = lines[no - 1]
        label = re.split(r"\((?:CINDER|LARP)_CARD_TIMES\)", line, maxsplit=1)[0].split(": ")[-1]
        match = re.search(r"per frame over (\d+) frames\b", line)
        if not match or gpu1.integer(match[1]) != frames or label in seen:
            raise ValueError(f"line {no}: duplicate or mismatched CARD_TIMES report")
        seen.add(label)


def _transitions(lines, start, end):
    out = []
    for no in range(start, end):
        line = lines[no - 1]
        if "record priority: transition" in line:
            fields = {k: int(v) for k, v in re.findall(r"\b(tid|current|target|actual)=(-?\d{1,11})\b", line)}
            out.append(dict(line=no, **fields))
    return out


def align_cpu(windows, samples):
    """Optional, one PID only. Pass csv.DictReader rows, never join a different run."""
    points = []
    for sample in samples:
        t = fr.time_bound(sample["utc"])
        cpu = gpu1.integer(sample["cpu_ms"])
        if points and (t <= points[-1][0] or cpu < points[-1][1]):
            raise ValueError("out-of-order CPU samples or process counter reset")
        points.append((t, cpu))
    result = []
    i = 0
    for row in windows:
        if not row["start_utc"] or not row["utc"]:
            result.append(dict(samples=0, cores=None))
            continue
        start, end = fr.time_bound(row["start_utc"]), fr.time_bound(row["utc"])
        while i < len(points) and points[i][0] <= start:
            i += 1
        first = i
        while i < len(points) and points[i][0] <= end:
            i += 1
        cores = None
        if i - first >= 2:
            # The reference CSV computes the duration at microsecond precision.
            # Keep .NET's 7th digit when deciding which side of an endpoint owns a sample.
            (a, _), old = points[first]
            (b, _), new = points[i - 1]
            if b > a:
                cores = (new - old) / 1000 / (b - a).total_seconds()
        result.append(dict(samples=i - first, cores=cores))
    return result


def _summary(rows, probe):
    frames = sum(r["frames"] for r in rows)

    def average(key, section=None):
        pairs = [(r["frames"], (r[section] if section else r).get(key)) for r in rows]
        return _weighted(pairs)[0]

    ms = average("ms")
    result = dict(windows=len(rows), frames=frames, lines=[r["line"] for r in rows],
                  ms=ms, fps=1000 / ms if ms else None, draws=average("draws"),
                  worst=max((r["worst"] for r in rows), default=None),
                  at_30_fps=sum(r["ms"] <= 1000 / 30 for r in rows),
                  uploads_ms=average("uploads_ms", "submit"),
                  idle_submit_ms=average("idle_submit_ms", "cpu"),
                  idle_other_ms=average("idle_other_ms", "cpu"),
                  dropped_total=sum(r["cpu"]["dropped_total"] for r in rows),
                  indirect_total=sum(r["cpu"]["indirect_total"] for r in rows))
    if not rows:
        return result
    if probe == "card":
        result["copy"] = _copy_summary([s for r in rows for s in r["copy"]["seconds"]])
        result["queues"] = []
        for index in range(2):
            qs = [(r["frames"], r["gpu"]["queues"][index]) for r in rows]
            metrics = {k: _observed([(n, q[k]) for n, q in qs]) for k in ("ms", *GAPS)}
            stages = {}
            for key in gpu1.STAGES:
                pairs = [(n, q["stages"][key]) for n, q in qs if q["stages"][key] is not None]
                stages[key] = _observed([(n, stage["ms_per_frame"]) for n, stage in pairs])
                stages[key]["spans"] = sum(stage["spans"] for _, stage in pairs)
            result["queues"].append(dict(queue=index, stages=stages, **metrics))
    if probe == "upload":
        result["upload"] = dict(
            submissions=sum(r["upload"]["submissions"] for r in rows),
            work={k: sum(r["upload"]["work"][k] for r in rows) for k in cpu5.WORK},
            max_abs_split_delta_ms=max(abs(r["upload"]["split_delta_ms"]) for r in rows),
            **{k: average(k, "upload") for k in cpu5.STAGES})
    if probe == "cache":
        by_slot = defaultdict(Counter)
        for r in rows:
            for sample in r["cache"]:
                by_slot[sample["slot"], sample["tid"]].update({k: sample[k] for k in cpu5.CACHE[2:]})
        result["cache"] = [dict(slot=slot, tid=tid, overflow=slot == 63, **counts, **_rates(counts))
                           for (slot, tid), counts in sorted(by_slot.items())]
    return result


def _weighted(pairs):
    n = sum(n for n, v in pairs if v is not None)
    return (sum(v * count for count, v in pairs if v is not None) / n if n else None), n


def _observed(pairs):
    value, frames = _weighted(pairs)
    return dict(ms_per_frame=value, frames=frames, windows=sum(v is not None for _, v in pairs))


def _coverage(rows, probe):
    valid = [r for r in rows if r["valid"]]
    frames = sum(r["frames"] or 0 for r in rows)
    good = sum(r["frames"] for r in valid)
    result = dict(windows=len(rows), valid_windows=len(valid), frames=frames, valid_frames=good,
                  valid_fraction=good / frames if frames else None)
    if probe == "card":
        # Even excluded windows with decodable queue counters belong in coverage.
        reports = [r["gpu"] for r in rows if r.get("gpu")]
        result["setup"] = {k: sum(g["setup"][k] for g in reports)
                           for k in (*gpu1.ERRORS, "lost_marks", "unread_layers")}
        result["queues"] = []
        for index in range(2):
            qs = [g["queues"][index] for g in reports]
            counts = {k: sum(q[k] for q in qs) for k in ("landed", "valid", "missing", "invalid",
                                                         "truncated", "unmarked", "discarded")}
            fraction = counts["valid"] / counts["landed"] if counts["landed"] else None
            result["queues"].append(dict(queue=index, observed_windows=len(qs),
                                         valid_fraction=fraction, **counts))
    return result


def frame_markers(lines):
    """Report user observations separately from measured frame waits."""
    return [dict(line=i, input_us=int(m[1]))
            for i, line in enumerate(lines, 1)
            if "frame marker: Ctrl+F1" in line
            and (m := re.search(r"\binput_us=(\d{1,20})\b", line))]


def pipeline_delays(lines):
    """Separate logged draw stalls from driver work, which may overlap many frames."""
    waits, builds = [], []
    for number, line in enumerate(lines, 1):
        if "pipeline: a draw or dispatch waited for its pipeline in play" in line:
            target, field = waits, "ms"
        elif "pipeline: slow creation in play" in line:
            target, field = builds, "uncached_driver_ms"
        else:
            continue
        key = re.search(r"\bpso=([a-f0-9]{32})(?:\s|$)", line)
        value = re.search(r"\b" + field + r"=(\d+(?:\.\d+)?)(?:\s|$)", line)
        if key and value and isfinite(ms := float(value[1])) and ms > 0:
            target.append(dict(line=number, pso=key[1], ms=ms))
    return dict(logged_draw_waits=waits, slow_uncached_builds=builds)


def analyze(lines, mode, strict=False):
    """Return one stream's timeline. Inclusive event ranges end at the presents line.

    strict validates the measurement layer only. No reading, writing, identity
    substitution, synthetic session footer or inference from launch arguments.
    """
    if mode not in ("control", "card", "upload", "cache", "pso"):
        raise ValueError("unknown G01 mode")
    probe = "control" if mode == "pso" else mode
    lines = [re.sub(r"\x1b\[[0-9;]*m", "", line).rstrip().lstrip("\ufeff") for line in lines]
    starts = [i for i, line in enumerate(lines, 1) if PRESENT in line]
    world = [i for i, line in enumerate(lines, 1) if WORLD in line]
    errors = []
    if len(world) != 1:
        errors.append(f"expected one world entry (found {len(world)})")
    if not starts:
        errors.append("no presentation windows")
    first = starts[0] if starts else len(lines) + 1
    setup_failures = []
    for no, line in enumerate(lines, 1):
        if "gpu1 timestamp setup failed:" in line:
            failure = re.search(r"stage=(device|query_heap|readback_buffer|map) reason=(missing_output|0x[\da-fA-F]{8})", line)
            setup_failures.append(dict(line=no, stage=failure[1] if failure else None,
                                       reason=failure[2] if failure else None))
            errors.append(f"line {no}: GPU timestamp setup failed")
        if no < first and (any(label in line for label in LABELS if label != "pipeline: first use window")
                           or "(CINDER_CARD_TIMES), per frame over" in line or "(LARP_CARD_TIMES), per frame over" in line):
            errors.append(f"line {no}: report without presentation marker")
        if probe != "card" and any(label in line for label in (COPY, CLASSES, "(CINDER_CARD_TIMES)", "(LARP_CARD_TIMES)")):
            errors.append(f"line {no}: unexpected card probe")
    windows = []
    cache_tids = {}
    previous = None
    has_priority = any(PRIORITY in s for s in lines)
    has_refresh = any(REFRESH in s for s in lines)
    for i, (end, stop) in enumerate(zip(starts, starts[1:] + [len(lines) + 1])):
        start = starts[i - 1] + 1 if i else 1
        group = _group(lines, end + 1, stop)
        sources = {k: [no for no, _ in items] for k, items in group.items()}
        sources["card_aux"] = [no for no in range(end + 1, stop)
                               if ("(CINDER_CARD_TIMES), per frame over" in lines[no - 1] or "(LARP_CARD_TIMES), per frame over" in lines[no - 1])]
        report_end = max((no for numbers in sources.values() for no in numbers), default=end)
        sources["copy"] = [no for no in range(start, end)
                           if COPY in lines[no - 1] or CLASSES in lines[no - 1]]
        issues = []
        row = dict(start_line=start, end_line=end, line=end, report_end_line=report_end,
                   source_lines=sources, start_utc=previous, utc=None, frames=None, draws=None,
                   ms=None, worst=None, issues=issues, priority=None, transitions=_transitions(lines, start, end),
                   cpu=None, submit=None, refresh=None, cache=None, upload=None, gpu=None, copy=None)
        windows.append(row)
        try:
            row["utc"] = _utc(lines[end - 1])
            if previous and row["utc"] <= previous:
                issues.append("repeated or non-increasing presentation timestamp")
            _presentation(row, lines[end - 1], group)
        except ValueError as exc:
            issues.append(str(exc))
        if has_priority:
            try:
                row["priority"] = _priority(_one(group, PRIORITY))
            except ValueError as exc:
                issues.append(str(exc))
        priority = row["priority"] or {}
        in_world = bool(world and end > world[0])
        row["in_world"] = in_world if world else priority.get("in_world")
        row["raised"] = bool(priority.get("raised") and priority.get("eligible")
                             and not priority["failed"] and priority["in_world"])
        if priority.get("failed"):
            issues.append("record priority failed")
        if has_refresh and not group[REFRESH]:
            issues.append("missing refresh window")
        if probe != "upload" and (group[UPLOAD] or group[WORK]):
            issues.append("unexpected upload probe")
        if probe != "cache" and (group[CACHE] or group[SLOT]):
            issues.append("unexpected cache probe")
        if probe != "card" and (group[SETUP] or group[QUEUE] or group[CARD] or group[WAITS]
                                or sources["card_aux"] or sources["copy"]):
            issues.append("unexpected card probe")
        # Keep aggregate context only. PSO event validation/overlay belongs to the caller.
        if len(group["pipeline: first use window"]) == 1:
            _, text = group["pipeline: first use window"][0]
            row["first_use"] = {k: int(v) for k, v in re.findall(
                r"\b(first_live|first_pending|first_failed|first_left_out|quad_pending|quad_fallback|zero_mask)=(\d{1,20})\b", text)}
        frames = row["frames"]
        # Meter has no interval for the very first present. Only the initial
        # menu report can have N+1 frames. Verify every denominator against it.
        if i == 0 and world and end < world[0] and frames and len(group[CPU]) == 1:
            if re.search(rf"\bframes={frames + 1}(?=\s|$)", group[CPU][0][1]):
                frames += 1
                row["first_present_without_interval"] = True
        row["report_frames"] = frames
        if frames:
            try:
                _cpu(row, group, frames, probe, cache_tids)
            except ValueError as exc:
                issues.append(str(exc))
            if probe == "card":
                try:
                    _gpu(row, group, frames)
                    _sides(lines, row, frames)
                except ValueError as exc:
                    issues.append(str(exc))
                try:
                    seconds = _seconds(lines, start, end, previous, row["utc"])
                    n = sum(s["frames"] for s in seconds)
                    row["copy"] = dict(seconds=seconds, frames=n, per_frame=None)
                    if n != frames:
                        raise ValueError(f"copy frames {n} != {frames}")
                    row["copy"].update(_copy_summary(seconds))
                except ValueError as exc:
                    issues.append(str(exc))
        previous = row["utc"]
        row["valid"] = not issues
        row["is_3d"] = bool(row["in_world"] and (row["draws"] or 0) >= 3000)
        if issues:
            errors.append(f"line {end}: " + ", ".join(issues))
    tail = []
    if probe == "card" and starts:
        try:
            tail = _seconds(lines, starts[-1] + 1, len(lines) + 1, previous, None)
        except ValueError as exc:
            errors.append(str(exc))
    candidates = [r for r in windows if r["is_3d"]]
    good = [r for r in candidates if r["valid"]]
    raised = [r for r in good if r["raised"]]
    if not good:
        errors.append("no usable in-world window with >=3000 draws/frame")
    if strict and errors:
        raise ValueError("; ".join(errors))
    return dict(mode=mode, probe=probe, world_lines=world, windows=windows, errors=errors,
                pipeline_delays=pipeline_delays(lines),
                frame_markers=frame_markers(lines),
                anomalous_lines=[r["line"] for r in windows if r["issues"]],
                longest_lines=[r["line"] for r in sorted(
                    (r for r in candidates if r["worst"] is not None), key=lambda r: -r["worst"])[:5]],
                tail_copy_seconds=tail, setup_failures=setup_failures, coverage=_coverage(candidates, probe),
                summary=dict(world=_summary(good, probe), raised=_summary(raised, probe),
                             heavy=_summary([r for r in raised if r["draws"] >= 10000], probe)))
