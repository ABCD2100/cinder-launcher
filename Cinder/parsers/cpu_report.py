"""Read CPU5 metrics from a GPU1 session, leaving the original file untouched."""
from pathlib import Path
import argparse
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src/tools/frame-report"))
import frame_report as fr

STAGES = "mip_ms texture_ms objects_ms batch_ms signal_ms sparse_ms".split()
WORK = ("mip_ops event_uploads mip_made mip_alloc_b event_made event_alloc_b scanned unique sent sent_b "
        "heap heap_b object object_b taken taken_b pieces pieces_b signals sparse_calls maps unmaps").split()
CACHE = ("slot tid hits misses inserted samples read_ns shadow shadow_new shadow_samples shadow_ns "
         "resets reset_samples reset_ns").split()


def values(line, required, frames):
    pairs = dict(re.findall(r"\b(\w+)=([0-9]+(?:\.[0-9]+)?)(?=\s|$)", line))
    if pairs.get("frames") != str(frames) or not set(required).issubset(pairs):
        raise ValueError("incomplete or mismatched CPU5 window")
    return {k: float(pairs[k]) if k.endswith("_ms") else int(pairs[k]) for k in required}


def parse(text):
    text = re.sub(r"\x1b\[[0-9;]*m", "", text)
    if "gpu1-diag-1" not in text:
        raise ValueError("expected a gpu1-diag-1 session")
    if ("host GPU failure:" in text or "host GPU device removed" in text or
            re.findall(r"^launcher session: .* exit=(-?\d+)\s*$", text, re.M) != ["0"]):
        raise ValueError("incomplete exit or GPU failure; inspect the original log")
    lines = text.splitlines()
    world = next((i for i, line in enumerate(lines) if "the world's load is over" in line), None)
    if world is None:
        raise ValueError("no world entry")
    starts = [i for i, line in enumerate(lines) if i > world and "times between presents over " in line]
    rows = []
    modes = set()
    for a, b in zip(starts, starts[1:] + [len(lines)]):
        block = lines[a:b]
        frames = list(fr.windows(block))
        if len(frames) != 1:
            raise ValueError(f"incomplete frame report at line {a+1}")
        row = frames[0]
        n = row["frames"]

        def one(label, keys):
            matched = [line for line in block if label in line]
            if len(matched) != 1:
                raise ValueError(f"expected one {label} at line {a+1}")
            return values(matched[0], keys, n)

        row.update(one("cpu window:", ["dropped_total", "indirect_total"]))
        row.update(one("submit window:", ["uploads_ms"]))
        upload = any("cpu5 upload:" in s or "cpu5 work:" in s for s in block)
        cache = any("cpu5 cache" in s for s in block)
        if upload and cache:
            raise ValueError("mixed CPU5 window")
        if upload:
            modes.add("upload")
            row.update(one("cpu5 upload:", STAGES + ["submissions"]))
            row.update(one("cpu5 work:", WORK))
            row["split_delta_ms"] = sum(row[k] for k in STAGES) - row["uploads_ms"]
        elif cache:
            modes.add("cache")
            one("cpu5 cache window:", [])
            samples = [values(s, CACHE, n) for s in block if "cpu5 cache:" in s]
            if len({r["slot"] for r in samples}) != len(samples):
                raise ValueError(f"duplicate cache slot at line {a+1}")
            row["samples_by_slot"] = samples
        else:
            modes.add("control")
        if row["draws"] >= 3000:
            rows.append(row)
    if len(modes) != 1 or not rows:
        raise ValueError("mixed modes or no 3D windows")
    return modes.pop(), rows


def report(mode, rows):
    frames = sum(r["frames"] for r in rows)

    def average(k):
        return sum(r["frames"] * r[k] for r in rows) / frames

    print(f"{mode}: windows={len(rows)} frames={frames} fps={1000/average('ms'):.2f} "
          f"worst_ms={max(r['worst'] for r in rows):.1f} drops={sum(r['dropped_total'] for r in rows)} "
          f"indirect={sum(r['indirect_total'] for r in rows)} uploads_ms={average('uploads_ms'):.3f}")
    if mode == "upload":
        print("ms/frame", " ".join(f"{k}={average(k):.4f}" for k in STAGES))
        print("totals", " ".join(f"{k}={sum(r[k] for r in rows)}" for k in ["submissions"] + WORK))
        worst = max(rows, key=lambda r: r["uploads_ms"])
        print("peak upload window", worst["utc"], " ".join(f"{k}={worst[k]}" for k in STAGES))
        print(f"max_abs_split_delta_ms={max(abs(r['split_delta_ms']) for r in rows):.4f}")
    elif mode == "cache":
        items = [s for r in rows for s in r["samples_by_slot"]]
        if not items:
            print("No cache calls observed.")
        for slot in sorted({s["slot"] for s in items}):
            group = [s for s in items if s["slot"] == slot]
            totals = {k: sum(s[k] for s in group) for k in CACHE}
            calls = totals["hits"] + totals["misses"]
            rate = f"{100*totals['hits']/calls:.2f}%" if calls else "n/a"
            print(f"slot={slot} tid={group[0]['tid']} hit={rate}",
                  " ".join(f"{k}={totals[k]}" for k in CACHE[2:]))
    else:
        print("No CPU5 counters. Verify that CONTROL was selected.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    path = parser.parse_args().log
    try:
        report(*parse(path.read_text(encoding=fr.log_encoding(path), errors="replace")))
    except (ValueError, OSError) as e:
        parser.error(str(e))
