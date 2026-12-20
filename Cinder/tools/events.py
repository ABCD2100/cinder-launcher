"""Read-only Stable/GPU1 slow PSO replay. Pass one raw session per call."""
from collections import Counter, defaultdict
from datetime import datetime
import re


_ANSI = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]")
_UTC = re.compile(r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,6})?Z)(?=\s)")
_FIELD = re.compile(r'(?<!\S)([a-z_]+)=("[^"]*"|\S*)')
_LABELS = {
    "slow creation in play": "driver",
    "slow path in play": "trace",
    "slow host build in play": "build",
    "a draw or dispatch waited for its pipeline in play": "wait",
}
_MESSAGE = re.compile(r"(?<!\S)pipeline: (" + "|".join(_LABELS) + r")(?=\s|$)")
_TRACE = ("listed", "warmed", "world_load", "budget_miss", "quad", "title_ms",
          "enqueue_ms", "start_ms", "first_ask_ms", "queue_to_make_ms",
          "title_lead_ms", "first_frame")
_COSTS = ("cached_driver_ms", "uncached_driver_ms", "other_ms")
_FIELDS = {
    "driver": ("tid", "kind", "blob_key", *_COSTS),
    "trace": _TRACE,
    "build": ("tid", "worker", "build_ms", "ready"),
    "wait": ("ms", "nth", "frame", "made_by_this_thread", "compute", "lasting",
             "quad", "base_pso"),
}
_REQUIRED = {
    "driver": ("tid", *_COSTS),  # stable-entry-1 did not log pso here
    "trace": ("pso",),
    "build": ("pso", "tid", "worker", "build_ms", "ready"),
    "wait": ("pso", "frame", "ms"),
}
# Conservative association guards, not measured scheduling latencies. Slow
# builds are logged from 50 ms. Leave delayed or ambiguous evidence unpaired.
_NEAR_US = 5_000


def _value(key, raw):
    if raw.startswith('"') and raw.endswith('"'):
        raw = raw[1:-1]
    if key in ("pso", "blob_key", "base_pso"):
        if re.fullmatch(r"[0-9a-fA-F]{32}", raw):
            return raw.lower()
    elif key == "kind":
        if raw in ("graphics", "mesh", "compute"):
            return raw
    elif key in ("listed", "warmed", "world_load", "budget_miss", "quad", "ready",
                 "made_by_this_thread", "compute", "lasting"):
        if raw in ("true", "false"):
            return raw == "true"
    elif key in _COSTS:
        if re.fullmatch(r"[0-9]{1,20}(?:\.[0-9]{1,2})?", raw):
            return float(raw)
    elif re.fullmatch(r"[0-9]{1,20}", raw) and int(raw) < 2**64:
        return int(raw)
    raise ValueError("invalid " + key)


def _row(kind, line, text, start):
    row = dict(line=line, utc=None, pso=None)
    stamp = _UTC.match(text)
    if stamp:
        datetime.fromisoformat(stamp[1])  # reject invalid calendar times
        row["utc"] = stamp[1]
    seen = set()
    for key, raw in _FIELD.findall(text, start):
        if key != "pso" and key not in _FIELDS[kind]:
            continue
        if key in seen:
            raise ValueError("duplicate " + key)
        seen.add(key)
        row[key] = _value(key, raw)
    for key in _REQUIRED[kind]:
        if key not in seen:
            raise ValueError("missing " + key)
    if kind == "trace":
        for start_key, end_key, elapsed in (("title_ms", "first_ask_ms", "title_lead_ms"),
                                             ("enqueue_ms", "start_ms", "queue_to_make_ms")):
            if {start_key, end_key, elapsed} <= seen and row[end_key] - row[start_key] != row[elapsed]:
                raise ValueError("inconsistent " + elapsed)
    if kind == "wait":
        # 'nth' is a process-wide sample number, never a thread identifier.
        row["tid"] = None
    return row


def _us(utc):
    # Integer microseconds for endpoint subtraction, including across midnight.
    t = datetime.fromisoformat(utc)
    return ((t.toordinal() * 86400 + t.hour * 3600 + t.minute * 60 + t.second)
            * 1_000_000 + t.microsecond)


def _near(before, after):
    return before and after and 0 <= _us(after) - _us(before) <= _NEAR_US


def _union(waits):
    """Approximate half-open intervals, ending at log UTC. Never sum threads."""
    if not waits:
        return None
    if len(waits) == 1:
        return waits[0]["ms"]
    if any(not w["utc"] for w in waits):
        return None
    ends = [(_us(w["utc"]), w["ms"] * 1000) for w in waits]
    total = 0
    right = None
    for start, end in sorted((end - length, end) for end, length in ends):
        if right is None or start > right:
            right = start
        total += max(0, end - right)
        right = max(end, right)
    return total / 1000


def _drivers(calls, trace, build):
    """Consume a thread's calls once, even on mismatches or incomplete builds."""
    if not calls or not _near(calls[-1]["utc"], (trace or build)["utc"]):
        return []
    end = _us(build["utc"])
    earliest = end - build["build_ms"] * 1000 - _NEAR_US
    # A previous missing host line on the same thread need not make a
    # distinctly later, uniquely fitting wrapper unknowable.
    calls = [c for c in calls if not c["utc"] or _us(c["utc"]) >= earliest]
    # The graphics rectangle fallback can issue two wrapper calls inside
    # one host build. Never combine competing keys or two keyless samples.
    if len(calls) > 1:
        if (len(calls) != 2 or any(c.get("kind") != "graphics" or not c["pso"] for c in calls)
                or not calls[0].get("blob_key") or not calls[1].get("blob_key")
                or calls[0]["blob_key"] == calls[1]["blob_key"]):
            return []
    for call in reversed(calls):
        if not call["utc"] or (call["pso"] is None and trace):
            return []
        if call["pso"] and call["pso"] != build["pso"]:
            return []
        # Wrapper totals are rounded to 0.01 ms, build duration is truncated.
        # A call from a previous generation must not fit by end time alone.
        if _us(call["utc"]) > end:
            return []
        end = _us(call["utc"]) - round(1000 * sum(call[k] for k in _COSTS))
    if end < earliest:
        return []
    return calls


def _event(source, anchor, *, build=None, trace=None, drivers=(), waits=(), generation=None):
    build, trace = build or {}, trace or {}
    e = dict(source=source, line=anchor["line"], utc=anchor["utc"], pso=anchor["pso"],
             generation=generation, trace_line=trace.get("line"), build_line=build.get("line"),
             build_utc=build.get("utc"), tid=build.get("tid", anchor.get("tid")),
             worker=build.get("worker"), build_ms=build.get("build_ms"), ready=build.get("ready"),
             drivers=list(drivers), driver_match=None, cache_path=None, waits=list(waits),
             published=None, rebuilt=None, dropped=None)
    e.update({k: trace.get(k) for k in _TRACE})
    for k in _COSTS:
        e[k] = round(sum(c[k] for c in drivers), 2) if drivers else None
    if drivers:
        if build:
            e["driver_match"] = "pso_tid_time" if drivers[0]["pso"] else "legacy_tid_time_inferred"
        if e["cached_driver_ms"] and e["uncached_driver_ms"]:
            e["cache_path"] = "cached_then_uncached" if len(drivers) == 1 else "mixed"
        elif e["cached_driver_ms"]:
            e["cache_path"] = "cached"
        elif e["uncached_driver_ms"]:
            e["cache_path"] = "uncached"
    return e


def _fits_wait(event, previous, wait):
    if not event or not _near(event["build_utc"], wait["utc"]):
        return False
    if previous and (not previous["utc"] or _us(wait["utc"]) - wait["ms"] * 1000 < _us(previous["utc"])):
        return False
    if event["first_frame"] is not None and wait["frame"] < event["first_frame"]:
        return False
    if event["first_ask_ms"] is not None and event["start_ms"] is not None:
        # Compare durations only. The monotonic trace epoch is not log UTC.
        ask_to_build_end = event["start_ms"] - event["first_ask_ms"] + event["build_ms"]
        if wait["ms"] * 1000 > ask_to_build_end * 1000 + 2 * _NEAR_US:
            return False
    if event["quad"] is not None and wait.get("quad", event["quad"]) != event["quad"]:
        return False
    return not (wait.get("made_by_this_thread") and event["worker"] != 0)


def analyze(lines):
    """Return JSON-safe evidence for one session, preserving one-based raw lines.

    generation counts observed slow host builds per PSO, not runtime queue
    generations. A trace precedes its build. Publication happens afterwards
    and is not logged. A wait's frame is not necessarily the first ask.
    """
    if isinstance(lines, (str, bytes)):
        raise TypeError("pass raw lines of one session")
    events, issues, waits = [], [], []
    pending = defaultdict(list)  # driver calls since the last build on this tid
    traces, active, latest = {}, {}, {}
    boundary = {}  # last closed record for a key, across ALL maker threads
    generations = Counter()
    unpaired = {}
    header = tail = False
    for line, raw in enumerate(lines, 1):
        text = _ANSI.sub("", raw).lstrip("\ufeff")
        if re.match(r"^(?:cinder|larp)\s+build\b", text):
            if header or tail or events or unpaired:
                raise ValueError("multiple sessions")
            header = True
        if text.startswith("launcher session:"):
            if tail:
                raise ValueError("multiple session tails")
            tail = True
        match = _MESSAGE.search(text)
        if not match:
            continue
        if tail:
            raise ValueError("pipeline event after session tail")
        kind = _LABELS[match[1]]
        try:
            row = _row(kind, line, text, match.end())
        except ValueError as exc:
            issues.append(dict(line=line, source=kind, reason=str(exc)))
            # Do not bridge a corrupt record that may have closed a generation.
            pending.clear()
            traces.clear()
            active.clear()
            continue
        key = row["pso"]
        if kind == "wait":
            waits.append(row)
            traces.pop(key, None)
            boundary[key] = line
            event, previous = active.get(key, (None, None))
            if _fits_wait(event, previous, row):
                event["waits"].append(row)
                if event["quad"] is None:
                    event["quad"] = row.get("quad")
            else:
                events.append(_event("wait_only", row, waits=[row]))
            continue

        # A fresh driver/trace/build closes the preceding wait target, even
        # if the new host build is missing. No per-key "last good" fallback.
        active.pop(key, None)
        trace = traces.pop(key, None)
        if trace and kind != "build":
            boundary[key] = trace["line"]
        if kind == "driver":
            calls = pending[row["tid"]]
            if calls and calls[-1]["pso"] != key:
                calls.clear()
            calls.append(row)
            unpaired[line] = ("driver", row)
        elif kind == "trace":
            traces[key] = row
            unpaired[line] = ("trace", row)
        else:
            if trace and not _near(trace["utc"], row["utc"]):
                boundary[key] = trace["line"]
                trace = None
            candidates = pending.pop(row["tid"], [])
            calls = _drivers([c for c in candidates if c["line"] > boundary.get(key, 0)], trace, row)
            boundary[key] = line
            for item in calls + ([trace] if trace else []):
                del unpaired[item["line"]]
            generations[key] += 1
            event = _event("build", trace or row, build=row, trace=trace, drivers=calls,
                           generation=generations[key])
            events.append(event)
            active[key] = event, latest.get(key)
            latest[key] = row

    for kind, row in unpaired.values():
        if kind == "driver":
            events.append(_event("driver_only", row, drivers=[row]))
        else:
            events.append(_event("trace_only", row, trace=row))
    for event in events:
        event["wait_union_ms"] = _union(event["waits"])
        if event["quad"] is None and event["waits"]:
            event["quad"] = event["waits"][0].get("quad")
    events.sort(key=lambda event: event["line"])
    return dict(events=events, issues=issues, wait_count=len(waits), wait_union_ms=_union(waits))
