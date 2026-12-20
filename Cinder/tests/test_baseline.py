"""Offline unit and integration tests for Stage 0 baseline, cache audit, and comparability guards."""
from pathlib import Path
import json
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import baseline
import compare
import metrics
import report
import slot
from tests import _archived_fixtures as af
from tests import test_measurements as tm
from tests.test_timeline import window

ROOT = Path(__file__).resolve().parents[2]
LEGACY_RUNTIME_SHA = "64ed7d6daf2b5cc58ec86de0e738ca51981843d7fc082d4b0570cef3a1c1efad"


def _synthetic_report(
    run_name,
    *,
    commit="next-r4-visual",
    runtime="a" * 64,
    build="b" * 64,
    cache_phase="steady_warm",
    evidence_complete=True,
    has_heavy_compile=False,
    fps_us=33000,
    draws=10980,
    sizes=None,
    env=None,
    hold_to_world_ms=12000.0,
    checks=4,
    check_us=120,
    cap_skips=100,
    marked=256,
    scenario=None,
):
    ms_val = fps_us / 1000.0
    if sizes is None:
        sizes = {"2224x1248": 200}
    lines = ["pipelines: the world's load is over"]
    for w_idx in range(2):
        sec = 5 + w_idx * 5
        win_lines = [
            s.replace("10980 draws/frame", f"{draws} draws/frame")
            for s in window(sec=sec, mode="control")
        ]
        win_lines[0] = (
            f"2026-12-14T00:00:{sec:02d}.010000Z INFO host: times between presents over 100 frames: "
            f"shortest {ms_val:.1f} ms, median {ms_val:.1f}, 95th percentile {ms_val:.1f}, "
            f"99th {ms_val:.1f}, longest {ms_val:.1f}"
        )
        pos = next(i for i, s in enumerate(win_lines) if "times between" in s)
        size_pairs = ",".join(f"{k}:{v}" for k, v in sizes.items())
        # Keep per-window sample total=100 while using overall sizes keys via first key if simple
        win_size = next(iter(sizes))
        win_lines.insert(
            pos,
            f"next sample: pid=777 end_us={4000000 + w_idx * 5000000} count=100 "
            f"sizes=[{win_size}:100] overflow=0 resets=0 no_reactive=0 no_transparency=0 "
            f"intervals_us={[fps_us] * 100}",
        )
        lines.append(
            "next copy: frames=100 values=[[0, 0], [0, 0], [0, 0], [0, 0]] "
            "lists=0 signals=0 waits=0 unreached=0"
        )
        lines.extend(win_lines)
        _ = size_pairs

    parsed = tm.Measurements().parse(lines, "control")
    if env is None:
        env = {"LARP_ONE_QUEUE": "1", "LARP_KEEP_WORLD_LOAD": "1"}
    return dict(
        accepted=True,
        run=run_name,
        mode="control",
        commit=commit,
        pair=dict(runtime=runtime, build=build),
        seed="seed-sha",
        experiments=[],
        settings=dict(resolution="3840x2160", upscaler="fsr"),
        info=dict(adapter="AMD Radeon RX 7900 XT", driver="32.0.32029.2010"),
        sizes=dict(sizes),
        attempts=[dict(pid=777, exit=0, status="exited_zero", state_sha="0" * 64)],
        windows=parsed["windows"],
        interval_stats=parsed["interval_stats"],
        identity=dict(commit=commit, exe_sha256=runtime, env=env),
        cache_state=dict(
            cache_phase=cache_phase,
            manifest_state="loaded" if cache_phase == "steady_warm" else "stale_rebuilt",
            evidence_complete=evidence_complete,
            compile_evidence=dict(
                shader_misses=0 if not has_heavy_compile else 50,
                created_without_blob=0 if not has_heavy_compile else 50,
                menu_uncached_ms=0 if not has_heavy_compile else 1000,
                has_heavy_compile=has_heavy_compile,
            ),
        ),
        world_load=dict(
            hold_to_world_ms=hold_to_world_ms,
            world_load_marked=marked,
            world_load_kept=157,
            world_load_commit_checks=checks,
            world_load_commit_check_us=check_us,
            world_load_cap_skips=cap_skips,
        ),
        scenario=dict(scenario or {}),
    )


def _sanitized_legacy_play_log_lines():
    return [
        "larp           build release, commit next-r4-visual",
        f"exe            larp.exe 21878784 bytes, SHA-256 {LEGACY_RUNTIME_SHA}",
        "os             Windows 10.0 build 26300",
        "cpu            AMD Ryzen 5 5600 6-Core Processor, 12 logical processors",
        "memory         49060 MB of RAM; commit limit 82852 MB",
        "launch         no --console --execute 1 arguments for the title; LARP_KEEP_WORLD_LOAD=1 LARP_ONE_QUEUE=1 LARP_WAIT_SPIN_US=50",
        "settings       47 options set: resolution=3840x2160, upscaler=fsr, upscaler_mode=balanced",
        "the title's own values: object_detail_distance=1, grass_lod=1, small_cull_threshold=1",
        "gpu            AMD Radeon RX 7900 XT (vendor 0x1002, device 0x744c), driver 32.0.32029.2010, 20420 MB",
        "recording threads: 6 threads, base +1, active +2",
        "2026-12-16T10:00:00.000000Z INFO larp_gpu::pipeline::make: host pipeline workers: started workers=8",
        "2026-12-16T10:00:01.000000Z INFO larp_gpu::pipeline::manifest: pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed entries=84311 mode=On ms=25",
        "2026-12-16T10:00:10.000000Z INFO larp_gpu::host: safe entry: menu driver calls complete=true wall_ms=10500 calls=6387 slow=5 cached_ms=5200 uncached_ms=0 peak_ms=120",
        "2026-12-16T10:00:10.500000Z INFO larp_gpu::pipeline::make: pipelines: every queued one is made, the title gets its input made=84311 resident_graphics=3690 loaded_with_blob=6387 skipped_with_blob=77924 created_without_blob=0 manifest_skipped=77924 translating_s=19.0 waiting_for_translations_s=0.5 workers_making_s=58.0 blob_writer_queue_peak=0 shader_cache_hits=6333 shader_cache_misses=0",
        "2026-12-16T10:00:47.882300Z INFO larp_gpu::pipeline::make: pipelines (LARP_KEEP_WORLD_LOAD): the world's load is over world_load_kept=157 world_load_marked=256",
        "2026-12-16T10:00:47.882400Z INFO larp_gpu::pipeline::make: pipelines: the title's render phases are built queued_at_its_start=0 ms=0",
    ]


class Stage0MetricsAndBaselineTests(unittest.TestCase):
    def test_over_pct_and_slow_streaks_break_on_gaps_and_empty_windows(self):
        st = metrics.stats([30000] * 90 + [35000] * 10)
        self.assertEqual(st["over_ms"]["33.33"], 10)
        self.assertEqual(st["over_pct"]["33.33"], 10.0)
        self.assertEqual(st["over_pct"]["50"], 0.0)

        continuous = metrics.slow_streaks(
            [(0, [30000, 35000]), (1, [36000, 30000, 40000, 41000])],
            33.33,
        )
        self.assertEqual(continuous["streaks_ge2"], 2)
        self.assertEqual(continuous["max_streak"], 2)

        gapped = metrics.slow_streaks(
            [(0, [30000, 35000]), (2, [36000, 30000, 40000, 41000])],
            33.33,
        )
        self.assertEqual(gapped["streaks_ge2"], 1)
        self.assertEqual(gapped["max_streak"], 2)

        # Empty window between index 0 and 2 must break the slow streak (P2-02).
        empty_mid = metrics.slow_streaks(
            [(0, [35000]), (1, []), (2, [36000])],
            33.33,
        )
        self.assertEqual(empty_mid["streaks_ge2"], 0)
        self.assertEqual(empty_mid["max_streak"], 1)
        self.assertEqual(empty_mid["total_over"], 2)

    def test_attach_entry_initial_variants_and_describe_fallbacks(self):
        parsed = tm.Measurements().parse(tm.example("control"), "control")
        entry = parsed["interval_stats"]["entry_initial"]
        self.assertIsNotNone(entry)
        self.assertEqual(entry["samples"], 100)
        self.assertEqual(entry["window_count"], 1)
        self.assertEqual(entry["window_indices"], [0])
        self.assertIn("前6个完整统计窗", entry["definition"])

        # Window 0 precedes world entry (menu), windows 1 and 2 follow world entry -> 2 entry_initial windows [1, 2].
        lines = []
        for idx in range(3):
            sec = 5 + idx * 5
            if idx == 1:
                lines.append("pipelines: the world's load is over")
            w = window(sec=sec, mode="control")
            w[0] = (
                f"2026-12-14T00:00:{sec:02d}.010000Z INFO host: times between presents over 100 frames: "
                "shortest 25.0 ms, median 25.0, 95th percentile 25.0, 99th 25.0, longest 25.0"
            )
            if idx == 0:
                w = [s.replace("in_world=true", "in_world=false") for s in w]
            pos = next(i for i, s in enumerate(w) if "times between" in s)
            w.insert(
                pos,
                f"next sample: pid=777 end_us={4000000 + idx * 5000000} count=100 "
                f"sizes=[2224x1248:100] overflow=0 resets=0 no_reactive=0 no_transparency=0 "
                f"intervals_us={[25000] * 100}",
            )
            lines.append("next copy: frames=100 values=[[0, 0], [0, 0], [0, 0], [0, 0]] lists=0 signals=0 waits=0 unreached=0")
            lines.extend(w)
        multi = tm.Measurements().parse(lines, "control")
        self.assertEqual(multi["interval_stats"]["entry_initial"]["window_count"], 2)
        self.assertEqual(multi["interval_stats"]["entry_initial"]["window_indices"], [1, 2])

        # describe() handles partial consecutive_slow dict without KeyError (P2-02).
        partial_entry = dict(entry, consecutive_slow={"33.33": {"total_over": 3}})
        md = report.describe(
            dict(
                commit="next-r4-visual",
                mode="control",
                pid=777,
                run="demo",
                raised_threads=[1],
                attempts=[1],
                info=dict(adapter="AMD", driver="1.0", menu=[dict(wall_ms=100)]),
                sizes={"2224x1248": 100},
                interval_stats=dict(parsed["interval_stats"], entry_initial=partial_entry),
                windows=[],
                pso=dict(events=[], wait_union_ms=None),
                warnings=[],
            )
        )
        self.assertIn("入场首段", md)
        self.assertIn("99.00% / —", md)

    def test_inspect_log_parses_sanitized_legacy_fixture_and_z_utc(self):
        audit = baseline.inspect_log(_sanitized_legacy_play_log_lines())
        ident = audit["identity"]
        self.assertEqual(ident["exe_sha256"], LEGACY_RUNTIME_SHA)
        self.assertEqual(ident["driver"], "32.0.32029.2010")
        self.assertEqual(ident["recording_threads"], 6)
        self.assertTrue(ident["title_defaults_ok"])

        cs = audit["cache_state"]
        self.assertEqual(cs["vsh1_shader_cache"]["hits"], 6333)
        self.assertEqual(cs["vsh1_shader_cache"]["misses"], 0)
        self.assertEqual(cs["warm_manifest"]["status"], "loaded")
        self.assertEqual(cs["warm_manifest"]["entries"], 84311)
        self.assertTrue(cs["evidence_complete"])
        self.assertEqual(cs["cache_phase"], "steady_warm")

        wl = audit["world_load"]
        self.assertEqual(wl["world_load_marked"], 256)
        self.assertEqual(wl["world_load_kept"], 157)
        self.assertIsNone(wl["world_load_commit_checks"])
        self.assertAlmostEqual(wl["hold_to_world_ms"], 37382.3, places=1)
        self.assertEqual(baseline._parse_utc_iso("2026-12-16T10:00:10.500000Z").tzinfo.utcoffset(None).total_seconds(), 0)

    def test_inspect_log_cache_phase_and_incomplete_evidence_guards(self):
        base_header = [
            "larp           build release, commit next-r4-visual",
            "exe            larp.exe 100 bytes, SHA-256 " + "1" * 64,
            "gpu            AMD Radeon RX 7900 XT (vendor 0x1002, device 0x744c), driver 32.0.32029.2010, 20420 MB",
        ]
        # 1. stale_rebuilt with 0 compiles -> manifest_rebuild (complete evidence)
        stale_zero = baseline.inspect_log(base_header + [
            "2026-12-16T13:24:51.929Z INFO larp_gpu::pipeline::manifest: pipeline warm manifest: made under another build, driver or another setting a pipeline depends on; not used, written anew mode=On ms=12",
            "2026-12-16T13:25:04.068Z INFO larp_gpu::pipeline::make: pipelines: every queued one is made, the title gets its input made=100 resident_graphics=10 loaded_with_blob=10 skipped_with_blob=90 created_without_blob=0 manifest_skipped=0 translating_s=1.0 waiting_for_translations_s=0.1 workers_making_s=2.0 shader_cache_hits=10 shader_cache_misses=0",
            "2026-12-16T13:25:41.451Z INFO larp_gpu::pipeline::make: pipelines (LARP_KEEP_WORLD_LOAD): the world's load is over world_load_kept=157 world_load_marked=256 world_load_commit_checks=4 world_load_commit_check_us=120 world_load_cap_skips=84",
        ])
        self.assertEqual(stale_zero["cache_state"]["cache_phase"], "manifest_rebuild")
        self.assertFalse(stale_zero["cache_state"]["compile_evidence"]["has_heavy_compile"])
        self.assertTrue(stale_zero["cache_state"]["evidence_complete"])
        self.assertEqual(stale_zero["world_load"]["world_load_commit_checks"], 4)

        # 2. stale_rebuilt WITH heavy compile -> manifest_rebuild_compile (distinguished from 0-compile rebuild)
        stale_compile = baseline.inspect_log(base_header + [
            "2026-12-16T13:24:51.929Z INFO larp_gpu::pipeline::manifest: pipeline warm manifest: made under another build, driver or another setting a pipeline depends on; not used, written anew mode=On ms=12",
            "2026-12-16T13:25:04.068Z INFO larp_gpu::pipeline::make: pipelines: every queued one is made, the title gets its input made=100 resident_graphics=10 loaded_with_blob=10 skipped_with_blob=10 created_without_blob=80 manifest_skipped=0 shader_cache_hits=10 shader_cache_misses=50",
        ])
        self.assertEqual(stale_compile["cache_state"]["cache_phase"], "manifest_rebuild_compile")
        self.assertTrue(stale_compile["cache_state"]["compile_evidence"]["has_heavy_compile"])

        # 3. Missing manifest line + explicit heavy compile -> cold_compile + evidence_complete=False (P1-08 #1)
        missing_manifest_compile = baseline.inspect_log(base_header + [
            "2026-12-16T13:25:04.068Z INFO larp_gpu::pipeline::make: pipelines: every queued one is made, the title gets its input made=58320 resident_graphics=10 loaded_with_blob=0 skipped_with_blob=0 created_without_blob=58320 manifest_skipped=0 shader_cache_hits=0 shader_cache_misses=8571",
        ])
        self.assertEqual(missing_manifest_compile["cache_state"]["cache_phase"], "cold_compile")
        self.assertFalse(missing_manifest_compile["cache_state"]["evidence_complete"])

        # 4. Loaded manifest missing created_without_blob and misses -> unknown (never partial_warm, P1-08 #2)
        incomplete_loaded = baseline.inspect_log(base_header + [
            "2026-12-16T13:24:51.929Z INFO larp_gpu::pipeline::manifest: pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed entries=1 mode=On ms=1",
            "2026-12-16T13:25:04.068Z INFO larp_gpu::pipeline::make: pipelines: every queued one is made, the title gets its input made=10",
        ])
        self.assertEqual(incomplete_loaded["cache_state"]["cache_phase"], "unknown")
        self.assertFalse(incomplete_loaded["cache_state"]["evidence_complete"])

    def test_compare_aa_and_build_ab_strict_evidence_guards(self):
        scen = dict(save="s1", route="downtown", weather="clear", capture_window="0-180s")
        a1 = _synthetic_report("run-a1", runtime="1" * 64, build="2" * 64, scenario=scen)
        a2 = _synthetic_report("run-a2", runtime="1" * 64, build="2" * 64, scenario=scen)
        b1 = _synthetic_report("run-b1", commit="next-r4-6845", runtime="3" * 64, build="4" * 64, scenario=scen)

        aa_res = compare.compare(a1, a2, kind="aa")
        self.assertEqual(aa_res["comparison_kind"], "aa_repeat")
        self.assertTrue(aa_res["scenario_verified"])

        ab_res = compare.compare(a1, b1, kind="build_ab")
        self.assertEqual(ab_res["comparison_kind"], "build_ab")
        self.assertTrue(ab_res["identity_diff"]["commit"]["changed"])

        # AA rejects differing commits or EXEs; build_ab rejects identical build/commit/runtime (P1-07).
        with self.assertRaises(ValueError):
            compare.compare(a1, b1, kind="aa")
        with self.assertRaises(ValueError):
            compare.compare(a1, a2, kind="build_ab")

        # Reject missing identity/cache_state/env on BOTH sides (P1-07 counterexample).
        bare_a = dict(a1)
        bare_b = dict(b1)
        del bare_a["identity"], bare_a["cache_state"], bare_b["identity"], bare_b["cache_state"]
        with self.assertRaises(ValueError):
            compare.compare(bare_a, bare_b, kind="build_ab")
        with self.assertRaises(ValueError):
            compare.compare(bare_a, dict(a2, identity=None, cache_state=None), kind="aa")

        # Reject exe_sha256 != pair.runtime, incomplete cache evidence, heavy compile mismatch, scenario conflict.
        mismatch_exe = _synthetic_report("bad-exe", commit="next-r4-6845", runtime="3" * 64, build="4" * 64)
        mismatch_exe["identity"]["exe_sha256"] = "9" * 64
        for bad in (
            mismatch_exe,
            _synthetic_report("bad-ev", commit="next-r4-6845", runtime="3" * 64, build="4" * 64, evidence_complete=False),
            _synthetic_report("bad-compile", commit="next-r4-6845", runtime="3" * 64, build="4" * 64, has_heavy_compile=True),
            _synthetic_report("bad-env", commit="next-r4-6845", runtime="3" * 64, build="4" * 64, env={"LARP_ONE_QUEUE": "0"}),
            _synthetic_report("bad-scen", commit="next-r4-6845", runtime="3" * 64, build="4" * 64, scenario=dict(scen, route="airport")),
        ):
            with self.assertRaises(ValueError):
                compare.compare(a1, bad, kind="build_ab")

    def test_compare_groups_rejects_counterexamples_and_assesses_independently(self):
        scen = dict(save="s1", route="downtown", weather="clear", capture_window="0-180s")
        a3 = [_synthetic_report(f"a-{i}", fps_us=u, scenario=scen) for i, u in enumerate((33000, 33500, 34000))]
        b_clear = [
            _synthetic_report(
                f"bc-{i}",
                commit="next-r4-6845",
                runtime="3" * 64,
                build="4" * 64,
                fps_us=u,
                hold_to_world_ms=8000.0,
                checks=4,
                scenario=scen,
            )
            for i, u in enumerate((27500, 28000, 28500))
        ]

        # P1-04: different FSR sizes or disjoint draw-load buckets must be rejected!
        b_bad_size = [
            _synthetic_report(f"bs-{i}", commit="b", runtime="3" * 64, build="4" * 64, sizes={"999x999": 200}, scenario=scen)
            for i in range(3)
        ]
        with self.assertRaises(ValueError):
            compare.compare(a3[0], b_bad_size[0], kind="build_ab")
        with self.assertRaises(ValueError):
            baseline.compare_groups(a3, b_bad_size)

        a_low_draws = [_synthetic_report(f"al-{i}", draws=3500, scenario=scen) for i in range(3)]
        b_high_draws = [_synthetic_report(f"bh-{i}", commit="b", runtime="3" * 64, build="4" * 64, draws=10500, scenario=scen) for i in range(3)]
        with self.assertRaises(ValueError):
            baseline.compare_groups(a_low_draws, b_high_draws)

        # P1-05: cross-group duplicate run rejected; min_samples < 3 rejected in formal mode; scalar aa_spread rejected.
        with self.assertRaises(ValueError):
            baseline.compare_groups(a3, a3)
        with self.assertRaises(ValueError):
            baseline.compare_groups(a3[:2], b_clear[:2], min_samples=2)
        with self.assertRaises(ValueError):
            baseline.compare_groups(a3, b_clear, aa_spread=2.0)

        # P1-05: emptied interval_stats across all reports must yield missing_metrics, never signal_observed!
        a_empty = [dict(r, interval_stats={}) for r in a3]
        b_empty = [dict(r, interval_stats={}) for r in b_clear]
        res_missing = baseline.compare_groups(a_empty, b_empty)
        self.assertEqual(res_missing["verdict"], "missing_metrics")

        # P1-05: 3 reports per group where ONLY 1 report has heavy data -> heavy insufficient (must not drive verdict).
        a_partial_heavy = [
            dict(a3[0]),
            dict(a3[1], interval_stats={k: v for k, v in a3[1]["interval_stats"].items() if k != "heavy"}),
            dict(a3[2], interval_stats={k: v for k, v in a3[2]["interval_stats"].items() if k != "heavy"}),
        ]
        # Remove windows from world bucket test? No, world/raised remain sufficient while heavy is insufficient.
        res_partial_heavy = baseline.compare_groups(a_partial_heavy, b_clear)
        self.assertFalse(res_partial_heavy["phase_deltas"]["heavy"]["fps"]["sufficient"])
        self.assertTrue(any("heavy.fps" in s for s in res_partial_heavy["assessments"]["effective_samples"]["insufficient_items"]))

        # P1-06 & P1-08: per-metric dict aa_spread separates driving vs world_load vs stage1_correctness.
        spread_dict = {
            "world.fps": 1.0,
            "raised.fps": 1.0,
            "heavy.fps": 1.0,
            "load_10000.ms": 1.5,
            "entry_initial.fps": 10.0,
            "entry_initial.p95_ms": 10.0,
            "entry_initial.p99_ms": 10.0,
            "world_load.hold_to_world_ms": 5000.0,
        }
        res_clear = baseline.compare_groups(a3, b_clear, aa_spread=spread_dict)
        self.assertEqual(res_clear["verdict"], "signal_observed")
        self.assertEqual(res_clear["qualification"], "formal_eligible")
        self.assertEqual(res_clear["assessments"]["driving_performance"]["status"], "improved")
        self.assertEqual(res_clear["assessments"]["world_load_performance"]["status"], "undetermined")
        self.assertEqual(res_clear["assessments"]["stage1_correctness"]["status"], "verified_bound")
        s_ge2 = res_clear["load_bucket_deltas"]["10000"]["streaks_ge2"]
        s_max = res_clear["load_bucket_deltas"]["10000"]["max_streak"]
        self.assertIsNotNone(s_ge2)
        self.assertIsNotNone(s_max)
        self.assertTrue(s_ge2["sufficient"])
        self.assertTrue(s_max["sufficient"])
        self.assertEqual((s_ge2["a_median"], s_ge2["b_median"]), (1.0, 0.0))
        self.assertEqual((s_max["a_median"], s_max["b_median"]), (200.0, 0.0))

        # Conversely, a world-load timing gain alone marks world_load_performance improved while driving remains undetermined.
        b_load_only = [
            _synthetic_report(
                f"bl-{i}",
                commit="next-r4-6845",
                runtime="3" * 64,
                build="4" * 64,
                fps_us=33500,
                hold_to_world_ms=4000.0,
                checks=4,
                scenario=scen,
            )
            for i in range(3)
        ]
        res_load_only = baseline.compare_groups(a3, b_load_only, aa_spread=spread_dict)
        self.assertEqual(res_load_only["verdict"], "signal_observed")
        self.assertEqual(res_load_only["assessments"]["driving_performance"]["status"], "undetermined")
        self.assertEqual(res_load_only["assessments"]["world_load_performance"]["status"], "improved")

        # Missing scenario evidence downgrades qualification to preliminary_screening; medians within A/A spread -> undetermined.
        a_noscen = [_synthetic_report(f"an-{i}", fps_us=u) for i, u in enumerate((33000, 33500, 34000))]
        b_noscen = [_synthetic_report(f"bn-{i}", commit="b", runtime="3" * 64, build="4" * 64, fps_us=u) for i, u in enumerate((33100, 33500, 33900))]
        res_noise = baseline.compare_groups(a_noscen, b_noscen, aa_spread={"world.fps": 1.0})
        self.assertEqual(res_noise["verdict"], "undetermined")
        self.assertEqual(res_noise["qualification"], "preliminary_screening")

    def test_real_archived_runs_validate_and_pair_via_build_ab_cli(self):
        real_r1 = ROOT / "Cinder/runs/20261215-021149-688-3f0df1a8-card"
        real_r2 = ROOT / "Cinder/runs/20261215-032648-770-e1ca3ce4-card"
        if (real_r1 / "result.json").is_file() and (real_r2 / "result.json").is_file():
            run_r1, run_r2 = real_r1, real_r2
            rep_r1 = report.validate(run_r1)
            rep_r2 = report.validate(run_r2)
            self.assertTrue(rep_r1["cache_state"]["evidence_complete"])
            self.assertTrue(rep_r2["cache_state"]["evidence_complete"])
            self.assertEqual(rep_r1["cache_state"]["cache_phase"], "steady_warm")
            self.assertEqual(rep_r2["cache_state"]["cache_phase"], "steady_warm")

            ab = compare.compare(rep_r1, rep_r2, kind="build_ab")
            self.assertEqual(ab["comparison_kind"], "build_ab")
            self.assertTrue(ab["identity_diff"]["commit"]["changed"])
            self.assertFalse(ab["scenario_verified"])

            proc = subprocess.run(
                [sys.executable, "-E", "-s", "-B", "-X", "utf8", str(ROOT / "Cinder/tools/compare.py"), str(run_r1), str(run_r2), "--kind", "build_ab"],
                cwd=str(ROOT / "Cinder"),
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertIn('"comparison_kind": "build_ab"', proc.stdout)
            return

        # Self-contained fixture path for clean checkouts where git-ignored Cinder/runs/ is absent.
        base_manifest = slot.manifest()
        seed_sha = base_manifest["seed"]
        pair_r1 = {"runtime": "1" * 64, "build": "2" * 64}
        pair_r2 = {"runtime": "3" * 64, "build": "4" * 64}
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            run_r1, sha_r1 = af.build_archived_run(
                tmp_dir,
                "20261215-021149-688-3f0df1a8-card",
                mode="card",
                commit="next-r1",
                pair=pair_r1,
                seed_sha=seed_sha,
                utc="20261215-021149-688",
                started="2026-12-15T02:11:49.688000+00:00",
                ended="2026-12-15T02:16:00.000000+00:00",
            )
            run_r2, sha_r2 = af.build_archived_run(
                tmp_dir,
                "20261215-032648-770-e1ca3ce4-card",
                mode="card",
                commit="next-r2",
                pair=pair_r2,
                seed_sha=seed_sha,
                utc="20261215-032648-770",
                started="2026-12-15T03:26:48.770000+00:00",
                ended="2026-12-15T03:31:00.000000+00:00",
            )
            fixture_manifest = dict(
                base_manifest,
                archived={
                    run_r1.name: {"commit": "next-r1", "pair": pair_r1, "result_sha": sha_r1},
                    run_r2.name: {"commit": "next-r2", "pair": pair_r2, "result_sha": sha_r2},
                },
            )
            with patch.object(slot, "manifest", return_value=fixture_manifest):
                rep_r1 = report.validate(run_r1)
                rep_r2 = report.validate(run_r2)
                self.assertTrue(rep_r1["cache_state"]["evidence_complete"])
                self.assertTrue(rep_r2["cache_state"]["evidence_complete"])
                self.assertEqual(rep_r1["cache_state"]["cache_phase"], "steady_warm")
                self.assertEqual(rep_r2["cache_state"]["cache_phase"], "steady_warm")

                ab = compare.compare(rep_r1, rep_r2, known=fixture_manifest, kind="build_ab")
                self.assertEqual(ab["comparison_kind"], "build_ab")
                self.assertTrue(ab["identity_diff"]["commit"]["changed"])
                self.assertFalse(ab["scenario_verified"])

            manifest_file = tmp_dir / "manifest.json"
            manifest_file.write_text(json.dumps(fixture_manifest), encoding="utf-8")
            cli_driver = (
                "import json, runpy, sys\n"
                "from pathlib import Path\n"
                "home = Path(sys.argv[1])\n"
                "sys.path.insert(0, str(home))\n"
                "sys.path.insert(0, str(home / 'tools'))\n"
                "import slot\n"
                "m = json.loads(Path(sys.argv[2]).read_text(encoding='utf-8'))\n"
                "slot.manifest = lambda: m\n"
                "sys.argv = [str(home / 'tools/compare.py'), *sys.argv[3:]]\n"
                "runpy.run_path(str(home / 'tools/compare.py'), run_name='__main__')\n"
            )
            proc = subprocess.run(
                [
                    sys.executable, "-E", "-s", "-B", "-X", "utf8", "-c", cli_driver,
                    str(ROOT / "Cinder"), str(manifest_file), str(run_r1), str(run_r2), "--kind", "build_ab",
                ],
                cwd=str(ROOT / "Cinder"),
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertIn('"comparison_kind": "build_ab"', proc.stdout)
