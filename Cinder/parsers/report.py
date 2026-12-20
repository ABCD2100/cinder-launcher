"""Read a GPU1 archive. Never infer zero duration from missing or top-40 data."""
import argparse
from collections import Counter
from pathlib import Path
import re
import sys

import cpu_report as cpu

STAGES = ("index", "position", "tlas", "copies", "builds", "fsr", "mip", "texture")
ERRORS = ("device", "heap", "buffer", "map")
COUNTERS = ("frames", "queue", "hz", "landed", "valid", "missing", "invalid",
            "truncated", "kinds", "discarded", "unmarked")
LIMIT = 2**64 - 1


def integer(v):
    if not re.fullmatch(r"[0-9]{1,20}", v) or int(v) > LIMIT:
        raise ValueError(f"invalid counter {v!r}")
    return int(v)


def fields(line, label, keys):
    data = {}
    for word in line.split(label, 1)[1].split():
        k, sep, v = word.partition("=")
        if not sep or k in data:
            raise ValueError(f"bad or duplicate field {word}")
        data[k] = v
    if set(data) != set(keys):
        raise ValueError(f"unexpected {label} fields: {set(keys) ^ set(data)}")
    return data


def queue(line, frames):
    d = fields(line, "gpu1 queue:", (*COUNTERS, "status", *STAGES))
    for k in COUNTERS:
        d[k] = integer(d[k])
    if d["frames"] != frames or d["queue"] not in (0, 1):
        raise ValueError("queue/window mismatch")
    if d["landed"] != sum(d[k] for k in ("valid", "missing", "invalid", "truncated")):
        raise ValueError("inconsistent landed count")
    if d["status"] not in ("ok", "idle", "partial", "unavailable", "overflow", "no_clock"):
        raise ValueError("unrecognized timestamp status")
    if d["status"] == "idle" and d["landed"]:
        raise ValueError("nonempty idle queue")
    if d["status"] == "ok" and (not d["hz"] or not d["kinds"] or not d["valid"]
                               or d["valid"] != d["landed"]):
        raise ValueError("invalid coverage reported as complete")
    for key in STAGES:
        if d[key] == "na":
            d[key] = None
        else:
            n, ticks = map(integer, d[key].split("/"))
            if not n or not d["kinds"] or not d["landed"]:
                raise ValueError("stage without observations")
            d[key] = (n, ticks)
    if sum(d[k] is not None for k in STAGES) > d["kinds"]:
        raise ValueError("more named stages than observed kinds")
    return d


def combine(block, frames):
    setups = [line for line in block if "gpu1 setup:" in line]
    queues = [line for line in block if "gpu1 queue:" in line]
    if len(setups) != 1 or len(queues) != 2:
        raise ValueError("missing/duplicate GPU1 diagnostics")
    setup = fields(setups[0], "gpu1 setup:", ("frames", *ERRORS, "lost_marks", "unread_layers"))
    setup = {k: integer(v) for k, v in setup.items()}
    qs = sorted((queue(line, frames) for line in queues), key=lambda q: q["queue"])
    if setup["frames"] != frames or [q["queue"] for q in qs] != [0, 1]:
        raise ValueError("setup frame count or queue identity mismatch")
    issues = [k for k in (*ERRORS, "lost_marks") if setup[k]]
    for q in qs:
        if q["status"] == "idle" and q["queue"] == 1:
            continue
        if q["status"] != "ok":
            issues.append(f"q{q['queue']}_{q['status']}")
    if issues:
        return setup, qs, issues, {}
    # Keep queue attribution. Compute and graphics time can overlap.
    measured = {(q["queue"], key): (q[key][0], q[key][1] * 1000 / q["hz"])
                for q in qs for key in STAGES if q[key] is not None}
    return setup, qs, [], measured


def parse(text):
    text = re.sub(r"\x1b\[[0-9;]*m", "", text)
    if not re.search(r"^(?:cinder|larp)\s+.*commit gpu1-diag-1\s*$", text, re.M):
        raise ValueError("expected gpu1-diag-1")
    sessions = re.findall(r"^launcher session: .*?trial=(\w+).*?exit=(-?\d+)\s*$", text, re.M)
    if len(sessions) != 1 or text.count("launcher session:") != 1 or sessions[0][1] != "0":
        raise ValueError("incomplete, multiple or unsuccessful sessions")
    mode, _ = sessions[0]
    cpu_mode, rows = cpu.parse(text)
    if mode in ("control", "upload", "cache"):
        if cpu_mode != mode or "gpu1 setup:" in text or "gpu1 queue:" in text or "the card's time by what ran" in text:
            raise ValueError("unexpected or missing probe")
        return mode, rows
    if mode != "card" or cpu_mode != "control" or "cpu5 cache" in text or "cpu5 upload:" in text:
        raise ValueError("mixed or unknown probes")
    lines = text.splitlines()
    starts = [i for i, s in enumerate(lines) if "times between presents over " in s]
    blocks = {}
    for a, b in zip(starts, starts[1:] + [len(lines)]):
        utc = cpu.fr.timestamp(lines[a].split()[0]).isoformat().replace("+00:00", "Z")
        if utc in blocks:
            raise ValueError("repeated presentation timestamp")
        blocks[utc] = lines[a:b]
    for row in rows:
        row["gpu1"] = combine(blocks[row["utc"]], row["frames"])
    return mode, rows


def summarize(rows):
    reasons = Counter()
    totals = Counter()
    observations = {}
    for row in rows:
        setup, qs, issues, measured = row["gpu1"]
        reasons.update(issues)
        totals.update({k: setup[k] for k in (*ERRORS, "lost_marks", "unread_layers")})
        for q in qs:
            totals.update({k: q[k] for k in ("landed", "valid", "missing", "invalid",
                                              "truncated", "unmarked", "discarded")})
        if issues:
            continue
        totals["accepted"] += 1
        for key, (spans, ms) in measured.items():
            item = observations.setdefault(key, Counter())
            item.update(windows=1, spans=spans, ms=ms, frames=row["frames"])
    return totals, reasons, observations


def report(rows):
    totals, reasons, observations = summarize(rows)
    print(f"Accepted {totals['accepted']}/{len(rows)} 3D windows. Exclusions: {dict(reasons)}")
    print("Counts:", dict(totals))
    print("Queue  Stage         windows  spans   ms/frame over observed windows only")
    for q in (0, 1):
        if q and not any(k[0] == q for k in observations):
            continue
        for name in STAGES:
            x = observations.get((q, name))
            if x is None:
                print(f"{q:5}  {name:12} n/a")
            else:
                print(f"{q:5}  {name:12} {x['windows']:7} {x['spans']:6}   {x['ms']/x['frames']:.9g}")
    if not totals["accepted"]:
        raise ValueError("no usable timestamp window; see setup and queue status")
    if not observations:
        print("No named stage was observed. Inspect the original GPU list report.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    path = parser.parse_args().log
    try:
        text = path.read_text(encoding=cpu.fr.log_encoding(path), errors="replace")
        mode, rows = parse(text)
        if mode == "card":
            for line in text.splitlines():
                if "gpu1 timestamp setup failed:" in line:
                    print(line)
            report(rows)
            heavy = [r for r in rows if r["draws"] >= 10000]
            if heavy:
                print(">=10000 draws/frame")
                report(heavy)
        else:
            cpu.report(mode, rows)
    except (ValueError, OSError) as e:
        parser.error(str(e))
