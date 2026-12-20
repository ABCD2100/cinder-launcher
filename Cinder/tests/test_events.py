"""Synthetic Stable/GPU1 protocol regressions. Real log checks live in review/p01."""
from collections import Counter
from datetime import datetime, timedelta, timezone
import json
from random import Random
import unittest

from events import analyze


A, B = "a" * 32, "b" * 32


def log(us, message):
    t = datetime(2026, 12, 14, tzinfo=timezone.utc) + timedelta(microseconds=us)
    return f"{t:%Y-%m-%dT%H:%M:%S.%f}Z  INFO larp_gpu::pipeline::make: pipeline: {message}\n"


def driver(us, key=A, tid=7, cached=300, uncached=0, kind="mesh", blob=B):
    pso = "" if key is None else f" pso={key}"
    return log(us, f"slow creation in play cached_driver_ms={cached} uncached_driver_ms={uncached} "
                   f'other_ms=0.00 tid={tid} kind="{kind}" blob_key="{blob}"{pso}')


def trace(us, key=A, frame=80):
    return log(us, f"slow path in play pso={key} listed=true warmed=true world_load=false "
                   f"budget_miss=true quad=false title_ms=0 enqueue_ms=214 start_ms=216 "
                   f"first_ask_ms=214 queue_to_make_ms=2 title_lead_ms=214 first_frame={frame}")


def build(us, key=A, tid=7, worker=3, ms=301, ready="true"):
    return log(us, f"slow host build in play pso={key} tid={tid} worker={worker} "
                   f"build_ms={ms} ready={ready}")


def wait(us, key=A, frame=81, ms=261, here="false", quad="false"):
    return log(us, f"a draw or dispatch waited for its pipeline in play ms={ms} "
                   f"made_by_this_thread={here} compute=false lasting=false shaders=[mesh aa, pixel bb] "
                   f"nth=2 frame={frame} pso={key} quad={quad} blocked_ms_total=9876.543")


class Events(unittest.TestCase):
    def read(self, *lines):
        report = analyze(lines)
        self.assertEqual(report["issues"], [])
        self.assertEqual(json.loads(json.dumps(report, allow_nan=False)), report)
        return report["events"]

    def test_ansi_raw_lines_and_distinct_clocks(self):
        colored = trace(200).replace("pso=", "\x1b[3mpso\x1b[0m\x1b[2m=\x1b[0m")
        event, = self.read("\ufefflarp build dev (test), commit gpu1-diag-1\n", "\n",
                           driver(100), colored, build(300), wait(400), "launcher session: exit=0\n")
        self.assertEqual((event["line"], event["build_line"], event["drivers"][0]["line"]), (4, 5, 3))
        self.assertEqual((event["tid"], event["worker"], event["generation"]), (7, 3, 1))
        self.assertEqual((event["first_frame"], event["first_ask_ms"], event["title_ms"]), (80, 214, 0))
        self.assertEqual((event["waits"][0]["frame"], event["wait_union_ms"]), (81, 261))
        self.assertEqual(event["driver_match"], "pso_tid_time")
        self.assertTrue(event["warmed"] and event["ready"] and event["budget_miss"])
        for key in ("published", "rebuilt", "dropped"):
            self.assertIsNone(event[key])

    def test_concurrent_keys_same_first_frame_and_interleaved_threads(self):
        report = analyze([driver(0), driver(30, B, 9, 0, 260), trace(50, B), trace(60),
                          build(70), build(80, B, 9), wait(100, ms=300), wait(140, B, ms=260)])
        b, a = report["events"]
        self.assertEqual((a["pso"], a["cache_path"], a["tid"], a["wait_union_ms"]), (A, "cached", 7, 300))
        self.assertEqual((b["pso"], b["cache_path"], b["tid"], b["wait_union_ms"]), (B, "uncached", 9, 260))
        self.assertEqual(report["wait_union_ms"], 300.04)

    def test_reused_key_and_thread_do_not_reuse_driver_trace_or_wait(self):
        a, b, c = self.read(driver(0), trace(50), build(100), wait(150),
                            build(600000, ready="false"),
                            driver(999900, cached=0, uncached=251), trace(999950, frame=90),
                            build(1000000), wait(1000020, frame=91))
        self.assertEqual([e["generation"] for e in (a, b, c)], [1, 2, 3])
        self.assertFalse(b["ready"])
        for key in ("first_frame", "first_ask_ms", "cached_driver_ms", "wait_union_ms", "published"):
            self.assertIsNone(b[key])
        self.assertEqual((a["first_frame"], c["first_frame"], c["cache_path"]), (80, 90, "uncached"))
        self.assertEqual([w["line"] for w in c["waits"]], [9])

    def test_old_call_cannot_jump_an_intervening_build_on_another_tid(self):
        old, first, second = self.read(driver(1), build(2, tid=8), build(3))
        self.assertEqual(old["source"], "driver_only")
        self.assertIsNone(first["cache_path"])
        self.assertIsNone(second["cache_path"])
        self.assertEqual(second["generation"], 2)

    def test_new_trace_closes_old_calls_even_when_host_line_is_missing(self):
        old, first, last = self.read(driver(1), trace(2), trace(3, frame=95), build(4))
        self.assertEqual((old["source"], first["source"]), ("driver_only", "trace_only"))
        self.assertIsNone(last["cache_path"])
        self.assertEqual(last["first_frame"], 95)

    def test_missing_host_does_not_hide_a_distinct_later_call(self):
        old, new = self.read(driver(1), driver(2000000, cached=0, uncached=300),
                             trace(2000010), build(2000020))
        self.assertEqual(old["source"], "driver_only")
        self.assertEqual(new["cache_path"], "uncached")
        self.assertEqual([c["line"] for c in new["drivers"]], [2])

    def test_wait_cannot_begin_before_recorded_first_request(self):
        host, early = self.read(trace(1), build(2), wait(3, ms=1200))
        self.assertIsNone(host["wait_union_ms"])
        self.assertEqual(early["source"], "wait_only")
        self.assertIsNone(early["waits"][0]["tid"])
        # A request ahead of the build can include time in the queue.
        queued = trace(1).replace("start_ms=216", "start_ms=1216").replace(
            "queue_to_make_ms=2", "queue_to_make_ms=1002")
        host, = self.read(queued, build(2), wait(3, ms=1200))
        self.assertEqual(host["wait_union_ms"], 1200)

    def test_legacy_requires_time_tid_and_no_contradiction(self):
        event, = self.read(driver(0, None), build(100))
        self.assertEqual(event["driver_match"], "legacy_tid_time_inferred")
        self.assertIsNone(event["drivers"][0]["pso"])
        for lines in ([driver(0, None), build(100, tid=8)],
                      [driver(0, None), build(100000)],
                      [driver(0, B), build(100)],
                      [driver(0, cached=900), build(100)]):
            with self.subTest(lines=lines):
                call, host = self.read(*lines)
                self.assertEqual(call["source"], "driver_only")
                self.assertIsNone(host["cached_driver_ms"])

    def test_rejected_blob_and_two_wrappers_are_different(self):
        fallback, = self.read(driver(0, cached=30, uncached=260), build(200))
        self.assertEqual(fallback["cache_path"], "cached_then_uncached")
        self.assertIsNone(fallback["rebuilt"])
        pair, = self.read(driver(0, cached=100, kind="graphics", blob=A),
                          driver(160000, cached=0, uncached=150, kind="graphics"), build(160100))
        self.assertEqual((len(pair["drivers"]), pair["cache_path"]), (2, "mixed"))
        self.assertEqual((pair["cached_driver_ms"], pair["uncached_driver_ms"]), (100, 150))
        one, two, host = self.read(driver(0), driver(10), build(100))
        self.assertEqual((one["source"], two["source"]), ("driver_only", "driver_only"))
        self.assertIsNone(host["cache_path"])

    def test_waits_overlap_across_midnight_and_out_of_order(self):
        # Logging order and nth do not define the endpoints of a union.
        report = analyze([build(-1200, ms=1400), wait(18, ms=1352), wait(0, ms=1353),
                          wait(-10, ms=300), wait(1000000, B, ms=260)])
        matched, isolated = report["events"]
        self.assertEqual(matched["wait_union_ms"], 1353.018)
        self.assertEqual(isolated["source"], "wait_only")
        self.assertEqual(report["wait_count"], 4)
        self.assertEqual(report["wait_union_ms"], 1613.018)

    def test_conflicting_wait_is_not_assigned_to_latest_key(self):
        for bad in (wait(200, frame=79), wait(200, here="true"), wait(200, quad="true"),
                    wait(100000), wait(99), wait(200, B)):
            with self.subTest(wait=bad):
                host, isolated = self.read(trace(0), build(100), bad)
                self.assertIsNone(host["wait_union_ms"])
                self.assertIsNone(isolated["generation"])
        first, second, crossed = self.read(build(0), build(100000), wait(100100, ms=300))
        self.assertEqual(crossed["source"], "wait_only")
        self.assertFalse(first["waits"] or second["waits"])

    def test_foreground_owns_build_and_another_thread_can_wait(self):
        event, = self.read(build(50, worker=0), wait(80, here="true", ms=301), wait(90))
        self.assertEqual(len(event["waits"]), 2)
        self.assertEqual(event["wait_union_ms"], 301.01)
        self.assertIsNone(event["cache_path"])
        self.assertIsNone(event["first_frame"])

    def test_partial_orphans_do_not_borrow_evidence_or_unrelated_counters(self):
        d, t, w = self.read(driver(0, None), trace(100), wait(200),
                            "cpu window: frames=90 dropped_total=9 indirect_total=1",
                            "pipeline: first use window first_failed=1 quad_fallback=4")
        self.assertEqual([e["source"] for e in (d, t, w)], ["driver_only", "trace_only", "wait_only"])
        self.assertIsNone(d["pso"])
        self.assertIsNone(t["tid"])
        self.assertIsNone(w["first_frame"])
        self.assertIsNone(w["dropped"])
        self.assertEqual(self.read("NEXT_PSO v=1 event=finish pso=" + A), [])
        self.assertEqual(self.read(), [])

    def test_bad_fields_are_visible_and_break_association(self):
        for bad in (build(5).rstrip() + " tid=7", driver(5, cached="NaN"),
                    wait(5, ms=-1), trace(5).replace(A, "bad"), build(5, ms=2**64),
                    trace(5).replace("queue_to_make_ms=2", "queue_to_make_ms=3"),
                    trace(5).replace("title_lead_ms=214", "title_lead_ms=0")):
            report = analyze([driver(0), bad, build(10)])
            self.assertEqual(report["issues"][0]["line"], 2)
            self.assertEqual([e["source"] for e in report["events"]], ["driver_only", "build"])
            json.dumps(report, allow_nan=False)

    def test_missing_time_is_not_zero_and_sessions_do_not_share_state(self):
        bare = wait(0).split(" pipeline: ")[-1]
        result = analyze([build(10), "pipeline: " + bare, "pipeline: " + bare])
        self.assertIsNone(result["wait_union_ms"])
        self.assertEqual(len(result["events"]), 3)
        self.assertEqual(self.read(wait(100))[0]["source"], "wait_only")
        self.assertEqual(self.read(build(100))[0]["generation"], 1)
        for boundary in ("launcher session: exit=0", "larp build dev (test), commit stable-trace-1"):
            with self.assertRaises(ValueError):
                analyze([driver(0), boundary, build(10)])

    def test_wait_union_against_independent_endpoint_sweep(self):
        rng = Random(14486)
        for _ in range(1000):
            changes = Counter()
            lines = []
            for _ in range(rng.randint(1, 12)):
                end, ms = rng.randint(-2000000, 4000000), rng.randint(250, 1100)
                lines.append(wait(end, rng.choice([A, B]), frame=rng.randint(82, 84), ms=ms))
                changes[end - ms*1000] += 1
                changes[end] -= 1
            active = last = total = 0
            for t in sorted(changes):
                if active:
                    total += t - last
                active += changes[t]
                last = t
            self.assertEqual(analyze(lines)["wait_union_ms"], total/1000)

    def test_interleaved_generations_with_random_missing_lines(self):
        rng = Random(20261214)
        for _ in range(250):
            records = []
            for k in range(4):
                key = f"{k:032x}"
                for n in range(5):
                    t = n*500000 + 100*k
                    group = [(t, driver(t, key, tid=10+k, cached=270+n)),
                             (t+40, trace(t+40, key, frame=100+n)),
                             (t+90, build(t+90, key, tid=10+k)),
                             (t+200, wait(t+200, key, frame=100+n, ms=255+n))]
                    records.extend((time, s, n, k) for time, s in group if rng.random() > 0.2)
            records.sort()
            report = analyze([r[1] for r in records])
            seen = []
            for e in report["events"]:
                lines = [i for i in (e["trace_line"], e["build_line"]) if i]
                lines.extend(r["line"] for r in e["drivers"] + e["waits"])
                self.assertEqual(len({records[i-1][2:] for i in lines}), 1)
                seen.extend(lines)
            self.assertEqual(sorted(seen), list(range(1, len(records)+1)))


if __name__ == "__main__":
    unittest.main()
