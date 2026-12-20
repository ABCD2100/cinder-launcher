"""Self-contained sanitized archived-run and historical-log fixtures for offline tests.

Allows the regression suite to validate archived run integrity, metadata migration,
prior PSO risk filtering, build A/B CLI pairing, and historical GPU hang parsing
on a clean source checkout where git-ignored `Cinder/runs/` and old session logs
are absent.
"""
import json
from pathlib import Path

import metrics
import session
import slot
from tests.test_timeline import window

ROOT = Path(__file__).resolve().parents[2]
HOME = ROOT / "Cinder"


def _seed_settings_line() -> str:
    seed_settings = json.loads((HOME / "seed.json").read_text(encoding="utf-8-sig"))["settings"]
    return "settings       options set: " + ", ".join(f"{k}={v}" for k, v in seed_settings.items())


def _launch_line(mode: str, experiments: tuple[str, ...] = ()) -> str:
    expected = dict(session.flags(mode, experiments), **{"CINDER_" + k: "<path>" for k in session.PATH_KEYS})
    pairs = " ".join(f"{k}={v}" for k, v in sorted(expected.items()))
    return f"launch         --execute no --console {pairs}"


def _sample_window_lines(mode: str, pid: int) -> list[str]:
    data = window(mode=mode)
    times = [23100] + [39100] * 93 + [44800] * 4 + [50600, 58800]
    rows = ["next copy: frames=100 values=[[0, 0], [0, 0], [0, 0], [0, 0]] lists=0 signals=0 waits=0 unreached=0"]
    if mode == "card":
        rows = [
            f"next copy: frames={n} values=[[{c}, {c * 1000000}], [0, 0], [0, 0], [0, 0]] lists={n} signals={n} waits={n} unreached={n}"
            for n, c in ((20, 20), (80, 320))
        ]
        data.append("next boundaries: frames=100 " + " ".join(k + "=0/1" for k in metrics.BOUND_KEYS))
    if mode == "upload":
        data += [f"next cost: frames=100 kind={k} calls=2 ns=500 peak_ns=400 bytes=120 lost=0" for k in sorted(metrics.COSTS)]
        data += ["next geometry: frames=100 buffers=1 reserved_b=10 held_b=9 mapped=1 maps_total=5 unmaps_total=4 copy_waits=1"]
    pos = next(i for i, s in enumerate(data) if "times between" in s)
    data.insert(
        pos,
        f"next sample: pid={pid} end_us=4000000 count=100 sizes=[2224x1248:99,1920x1088:1] overflow=0 resets=1 no_reactive=5 no_transparency=0 intervals_us={times}",
    )
    return [*rows, *data]


def build_archived_run(
    parent_dir: Path,
    run_name: str,
    *,
    mode: str,
    commit: str,
    pair: dict[str, str],
    seed_sha: str,
    utc: str = "20261214-125317-337",
    started: str = "2026-12-14T12:53:17.337000+00:00",
    ended: str = "2026-12-14T12:57:51.464083+00:00",
    pid: int = 777,
    experiments: tuple[str, ...] = (),
    extra_lines: list[str] | None = None,
) -> tuple[Path, str]:
    """Create a fully valid archived run directory and return `(run_dir, result_sha)`."""
    run_dir = parent_dir / run_name
    attempt = run_dir / "attempt-1"
    attempt.mkdir(parents=True, exist_ok=True)

    lines = [
        f"cinder build release, commit {commit}",
        f"exe cinder.exe 22466048 bytes, SHA-256 {pair['runtime']}",
        "os Windows 11 x64",
        "cpu AMD Ryzen 5 5600 6-Core Processor (12 threads)",
        "memory 49152 MB of RAM; commit limit 65536 MB",
        "gpu AMD Radeon RX 7900 XT (vendor 0x1002), driver 32.0.32031.5009, 20464 MB VRAM",
        _launch_line(mode, experiments),
        _seed_settings_line(),
        "settings       the title's own values: object_detail_distance=1.0, grass_lod=1.0, small_cull_threshold=1.0",
        "recording threads: 6 workers ready",
        "host pipeline workers: started workers=6",
        "pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed entries=84000 mode=on ms=12",
        "2026-12-14T12:54:00.000Z safe entry: menu driver calls complete=true wall_ms=10000 calls=6400 slow=0 cached_ms=10000 uncached_ms=0 peak_ms=12",
        "2026-12-14T12:54:01.000Z pipelines: every queued one is made, the title gets its input made=84000 resident_graphics=6400 loaded_with_blob=6400 skipped_with_blob=77600 created_without_blob=0 blob_writer_queue_peak=0 workers_making_s=0.5 shader_cache_hits=6300 shader_cache_misses=0 translating_s=0.1 waiting_for_translations_s=0.0 manifest_skipped=77600",
        "2026-12-14T12:54:05.000Z pipelines: the title's render phases are built queued_at_its_start=12 ms=40",
        "2026-12-14T12:54:06.000Z pipelines (CINDER_KEEP_WORLD_LOAD): the world's load is over world_load_marked=100 world_load_kept=90 world_load_commit_checks=4 world_load_commit_check_us=120 world_load_cap_skips=0",
        *_sample_window_lines(mode, pid),
        *(extra_lines or []),
    ]
    (attempt / "stdout.log").write_bytes(("\n".join(lines) + "\n").encode("utf-8"))
    (attempt / "stderr.log").write_bytes(b"")

    csv_path = attempt / f"cpu-{pid}.csv"
    csv_path.write_text(
        "utc,cpu_s,ws_b,private_b\n"
        "2026-12-14T12:55:00.000000+00:00,10.0,1000000,2000000\n"
        "2026-12-14T12:56:00.000000+00:00,20.0,1200000,2500000\n",
        encoding="utf-8",
        newline="\n",
    )

    state = {
        "run": run_name,
        "attempt": 1,
        "trial": mode,
        "commit": commit,
        "pair": dict(pair),
        "seed": seed_sha,
        "experiments": list(experiments),
        "pid": pid,
        "exit": 0,
        "utc": utc,
        "started": started,
        "ended": ended,
        "priority": "AboveNormal",
        "sampler_exit": 0,
        "sampler_sha": slot.sha(csv_path),
    }

    # Build archive files using the exact production serializer with commit patched to match.
    fake_known = {"next": dict(pair), "seed": seed_sha}
    prev_commit = session.COMMIT
    session.COMMIT = commit
    try:
        session.archive(attempt, state, fake_known)
    finally:
        session.COMMIT = prev_commit

    state_sha = slot.sha(attempt / "state.json")
    result = {
        "run": run_name,
        "trial": mode,
        "experiments": list(experiments),
        "status": "exited_zero",
        "started": started,
        "ended": ended,
        "active_attempt": 1,
        "attempts": [
            {
                "attempt": 1,
                "pid": pid,
                "exit": 0,
                "status": "exited_zero",
                "state_sha": state_sha,
            }
        ],
    }
    session.write_json(run_dir / "result.json", result)
    return run_dir, slot.sha(run_dir / "result.json")


def make_historical_hang_log(done: int) -> list[str]:
    """Sanitized historical GPU hang log reproducing 0x887A0005/0x887A0006 at op 5."""
    return [
        "cinder build release, commit next-r1",
        "gpu AMD Radeon RX 7900 XT (vendor 0x1002), driver 32.0.32031.5009, 20464 MB VRAM",
        (
            f"host GPU failure: ExecuteCommandLists returned 0x887A0005; "
            f"device removed: (0x887A0006); "
            f'breadcrumbs (done/count, list) ["{done}/274 None"]; '
            f"a list stopped at command {done} of 274 (op 5); "
            f"command {done} (op 5): no marker"
        ),
        "launcher session: utc=20261214-141222-000 pid=9001 trial=control attempt=1 commit=next-r1 priority_requested=abovenormal priority_actual=AboveNormal exit=-2005270522",
    ]


def make_missing_footer_log() -> list[str]:
    """Sanitized historical log missing the launcher session footer."""
    return [
        "cinder build release, commit next-r1",
        "gpu AMD Radeon RX 7900 XT (vendor 0x1002), driver 32.0.32031.5009, 20464 MB VRAM",
        "2026-12-14T03:34:58.000Z in_world=true",
    ]


def make_clean_exit_log() -> list[str]:
    """Sanitized historical clean exit=0 log with complete launcher footer."""
    return [
        "cinder build release, commit next-r1",
        "gpu AMD Radeon RX 7900 XT (vendor 0x1002), driver 32.0.32031.5009, 20464 MB VRAM",
        "2026-12-14T18:15:32.000Z in_world=true",
        "launcher session: utc=20261214-181532-000 pid=9002 trial=control attempt=1 commit=next-r1 priority_requested=abovenormal priority_actual=AboveNormal exit=0",
    ]


def write_prior_risk_run(
    runs_dir: Path,
    run_name: str,
    *,
    ended: str,
    non_quad_keys: list[str],
    quad_keys: list[str],
    accepted: bool = True,
    tamper_state_sha: bool = False,
) -> Path:
    """Create a minimal verified run + report.json for `report.collect_prior_risks` tests."""
    run_dir = runs_dir / run_name
    attempt = run_dir / "attempt-1"
    attempt.mkdir(parents=True, exist_ok=True)
    state_path = attempt / "state.json"
    state_path.write_text(json.dumps({"run": run_name, "state": "archived"}), encoding="utf-8")
    state_sha = "0" * 64 if tamper_state_sha else slot.sha(state_path)
    attempts = [{"attempt": 1, "pid": 1234, "exit": 0, "status": "exited_zero", "state_sha": state_sha}]

    events = [
        {
            "pso": key,
            "generation": 1,
            "quad": False,
            "build_ms": 42.5,
            "wait_union_ms": 12.0,
            "title_lead_ms": 5.0,
            "listed": True,
            "warmed": False,
            "world_load": False,
            "cache_path": "uncached",
        }
        for key in non_quad_keys
    ] + [
        {
            "pso": key,
            "generation": 1,
            "quad": True,
            "build_ms": 18.0,
            "wait_union_ms": 4.0,
            "title_lead_ms": 2.0,
            "listed": True,
            "warmed": False,
            "world_load": False,
            "cache_path": "uncached",
        }
        for key in quad_keys
    ]
    res = {
        "run": run_name,
        "trial": "control",
        "status": "exited_zero",
        "started": "2026-12-14T12:53:17.337000+00:00",
        "ended": ended,
        "attempts": attempts,
    }
    rep = {
        "run": run_name,
        "accepted": accepted,
        "commit": "next-r1",
        "pair": {"runtime": "a" * 64, "build": "b" * 64},
        "info": {"adapter": "AMD Radeon RX 7900 XT", "driver": "32.0.32031.5009"},
        "attempts": attempts,
        "pso": {"events": events, "issues": []},
    }
    (run_dir / "result.json").write_text(json.dumps(res), encoding="utf-8")
    (run_dir / "report.json").write_text(json.dumps(rep), encoding="utf-8")
    return run_dir
