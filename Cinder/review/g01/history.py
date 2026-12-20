"""Read the two original GPU1 files. Run from the launcher root with -m Cinder.review.g01.history."""
import csv
from datetime import timedelta
from hashlib import sha256
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
LOGS = ROOT / "Cinder/docs/history/GPU1/runs/20261214-033458-892-card/logs"
ERR_SHA256 = "17d4521cb7afdcebd3488f5601c0f153aa26c07eb52fdaf7999b87b6fdaa18be"
CPU_SHA256 = "a37a64562076a3cc447ad60d97007dade3ff487dd6fa9a078b7c38e025a7d8df"


def load(timeline):
    err = LOGS / "play.log.err"
    data = err.read_bytes()
    if sha256(data).hexdigest() != ERR_SHA256:
        raise ValueError("GPU1 fragment changed")
    lines = data.decode(timeline.fr.log_encoding(err), errors="replace").splitlines()
    result = timeline.analyze(lines, "card", strict=False)
    process = LOGS / "cpu-29848.csv"
    if sha256(process.read_bytes()).hexdigest() != CPU_SHA256:
        raise ValueError("GPU1 CPU samples changed")
    with process.open(encoding="utf-8-sig", newline="") as src:
        samples = timeline.align_cpu(result["windows"], csv.DictReader(src))
    rows = []
    for window, sample in zip(result["windows"], samples):
        if window["line"] not in result["summary"]["raised"]["lines"]:
            continue
        q = window["gpu"]["queues"][0]
        cpu = window["cpu"]
        first = window["first_use"]
        per_frame = window["copy"]["per_frame"]
        utc = window["utc"]
        local = (timeline.fr.timestamp(utc) + timedelta(hours=8)).strftime("%H:%M:%S")
        row = dict(line=window["line"], local=local, utc=utc)
        row.update({k: window[k] for k in ("frames", "draws", "ms", "p50", "p95", "p99", "worst")})
        row.update(gpu=q["ms"], gap=q["gap_ms"], unsent=q["unsent_ms"],
                   gpu_unsent_peak=q["peaks_ms"].get("unsent_ms"), queued=q["queued_ms"],
                   copy_wait=q["copy_wait_ms"], inside=q["inside_ms"], stamp=q["stamp_ms"],
                   uploads_ms=window["submit"]["uploads_ms"], idle_submit_ms=cpu["idle_submit_ms"],
                   idle_other_ms=cpu["idle_other_ms"])
        row.update({k: stage["ms_per_frame"] if stage else None for k, stage in q["stages"].items()})
        row["cpu_cores"] = sample["cores"]
        row.update({k: per_frame[k] for k in ("requested_copies", "copy_commands", "copied_bytes",
                                             "heap_count", "heap_pct", "heap_mb", "objects_mb",
                                             "taken_mb", "pieces_mb")})
        row.update(dropped_total=cpu["dropped_total"], indirect_total=cpu["indirect_total"],
                   first_pending=first["first_pending"], quad_fallback=first["quad_fallback"],
                   zero_mask=first["zero_mask"], vram_used_mb=window["memory"]["vram_used_mb"],
                   vram_budget_mb=window["memory"]["vram_budget_mb"])
        rows.append(row)
    return lines, result, rows


def write(rows, dest):
    writer = csv.DictWriter(dest, fieldnames=rows[0].keys(), lineterminator="\n")
    writer.writeheader()
    for row in rows:
        writer.writerow({k: round(v, 6) if isinstance(v, float) else v for k, v in row.items()})


if __name__ == "__main__":
    from Larp.tools import timeline
    _, result, rows = load(timeline)
    if result["errors"]:
        raise ValueError(result["errors"])
    write(rows, sys.stdout)
