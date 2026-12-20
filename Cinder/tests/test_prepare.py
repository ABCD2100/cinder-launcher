import unittest
from pathlib import Path
import re

import prepare
from prepare import GIB, MIB, Replay


def stream():
    k="b"*32
    base=(f"pso={k} gen=1 base=na quad=0 compute=0 described=1 listed=1 warmed=1 world_load=0 "
          "drawn=0 ready=pending low=0 asked=0 in_world=1 holding=0 queue_state=0")
    rows=[
        "register us=20 source=listed "+base,
        "list us=21 status=ok bases=1 quads=0 without_shader=0",
        "register us=30 source=title "+base,
        "register us=31 source=title "+base,
        "pressure us=32 low=0 used_b=1 limit_b=99999999999 avail_b=99999999999 private_b=123 peak_b=1 private_peak_b=123",
        "ask us=400000 "+base.replace("asked=0","asked=1"),
        f"build us=400200 pso={k} gen=2 worker=4",
        f"queue us=400010 pso={k} gen=2 priority=request depth=1",
        f"finish us=440000 pso={k} gen=2 result=publish skip=none host_calls=1 host_us=38000 keep_drawn=0 low=0 keep=1",
        f"wait us=439990 pso={k} gen=2 issued_us=400000 start_us=401000 returned_us=440000 mode=budget ready=live part=1 parts=1 here=0 budget_miss=0",
        f"wait us=439999 pso={k} gen=2 issued_us=400000 start_us=402000 returned_us=440000 mode=full ready=live part=1 parts=1 here=0 budget_miss=0",
        "checkpoint us=500000 lost=0 registers=3 asks=1 events=10 attempts=10 backlog=0 host_ms=1 history=ok history_keys=12 status=running writer_us=0 payload_b=100",
    ]
    return [f"NEXT_PSO v=1 pid=1 tid=2 seq={i} frame=10 event={r}" for i,r in enumerate(rows,1)]


class Census(unittest.TestCase):
    def test_release_protocol_and_queue_delivery_order(self):
        result=prepare.analyze(stream(),1)
        self.assertEqual(result["keys"],1)
        self.assertEqual(result["counts"]["eligible_used"],1)
        self.assertEqual(result["wait_union_us"],38999)
        self.assertEqual(result["builds"][0]["queue_us"],190)
        self.assertEqual(result["selected_keys"]["b"*32]["lead_us"],399970)
        self.assertEqual(prepare.scenario(result,{})["admitted"],0)
        self.assertEqual(prepare.scenario(result,{"b"*32:(25000,2*MIB)})["asks"],{"hypothetical_hit":1})

    def test_actual_rust_capture_when_supplied(self):
        path=Path(__file__).resolve().parents[1]/"qa/p02-rust.log"
        self.assertTrue(path.exists(),"run the Rust protocol test with --nocapture")
        lines=path.read_text("utf-8").splitlines()
        pid=int(re.search(r"NEXT_PSO v=1 pid=(\d+)", "\n".join(lines))[1])
        result=prepare.analyze(lines,pid)
        self.assertEqual(result["counts"]["no_description"],1)
        self.assertEqual(result["outcomes"],{"failed":1})
        self.assertEqual(result["drops"][0]["kind"],"indirect")
        self.assertFalse(result["eligible"])

    def test_history_not_speculation(self):
        data=[s.replace("drawn=0","drawn=1") for s in stream()]
        self.assertEqual(prepare.analyze(data,1)["eligible"],[])
        for field in ("world_load","compute","low"):
            data=[s.replace(field+"=0",field+"=1") for s in stream()]
            r=prepare.analyze(data,1)
            if field!="low":
                self.assertEqual(r["eligible"],[])
            else:
                self.assertEqual(prepare.scenario(r,{"b"*32:(10,1)})["admitted"],0)
        data=[s.replace("base=na quad=0","base="+"a"*32+" quad=1") for s in stream()]
        self.assertEqual(prepare.analyze(data,1)["counts"]["quad"],1)
        self.assertEqual(prepare.analyze(data,1)["eligible"],[])
        for old,new in (("listed=1","listed=0"),("ready=pending","ready=live"),("warmed=1","warmed=0"),
                        ("drawn=0","drawn=na"),("queue_state=0","queue_state=3")):
            self.assertFalse(prepare.analyze([s.replace(old,new) for s in stream()],1)["eligible"])

    def test_missing_wrong_or_corrupt_records_rejected(self):
        for old,new in (("pid=1","pid=2"),("seq=3 ","seq=7 "),("registers=3","registers=1"),("lost=0","lost=1"),
                        ("start_us=402000","start_us=500000"),("source=title","source=???"),
                        ("events=10","events=8"),("bases=1","bases=0"),("worker=4","worker=-4"),
                        ("gen=2","gen=0"),("parts=1","parts=2"),("attempts=10","attempts=9")):
            with self.subTest(old=old):
                with self.assertRaises(ValueError):
                    prepare.analyze([s.replace(old,new) for s in stream()],1)
        with self.assertRaises(ValueError):
            prepare.analyze(stream()[:-1],1)

    def test_backlog_disables_estimation(self):
        result=prepare.analyze([s.replace("attempts=10 backlog=0","attempts=11 backlog=1") for s in stream()],1)
        self.assertEqual(prepare.scenario(result,{})["status"],"insufficient")

    def test_breakdown_lifecycle_overlap_cross_gen_short_lead_and_missing(self):
        k_hit = "1" * 32      # drawn=1, cached_but_slow, multi-thread overlapping waits
        k_nat = "2" * 32      # eligible, ask ready=live (naturally ready)
        k_new = "3" * 32      # not listed (new)
        k_unused = "4" * 32   # eligible, never asked (eligible_unused)
        k_short = "5" * 32    # eligible, 64 ms lead (< 200 ms build)
        k_reuse = "6" * 32    # gen=1 disk skip release, gen=2 publish (cross-gen reuse)
        k_nolead = "7" * 32   # ask without prior title (unknown_lead)
        k_unk = "8" * 32      # drawn=na (unknown_drawn)

        def base(k, listed=1, warmed=1, drawn="0", ready="pending", asked=0, queue_state=0):
            return (f"pso={k} gen=1 base=na quad=0 compute=0 described=1 listed={listed} "
                    f"warmed={warmed} world_load=0 drawn={drawn} ready={ready} low=0 "
                    f"asked={asked} in_world=1 holding=0 queue_state={queue_state}")

        rows = [
            f"register us=10 source=listed {base(k_hit, drawn='1')}",
            f"register us=11 source=listed {base(k_nat)}",
            f"register us=12 source=listed {base(k_unused)}",
            f"register us=13 source=listed {base(k_short)}",
            f"register us=14 source=listed {base(k_reuse)}",
            f"register us=15 source=listed {base(k_nolead)}",
            f"register us=16 source=listed {base(k_unk, drawn='na')}",
            "list us=20 status=ok bases=7 quads=0 without_shader=0",
            "pressure us=25 low=0 used_b=1 limit_b=99999999999 avail_b=99999999999 private_b=123 peak_b=1 private_peak_b=123",
            # k_hit: history key still slow and waited by two threads with overlapping spans
            f"register us=100000 source=title {base(k_hit, drawn='1')}",
            f"ask us=200000 {base(k_hit, drawn='1', asked=1)}",
            f"queue us=200010 pso={k_hit} gen=1 priority=request depth=1",
            f"build us=200100 pso={k_hit} gen=1 worker=1",
            f"finish us=280000 pso={k_hit} gen=1 result=publish skip=disk host_calls=1 host_us=75000 keep_drawn=1 low=0 keep=1",
            f"wait us=240000 pso={k_hit} gen=1 issued_us=200000 start_us=201000 returned_us=240000 mode=full ready=live part=1 parts=1 here=0 budget_miss=0",
            f"wait us=241000 pso={k_hit} gen=1 issued_us=200000 start_us=202000 returned_us=241000 mode=full ready=live part=1 parts=1 here=0 budget_miss=0",
            # k_nat: naturally ready at ask
            f"register us=105000 source=title {base(k_nat)}",
            f"ask us=250000 {base(k_nat, ready='live', asked=1)}",
            # k_new: never in catalog
            f"register us=110000 source=title {base(k_new, listed=0, warmed=0)}",
            # k_unused: listed+warmed+pending in title, never asked
            f"register us=115000 source=title {base(k_unused)}",
            # k_short: 64 ms lead vs 200 ms build
            f"register us=300000 source=title {base(k_short)}",
            f"ask us=364000 {base(k_short, asked=1)}",
            f"queue us=364010 pso={k_short} gen=1 priority=request depth=1",
            f"build us=364100 pso={k_short} gen=1 worker=2",
            f"finish us=564010 pso={k_short} gen=1 result=publish skip=none host_calls=1 host_us=199000 keep_drawn=0 low=0 keep=1",
            # k_reuse: gen=1 manifest/disk skip release without driver call, then gen=2 publish
            f"register us=120000 source=title {base(k_reuse)}",
            f"queue us=120010 pso={k_reuse} gen=1 priority=warm depth=1",
            f"build us=120020 pso={k_reuse} gen=1 worker=3",
            f"finish us=120030 pso={k_reuse} gen=1 result=release skip=manifest host_calls=0 host_us=0 keep_drawn=0 low=0 keep=0",
            f"ask us=500000 {base(k_reuse, asked=1)}",
            f"queue us=500010 pso={k_reuse} gen=2 priority=request depth=1",
            f"build us=500100 pso={k_reuse} gen=2 worker=3",
            f"finish us=520000 pso={k_reuse} gen=2 result=publish skip=none host_calls=1 host_us=19000 keep_drawn=0 low=0 keep=1",
            # k_nolead: ask without title -> unknown_lead
            f"ask us=600000 {base(k_nolead, asked=1)}",
            # k_unk: drawn=na -> unknown_drawn
            f"register us=130000 source=title {base(k_unk, drawn='na')}",
        ]
        n_reg = sum(1 for r in rows if r.startswith("register "))
        n_ask = sum(1 for r in rows if r.startswith("ask "))
        n_evt = len(rows) - 1  # pressure is excluded from checkpoint events
        rows.append(
            f"checkpoint us=700000 lost=0 registers={n_reg} asks={n_ask} events={n_evt} "
            "attempts={n_evt} backlog=0 host_ms=1 history=ok history_keys=12 status=running writer_us=0 payload_b=100".format(n_evt=n_evt)
        )
        lines = [f"NEXT_PSO v=1 pid=1 tid={2 + (i % 2)} seq={i} frame=10 event={r}" for i, r in enumerate(rows, 1)]
        res = prepare.analyze(lines, 1)

        bd = res["breakdown"]
        self.assertEqual(bd["total_registered"], 8)
        self.assertEqual(bd["drawn_history"], 1)
        self.assertEqual(bd["drawn_history_waited"], 1)
        self.assertEqual(bd["drawn_history_wait_union_us"], 40000)
        self.assertEqual(bd["drawn_history_waited_keys"], [k_hit])
        self.assertEqual(bd["naturally_ready"], 1)
        self.assertEqual(bd["cached_but_slow"], 1)
        self.assertEqual(bd["cached_but_slow_keys"], [k_hit])
        self.assertEqual(bd["new_keys"], 1)
        self.assertEqual(bd["eligible_unused"], 1)
        self.assertEqual(bd["insufficient_lead"], 1)
        self.assertEqual(bd["insufficient_lead_keys"], [k_short])
        self.assertEqual(bd["unknown_drawn"], 1)
        self.assertEqual(bd["unknown_lead"], 1)
        self.assertEqual(bd["unknown"], 2)
        self.assertEqual(res["selected_keys"][k_hit]["waited_us"], 40000)

        lc = res["lifecycle"]
        self.assertEqual(lc["disk_skip"], 1)
        self.assertEqual(lc["manifest_skip"], 1)
        self.assertEqual(lc["released"], 1)
        self.assertEqual(lc["released_without_driver"], 1)
        self.assertEqual(lc["released_after_driver"], 0)
        self.assertEqual(lc["first_queue"], 3)
        self.assertEqual(lc["requeued_generations"], 1)
        self.assertEqual(lc["driver_call_generations"], 3)
        self.assertEqual(lc["driver_calls_total"], 3)
        self.assertEqual(lc["published"], 3)
        self.assertEqual(lc["cross_gen_reused"], 1)

        # Eligible keys remain strictly unchanged (never include drawn=1 k_hit or drawn=na k_unk).
        self.assertEqual(set(res["eligible"]), {k_nat, k_unused, k_short, k_reuse})

        # Zero intersection counterexample
        zero = prepare.scenario(res, {"f" * 32: (50_000, 4 * MIB)})
        self.assertEqual(zero["prior_intersection"], 0)
        self.assertEqual(zero["admitted"], 0)
        self.assertEqual(zero["drawn_history_waited"], 1)

        # 64 ms short lead cannot score a hypothetical_hit when estimated build is 200 ms
        short_scr = prepare.scenario(res, {k_short: (200_000, 4 * MIB)})
        self.assertEqual(short_scr["prior_intersection"], 1)
        self.assertEqual(short_scr["insufficient_lead"], 1)
        self.assertEqual(short_scr["insufficient_lead_keys"], [k_short])
        self.assertEqual(short_scr["asks"].get("hypothetical_hit", 0), 0)

        # Missing finish leaves incomplete_generations=1 and blocks scenario
        incomplete_lines = [s for s in lines if f"finish us=520000 pso={k_reuse}" not in s]
        # Re-number seq & checkpoint for valid stream with missing finish
        raw_rows = [s.split(" event=", 1)[1] for s in incomplete_lines[:-1]]
        n_evt2 = len(raw_rows) - 1
        raw_rows.append(
            f"checkpoint us=700000 lost=0 registers={n_reg} asks={n_ask} events={n_evt2} "
            f"attempts={n_evt2} backlog=0 host_ms=1 history=ok history_keys=12 status=running writer_us=0 payload_b=100"
        )
        inc_lines = [f"NEXT_PSO v=1 pid=1 tid=2 seq={i} frame=10 event={r}" for i, r in enumerate(raw_rows, 1)]
        inc_res = prepare.analyze(inc_lines, 1)
        self.assertEqual(inc_res["breakdown"]["incomplete_generations"], 1)
        self.assertEqual(prepare.scenario(inc_res, {k_short: (200_000, 4 * MIB)})["status"], "insufficient")


class Limits(unittest.TestCase):
    def setUp(self):
        self.q=Replay(0)
        self.q.memory(1,10*GIB,5*GIB)

    def add(self,key,us=1000,b=1,**kwargs):
        return self.q.register(key,us,b,risk=True,**kwargs)

    def test_caps_and_fairness(self):
        q=self.q
        self.assertFalse(q.register("none",1,1,risk=False))
        self.assertFalse(self.add("missing",described=False))
        for i in range(q.MAX_JOBS):
            self.assertTrue(self.add(str(i)))
            self.assertFalse(self.add(str(i)))
        self.assertFalse(self.add("full"))
        self.assertEqual(q.ask("1"),"foreground")
        self.assertFalse(q.dispatch())
        q.finish_request("1")
        for i in range(q.MAX_RESIDENT):
            self.assertTrue(q.dispatch())
            self.assertFalse(q.dispatch())
            q.advance(q.now+1000)
        self.assertFalse(q.dispatch())
        self.assertEqual(q.ask("0"),"hypothetical_hit")
        q.advance(q.now+q.LIFETIME)
        self.assertFalse(q.resident)
        self.assertTrue(q.dispatch())
        self.assertEqual(q.ask(q.active["key"]),"racing")
        q.stop()
        q.advance(q.now+1000)
        self.assertEqual(q.history[-1]["outcome"],"cancelled")
        self.assertFalse(self.add("end"))

    def test_memory_guard_hysteresis_and_bytes(self):
        q=self.q
        self.assertTrue(self.add("a",1,q.MAX_BYTES))
        self.assertTrue(self.add("b"))
        q.memory(0,3*GIB,8*GIB)
        self.assertFalse(q.dispatch())
        q.memory(0,5*GIB,8*GIB)
        self.assertFalse(q.dispatch())
        q.memory(0,6*GIB,3*GIB)
        self.assertTrue(q.dispatch())
        q.advance(2)
        self.assertFalse(q.dispatch())
        q.memory(0,7*GIB,1*GIB)
        self.assertFalse(q.resident)
        self.assertFalse(q.dispatch())
        self.assertEqual(q.peak,q.MAX_BYTES)
        q.memory(None,None,None)
        self.assertFalse(q.dispatch())

    def test_retries_work_budget_new_key_and_phase_exit(self):
        q=self.q
        for _ in range(2):
            self.assertTrue(self.add("a",400000,fail=True))
            self.assertTrue(q.dispatch())
            q.advance(q.now+400000)
        self.assertFalse(self.add("a"))
        self.assertTrue(self.add("b",200001))
        self.assertFalse(q.dispatch())
        self.assertTrue(self.add("c",200000))
        self.assertTrue(q.dispatch())
        q.cancel("c")
        q.advance(q.PHASE)
        self.assertTrue(q.stopped)
        self.assertFalse(q.resident or q.active or q.pending)
        self.assertEqual(q.spent,q.MAX_WORK)

    def test_job_cap_even_if_residency_is_released(self):
        q=self.q
        for i in range(q.MAX_JOBS):
            self.assertTrue(self.add(str(i),1,1))
            self.assertTrue(q.dispatch())
            q.advance(i+1)
            self.assertEqual(q.ask(str(i)),"hypothetical_hit")
        self.assertFalse(self.add("over"))
        self.assertEqual(q.total,q.MAX_JOBS)

    def test_single_item_over_budget_is_rejected_and_recorded(self):
        q=self.q
        self.assertFalse(self.add("too_slow",us=q.MAX_WORK+1,b=4*MIB))
        self.assertFalse(self.add("too_big",us=10_000,b=q.MAX_BYTES+1))
        self.assertFalse(self.add("both_over",us=q.MAX_WORK+1,b=q.MAX_BYTES+1))
        self.assertEqual([r["reason"] for r in q.rejected_over_budget],
                         ["work_over_budget","bytes_over_budget","both_over_budget"])
        self.assertTrue(self.add("fits",us=10_000,b=4*MIB))
        self.assertTrue(q.dispatch())
        self.assertEqual(q.total,1)
