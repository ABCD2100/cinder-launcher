import csv
import json
import unittest

import timeline as t
from review.g01 import history


WORLD = "pipelines: the world's load is over"
PRIORITY = "record priority: previous window (requested) raised=true failed=false eligible=true next=true in_world=true"
SETUP = "gpu1 setup: frames=100 device=0 heap=0 buffer=0 map=0 lost_marks=0 unread_layers=0"
Q0 = ("gpu1 queue: frames=100 queue=0 status=ok hz=1000 landed=1 discarded=4 unmarked=3 "
      "valid=1 missing=0 invalid=0 truncated=0 kinds=3 index=1/200 position=1/0 tlas=1/100 "
      "copies=na builds=na fsr=na mip=na texture=na")
Q1 = ("gpu1 queue: frames=100 queue=1 status=idle hz=0 landed=0 discarded=0 unmarked=0 "
      "valid=0 missing=0 invalid=0 truncated=0 kinds=0 index=na position=na tlas=na "
      "copies=na builds=na fsr=na mip=na texture=na")
CARD = ("the card's time by what ran (CINDER_CARD_TIMES), per frame over 100 frames: "
        "graphics queue 3.00 ms in 3 kinds, compute queue 0.00 ms in 0 kinds, 0.0 marks not taken")
UPLOAD = "cpu5 upload: frames=100 submissions=12 " + " ".join(k+"=0.5000" for k in t.cpu5.STAGES)
WORK = "cpu5 work: frames=100 " + " ".join(k+"=2" for k in t.cpu5.WORK)
CACHE = "cpu5 cache window: frames=100"
SLOT = ("cpu5 cache: frames=100 slot=0 tid=12 hits=8 misses=2 inserted=1 samples=2 read_ns=40 "
        "shadow=1 shadow_new=0 shadow_samples=0 shadow_ns=0 resets=1 reset_samples=1 reset_ns=0")


def second(sec, frames, count):
    at = f"2026-12-14T00:00:{sec:02d}"
    commands = frames * count
    totals = (f"{at}.000000Z INFO {t.COPY} frames={frames}.0 watch_calls=0 requested_copies={commands} "
              f"copy_commands={commands} copied_bytes={commands * 1000000} used_bytes=None budget_bytes=None")
    details = (f"{at}.000001Z INFO the copy queue per frame: copies sent (MB) of the fed graphics heap "
               f"{count}.0 ({count}.00), of buffer objects 0.0 (0.00), of taken buffers 0.0 (0.00), "
               "of pieces 0.0 (0.00); 1.0 lists, 1.0 fence signals; host submissions put behind it "
               "1.0, of them 1.0 it had not reached")
    return [totals, details]


def window(sec=5, mode="control"):
    lines = [
        f"2026-12-14T00:00:{sec:02d}.010000Z INFO host: times between presents over 100 frames: "
        "shortest 23.1 ms, median 39.1, 95th percentile 44.8, 99th 50.6, longest 58.8",
        "refresh window: frames=100 batches=0.00 jobs=0.0 wall_ms=0.000 pool_submit_wait_ms=0.000 pool_land_wait_ms=0.000",
        "submit window: frames=100 uploads_ms=3.0",
        "cpu window: frames=100 idle_submit_ms=0.2 idle_other_ms=1.2 watched=100 dropped_total=1 indirect_total=2",
        "host: 25.0 fps, 40.0 ms/frame (5.0 ms preparing: copies 0.1 ms 0.3 MB; 0.0 ms on the GPU; "
        "0.0 ms copying back 0.0 MB), 10980 draws/frame; dropped per frame: 0 without a host pipeline "
        "(0 being made), 0 indirect executions",
        PRIORITY,
    ]
    if mode == "upload":
        lines[3:3] = [UPLOAD, WORK]
    elif mode == "cache":
        lines[3:3] = [CACHE, SLOT]
    elif mode == "card":
        lines = second(sec - 3, 20, 1) + second(sec, 80, 4) + lines + [SETUP, Q0, Q1, CARD]
    return lines


class Checks(unittest.TestCase):
    def test_markers_are_manual_observations(self):
        self.assertEqual(t.frame_markers(["input_us=30", "frame marker: Ctrl+F1 input_us=456",
                                          "frame marker: Ctrl+F1 input_us=unknown"]),
                         [dict(line=2, input_us=456)])

    def test_driver_builds_are_not_draw_waits(self):
        key = 'a' * 32
        data = t.pipeline_delays([
            f'pipeline: slow creation in play uncached_driver_ms=10044.27 pso={key}',
            f'pipeline: a draw or dispatch waited for its pipeline in play ms=2672 pso={key}',
            'pipeline: slow creation in play uncached_driver_ms=500 pso=bad',
            f'pipeline: a draw or dispatch waited for its pipeline in play other_ms=5 pso={key}',
        ])
        self.assertEqual(data['logged_draw_waits'], [dict(line=2, pso=key, ms=2672)])
        self.assertEqual(data['slow_uncached_builds'], [dict(line=1, pso=key, ms=10044.27)])

    def reject(self, lines, mode="control"):
        with self.assertRaises(ValueError):
            t.analyze(lines, mode, strict=True)
        fragment = t.analyze(lines, mode)
        self.assertTrue(fragment["errors"])
        json.dumps(fragment, allow_nan=False)
        return fragment

    def test_modes_newlines_ansi_and_scope(self):
        for mode in ("control", "pso", "card", "upload", "cache"):
            lines = ["larp build other, commit unknown", WORLD, "", *window(mode=mode), "launcher session: exit=73"]
            with self.subTest(mode=mode):
                result = t.analyze(lines, mode, True)
                self.assertEqual(result, t.analyze(["\033[1m" + s + "\033[0m\r\n" for s in lines], mode, True))
                self.assertEqual(result, json.loads(json.dumps(result, allow_nan=False)))
                self.assertEqual(result["probe"], "control" if mode == "pso" else mode)
                self.assertEqual(result["summary"]["raised"]["indirect_total"], 2)
                self.assertNotIn("unknown", result["windows"][0]["source_lines"])
        with self.assertRaises(ValueError):
            t.analyze([WORLD, *window()], "bogus", strict=True)
        self.reject([])
        self.reject(window())
        self.reject([WORLD, WORLD, *window()])

    def test_first_use_retains_intentional_exclusions_without_changing_old_totals(self):
        for extra in ("", " first_left_out=1"):
            sample = "pipeline: first use window first_failed=2" + extra
            lines = [WORLD, *window()[:-1], sample, PRIORITY]
            first = t.analyze(lines, "control", True)["windows"][0]["first_use"]
            self.assertEqual(first["first_failed"], 2)
            self.assertEqual(first.get("first_left_out"), 1 if extra else None)

    def test_mixed_or_absent_probes(self):
        for selected in ("control", "pso", "card", "upload", "cache"):
            for actual in ("control", "card", "upload", "cache"):
                if actual != ("control" if selected == "pso" else selected):
                    with self.subTest(selected=selected, actual=actual):
                        self.reject([WORLD, *window(mode=actual)], selected)
        for label in (SETUP, Q0, CARD, SLOT, WORK, UPLOAD):
            self.reject([label, WORLD, *window()])
            self.reject([WORLD, *window(), label])
        self.reject([WORLD, *window(mode="upload"), *window(10)], "upload")
        self.reject([WORLD, *window(mode="card"), WORK], "card")

    def test_required_reports_denominators_duplicates(self):
        for mode in ("card", "upload", "cache"):
            base = [WORLD, *window(mode=mode), *window(10, mode)]
            for i, line in enumerate(base[1:1 + len(window(mode=mode))], 1):
                with self.subTest(mode=mode, i=i):
                    self.reject(base[:i] + [line] + base[i:], mode)
                    if line != SLOT:  # An empty header is valid for inactive cache threads.
                        self.reject(base[:i] + base[i+1:], mode)
                    if "frames=100" in line or "over 100 frames" in line:
                        bad = line.replace("frames=100", "frames=99").replace("over 100 frames", "over 99 frames")
                        self.reject(base[:i] + [bad] + base[i+1:], mode)

    def test_bad_core_measurements_and_partial_recovery(self):
        for old, bad in (("watched=100", "watched=99"), ("watched=100", "watched=100 watched=100"),
                         ("uploads_ms=3.0", "uploads_ms=NaN"), ("idle_submit_ms=0.2", "idle_submit_ms=na"),
                         ("dropped_total=1", "dropped_total=1.5"), ("indirect_total=2", "indirect_total=-1"),
                         ("over 100", "over 0"), ("over 100", "over " + "9"*350), ("39.1", "56.0"),
                         ("10980 draws", "-1 draws"), ("40.0 ms/frame", "0.0 ms/frame"),
                         ("failed=false", "failed=true"), ("00:00:05", "00:00:11")):
            with self.subTest(field=old, bad=bad):
                self.reject([WORLD, *(x.replace(old, bad) for x in window()), *window(10)])
        self.reject([WORLD, *window(), *window()])
        self.reject([WORLD, *(x.replace("10980 draws", "2999 draws") for x in window())])
        bad = [x for x in window() if t.CPU not in x]
        r = self.reject([WORLD, *bad, *window(10)])
        self.assertEqual(len(r["windows"]), 2)
        self.assertEqual(r["summary"]["world"]["frames"], 100)
        self.assertEqual(r["coverage"]["valid_fraction"], 0.5)
        self.assertEqual(r["windows"][0]["worst"], 58.8)
        self.assertEqual(r["anomalous_lines"], [2])

    def test_copy_weighting_raw_lines_tail_and_zero(self):
        lines = [WORLD, *window(mode="card"), *window(10, "card"), *second(11, 34, 7)]
        result = t.analyze(lines, "card", True)
        a, b = result["windows"]
        self.assertEqual((a["start_line"], a["end_line"], b["start_line"], b["end_line"]), (1, 6, 7, 20))
        self.assertEqual([s["line"] for s in a["copy"]["seconds"]], [2, 4])
        self.assertEqual([s["line"] for s in b["copy"]["seconds"]], [16, 18])
        self.assertEqual(a["copy"]["totals"]["copy_commands"], 340)
        self.assertEqual(a["copy"]["per_frame"]["heap_count"], 3.4)
        self.assertEqual(result["summary"]["world"]["copy"]["totals"]["copied_bytes"], 680000000)
        self.assertEqual(result["tail_copy_seconds"][0]["frames"], 34)
        # A missing class line is allowed only for a known, empty raw total.
        zero = [WORLD, second(4, 100, 0)[0], *window(mode="card")[4:]]
        per = t.analyze(zero, "card", True)["windows"][0]["copy"]["per_frame"]
        self.assertEqual(per["heap_count"], 0)
        self.assertIsNone(per["heap_pct"])
        self.assertIsNone(per["signals"])

    def test_copy_displaced_and_damaged(self):
        original = window(mode="card")
        for old, bad in (("frames=20.0", "frames=19.0"), ("frames=20.0", "frames=20.5"),
                         ("heap 1.0", "heap 2.0"), ("1.00)", "2.00)"), ("copied_bytes=20000000", "copied_bytes=-2"),
                         ("00:00:02", "00:00:06"), ("00:00:02", "00:00:05"),
                         ("copy_commands=20", "copy_commands=18446744073709551616")):
            with self.subTest(bad=bad):
                self.reject([WORLD, *(x.replace(old, bad) for x in original)], "card")
        self.reject([WORLD, *original[2:], *original[:2]], "card")
        self.reject([WORLD, *original, *second(5, 1, 1)], "card")

    def test_stage_denominators_queue_identity_and_coverage(self):
        first = window(mode="card")
        second_window = [x.replace("hz=1000", "hz=2000").replace("tlas=1/100", "tlas=na")
                         for x in window(10, "card")]
        r = t.analyze([WORLD, *first, *second_window], "card", True)
        stages = r["summary"]["world"]["queues"][0]["stages"]
        self.assertEqual(stages["index"]["ms_per_frame"], 1.5)
        self.assertEqual(stages["position"]["ms_per_frame"], 0)
        self.assertIsNone(stages["texture"]["ms_per_frame"])
        self.assertEqual(stages["tlas"]["frames"], 100)
        self.assertEqual(stages["tlas"]["ms_per_frame"], 1)
        self.assertIsNone(r["summary"]["world"]["queues"][0]["gap_ms"]["ms_per_frame"])
        self.assertEqual(r["coverage"]["queues"][0]["landed"], 2)
        self.assertEqual(r["coverage"]["queues"][0]["discarded"], 8)
        self.assertEqual(r["coverage"]["queues"][0]["unmarked"], 6)
        self.assertIsNone(r["coverage"]["queues"][1]["valid_fraction"])
        other = Q0.replace("queue=0", "queue=1").replace("hz=1000", "hz=2000")
        r = t.analyze([WORLD, *first[:-3], other, Q0,
                       CARD.replace("0.00 ms in 0", "1.50 ms in 3") +
                       "; between lists (compute queue) 2.100 (0.1, 2.100)"], "card", True)
        graphics, compute = r["windows"][0]["gpu"]["queues"]
        self.assertEqual(compute["queue"], 1)
        self.assertEqual(compute["stages"]["index"]["ms_per_frame"], 1)
        self.assertEqual(graphics["stages"]["index"]["ms_per_frame"], 2)
        self.assertEqual(compute["gap_ms"], 2.1)
        self.assertIsNone(graphics["gap_ms"])

    def test_invalid_gpu_timestamps_do_not_dilute_good_windows(self):
        for old, bad in (("heap=0", "heap=1"), ("map=0", "map=1"), ("device=0", "device=1"),
                         ("buffer=0", "buffer=1"), ("lost_marks=0", "lost_marks=1"),
                         ("status=ok hz=1000", "status=no_clock hz=0"),
                         ("status=ok", "status=overflow"), ("status=ok", "status=unavailable")):
            with self.subTest(bad=bad):
                r = self.reject([WORLD, *(x.replace(old, bad) for x in window(mode="card")),
                                 *window(10, "card")], "card")
                self.assertEqual(r["summary"]["world"]["frames"], 100)
                self.assertIsNone(r["windows"][0]["gpu"]["queues"][0]["stages"]["index"]["ms_per_frame"])
        for reason in ("missing", "invalid", "truncated"):
            bad = Q0.replace("status=ok", "status=partial").replace("landed=1", "landed=2")
            bad = bad.replace(reason + "=0", reason + "=1")
            r = self.reject([WORLD, *window(mode="card")[:-3], bad, Q1, CARD], "card")
            self.assertEqual(r["coverage"]["queues"][0]["valid_fraction"], 0.5)
            self.assertEqual(r["coverage"]["queues"][0][reason], 1)
        for bad in (Q1, Q0.replace("1/200", "0/200"), Q0.replace("hz=1000", "hz=0"),
                    Q0.replace("1/200", "1/18446744073709551616"), Q0.replace("valid=1", "valid=0"),
                    Q0.replace("texture=na", "position=na"), Q0.replace("kinds=3", "kinds=4")):
            self.reject([WORLD, *window(mode="card")[:-3], bad, Q1, CARD], "card")
        r = self.reject([WORLD, "gpu1 timestamp setup failed: stage=query_heap reason=0x8007000e",
                         *window(mode="card")], "card")
        self.assertEqual(r["setup_failures"][0]["reason"], "0x8007000e")

    def test_upload_all_six_segments_and_integer_totals(self):
        first = window(mode="upload")
        later = [s.replace("mip_ms=0.5000", "mip_ms=0.6250") for s in window(10, "upload")]
        r = t.analyze([WORLD, *first, *later], "upload", True)
        totals = r["summary"]["world"]["upload"]
        self.assertEqual(totals["mip_ms"], 0.5625)
        self.assertEqual(totals["max_abs_split_delta_ms"], 0.125)
        self.assertEqual(totals["submissions"], 24)
        self.assertEqual(totals["work"]["heap_b"], 4)
        for old, bad in (("signals=2", "signals=2 signals=2"), ("maps=2", "maps=2.5"),
                         ("heap_b=2", "heap_b=18446744073709551616"), ("mip_ms=0.5000", "mip_ms=nan"),
                         ("mip_ms=0.5000", ""), ("texture_ms=0.5000", "texture_ms=-1")):
            self.reject([WORLD, *(s.replace(old, bad) for s in first)], "upload")

    def test_cache_sampled_reads_and_overflow(self):
        first = window(mode="cache")
        overflow = SLOT.replace("slot=0 tid=12", "slot=63 tid=0")
        r = t.analyze([WORLD, *first, overflow, *window(10, "cache")], "cache", True)
        a, b = r["summary"]["world"]["cache"]
        self.assertEqual(a["hits"], 16)
        self.assertEqual(a["hit_pct"], 80)
        self.assertEqual(a["mean_read_ns"], 20)
        self.assertIsNone(a["mean_shadow_ns"])
        self.assertEqual(a["mean_reset_ns"], 0)
        self.assertTrue(b["overflow"])
        empty = t.analyze([WORLD, *(x for x in first if x != SLOT)], "cache", True)
        self.assertEqual(empty["windows"][0]["cache"], [])
        for bad in ("slot=64 tid=0", "slot=63 tid=12", "slot=0 tid=0", "slot=1 tid=4294967296"):
            self.reject([WORLD, *first, SLOT.replace("slot=0 tid=12", bad)], "cache")
        self.reject([WORLD, *first, *(s.replace("tid=12", "tid=13") for s in window(10, "cache"))], "cache")

    def test_optional_process_samples_keep_bounds_separate(self):
        rows = t.analyze([WORLD, *window(), *window(10), *window(15)], "control")["windows"]
        samples = [dict(utc="2026-12-14T00:00:" + utc + "Z", cpu_ms=str(ms)) for utc, ms in
                   [("05.0100000", 3), ("05.0100001", 40), ("10.0100000", 10040), ("10.0100001", 13000)]]
        result = t.align_cpu(rows, samples)
        self.assertEqual([s["cores"] for s in result], [None, 2, None])
        self.assertEqual([s["samples"] for s in result], [0, 2, 1])
        for bad in ([*samples, samples[-1]], [*samples[:-1], dict(samples[-1], cpu_ms="1")]):
            with self.assertRaises(ValueError):
                t.align_cpu(rows, bad)


class Replay(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.lines, cls.result, cls.rows = history.load(t)
        cls.windows = {r["line"]: r for r in cls.result["windows"]}

    def test_original_fragment(self):
        self.assertEqual(len(self.lines), 1090)
        self.assertFalse(any("launcher session:" in x for x in self.lines))
        self.assertEqual(len(self.windows), 25)
        self.assertEqual(self.result["errors"], [])
        self.assertEqual(self.result["world_lines"], [397])
        self.assertEqual(self.result, t.analyze(self.lines, "card", strict=True))
        self.assertEqual(self.result, json.loads(json.dumps(self.result, allow_nan=False)))
        for group, count, frames, fps, met in (("world", 17, 2138, 24.66, 2),
                                               ("raised", 15, 1847, 24.14, 1),
                                               ("heavy", 4, 439, 21.52, 0)):
            s = self.result["summary"][group]
            self.assertEqual((s["windows"], s["frames"], round(s["fps"], 2), s["at_30_fps"]),
                             (count, frames, fps, met))
            self.assertEqual((s["dropped_total"], s["indirect_total"]), (0, 3))
            self.assertEqual(s["worst"], 359.7)
        self.assertEqual(self.result["longest_lines"], [798, 540, 728, 834, 761])
        self.assertEqual(self.result["summary"]["heavy"]["lines"], [687, 728, 798, 834])
        self.assertEqual(self.result["coverage"]["queues"][0]["landed"], 379505)
        self.assertEqual(self.result["coverage"]["queues"][0]["discarded"], 76736)

    def test_each_column_vs_handoff(self):
        # Independent raw replay precedes any use of the reference table.
        path = history.ROOT / "Cinder/docs/handoff/2026-12-14/windows.csv"
        with path.open(encoding="utf-8-sig", newline="") as src:
            expected = list(csv.DictReader(src))
        self.assertEqual(len(expected), len(self.rows))
        for row, ref in zip(self.rows, expected):
            self.assertEqual(list(row), list(ref))
            self.assertEqual(len(row), 46)
            for k, v in row.items():
                with self.subTest(line=row["line"], column=k):
                    if v is None or isinstance(v, str):
                        self.assertEqual(v or "", ref[k])
                    elif k == "heap_pct":
                        # The handoff divided a rounded 4-decimal estimate by the raw total.
                        old = 100 * round(row["heap_count"], 4) / row["copy_commands"]
                        self.assertEqual(round(old, 6), float(ref[k]))
                        self.assertEqual(v, 100 * row["heap_count"] / row["copy_commands"])
                    else:
                        places = 4 if k in ("heap_count", "heap_mb", "objects_mb", "taken_mb", "pieces_mb") else 6
                        self.assertEqual(round(v, places), float(ref[k]))

    def test_alignment_and_irregular_seconds(self):
        first = self.windows[219]
        self.assertEqual((first["frames"], first["report_frames"]), (233, 234))
        self.assertFalse(first["in_world"])
        self.assertEqual((self.windows[474]["copy"]["samples"], self.windows[474]["copy"]["frames"]), (4, 128))
        self.assertEqual([s["line"] for s in self.windows[687]["copy"]["seconds"]], [673, 676, 679, 682, 685])
        self.assertEqual([s["frames"] for s in self.windows[687]["copy"]["seconds"]], [24, 24, 23, 24, 24])
        for line, expected in ((717, 728), (723, 728), (789, 798), (829, 834), (853, 870)):
            rows = [r["line"] for r in self.windows.values() if r["start_line"] <= line <= r["end_line"]]
            self.assertEqual(rows, [expected])
        self.assertEqual(len(self.windows[580]["transitions"]), 7)
        self.assertEqual(self.windows[798]["gpu"]["queues"][0]["peaks_ms"]["unsent_ms"], 325.586)
        s = self.result["summary"]["heavy"]
        self.assertEqual(s["copy"]["samples"], 20)
        self.assertEqual(s["copy"]["totals"]["copy_commands"], 4473234)
        self.assertEqual(s["copy"]["totals"]["copied_bytes"], 26450574872)
        self.assertAlmostEqual(s["copy"]["per_frame"]["heap_pct"], 97.088923, places=6)
        self.assertAlmostEqual(s["uploads_ms"], 8.406809, places=6)
        self.assertAlmostEqual(s["queues"][0]["queued_ms"]["ms_per_frame"], 3.292171, places=6)
        self.assertIsNone(s["queues"][0]["stages"]["texture"]["ms_per_frame"])

    def test_original_damage_excluded_without_shifting_neighbors(self):
        for line in (673, 674, 687, 688, 689, 691, 692, 694, 695, 696, 697, 698, 704):
            broken = self.lines.copy()
            broken[line - 1] = ""
            with self.subTest(line=line):
                with self.assertRaises(ValueError):
                    t.analyze(broken, "card", strict=True)
                r = t.analyze(broken, "card")
                self.assertTrue(r["errors"])
                if line != 687:
                    self.assertEqual(r["anomalous_lines"], [687])
                    self.assertEqual(r["summary"]["heavy"]["lines"], [728, 798, 834])
                    self.assertEqual(r["summary"]["heavy"]["frames"], 320)
        changed = self.lines.copy()
        changed[686] = changed[686].replace("119 frames", "118 frames")
        with self.assertRaises(ValueError):
            t.analyze(changed, "card", strict=True)


if __name__ == "__main__":
    unittest.main()


class HeapShapeTests(unittest.TestCase):
    def test_before_elision_is_not_after_elision(self):
        lines,result,_=history.load(t)
        full=result["summary"]["heavy"]["copy"]["per_frame"]
        shape=full["heap_shape"]
        self.assertEqual(shape["observed_frames"],439)
        self.assertAlmostEqual(shape["ranges"],11575.257,places=3)
        self.assertAlmostEqual(full["heap_count"],9892.972,places=3)
        self.assertEqual(shape["both_touch"],0)
        self.assertAlmostEqual(shape["near64_b"],77982.273,places=3)
        damaged=list(lines)
        damaged[704]=damaged[704].replace("0.0 of them with","900.0 of them with")
        with self.assertRaisesRegex(ValueError,"heap distribution"):
            t.analyze(damaged,"card",True)
        missing=list(lines)
        missing[704]=""
        r=t.analyze(missing,"card",True)
        self.assertEqual(r["summary"]["heavy"]["copy"]["per_frame"]["heap_shape"]["observed_frames"],415)

