import unittest
from pathlib import Path
import json
import os
import shutil
import tempfile
from unittest.mock import patch

import faults
import metrics
import report
import session
import timeline
from tests import _archived_fixtures as af
from tests.test_timeline import WORLD,window

ROOT=Path(__file__).resolve().parents[2]


def example(mode="control",pid=777):
    data = window(mode=mode)
    times = [23100] + [39100]*93 + [44800]*4 + [50600,58800]
    rows = ["next copy: frames=100 values=[[0, 0], [0, 0], [0, 0], [0, 0]] lists=0 signals=0 waits=0 unreached=0"]
    if mode=="card":
        rows = [f"next copy: frames={n} values=[[{c}, {c*1000000}], [0, 0], [0, 0], [0, 0]] lists={n} signals={n} waits={n} unreached={n}"
                for n,c in ((20,20),(80,320))]
        data.append("next boundaries: frames=100 "+" ".join(k+"=0/1" for k in metrics.BOUND_KEYS))
    if mode=="upload":
        data += [f"next cost: frames=100 kind={k} calls=2 ns=500 peak_ns=400 bytes=120 lost=0" for k in sorted(metrics.COSTS)]
        data += ["next geometry: frames=100 buffers=1 reserved_b=10 held_b=9 mapped=1 maps_total=5 unmaps_total=4 copy_waits=1"]
    # The sample goes before the presentation header, after the last copy line.
    pos=next(i for i,s in enumerate(data) if "times between" in s)
    data.insert(pos,f"next sample: pid={pid} end_us=4000000 count=100 sizes=[2224x1248:99,1920x1088:1] overflow=0 resets=1 no_reactive=5 no_transparency=0 intervals_us={times}")
    return [WORLD,*rows,*data]


class Measurements(unittest.TestCase):
    def parse(self,lines,mode):
        t=timeline.analyze(lines,mode,strict=True)
        metrics.attach(lines,t,777,mode)
        return t

    def test_interval_math_and_low_rounding(self):
        t=metrics.stats([10000]*999+[100001,90000])
        self.assertEqual(t["samples"],1001)
        self.assertEqual(t["p99_ms"],10.0)
        self.assertEqual(t["over_ms"]["100"],1)
        self.assertEqual(t["low1_fps"],round(11000000/280001,3))
        self.assertEqual(t["low01_fps"],round(2000000/190001,3))
        self.assertIsNone(metrics.stats([]))

    def test_probes_and_exact_counts(self):
        for mode in session.TRIALS:
            t=self.parse(example(mode),mode)
            self.assertEqual(t["sizes"],{"2224x1248":99,"1920x1088":1})
            self.assertEqual(t["interval_stats"]["heavy"]["max_ms"],58.8)
            self.assertEqual(t["windows"][0]["copy_exact"]["totals"]["heap"],340 if mode=="card" else 0)
            if mode=="upload":
                self.assertEqual(set(t["windows"][0]["costs"]),metrics.COSTS)
                self.assertEqual(t["windows"][0]["geometry"]["copy_waits"],1)
            if mode=="card":
                self.assertEqual(t["bounds_total"]["rt_fallback"],[0,1])

    def test_mip_probe_is_optional_and_keeps_threshold_counts(self):
        data = example("upload")
        old = self.parse(data,"upload")
        self.assertNotIn("mip_probe",old["windows"][0])
        keys = metrics.MIP_KEYS
        values = [100,2,192,96,2,192,9120,0,0,384,384,4,100,0,0,5,200]
        row = "cpu5 mip: "+" ".join(f"{k}={v}" for k,v in zip(keys,values))
        got = self.parse(data+[row],"upload")["windows"][0]["mip_probe"]
        self.assertEqual((got["ge96"],got["eligible_lookups"]),(2,0))
        zero = "cpu5 mip: frames=100 "+" ".join(k+"=0" for k in keys[1:])
        self.assertEqual(self.parse(data+[zero],"upload")["windows"][0]["mip_probe"]["lookup_samples"],0)
        with self.assertRaises(ValueError):
            self.parse(example("card")+[row],"card")
        for bad in (row.replace("frames=100","frames=101"),row.replace("ge96=2","ge96=3"),
                    row.replace("unique_max=96","unique_max=95"),row.replace("lookup_samples=4","lookup_samples=0"),
                    row+" extra=0",row.replace("barrier_ns=200","barrier_ns=-1")):
            with self.subTest(bad=bad),self.assertRaises(ValueError):
                self.parse(data+[bad],"upload")
        with self.assertRaises(ValueError):
            self.parse(data+[row,row],"upload")

    def test_invalid_counts_rejected(self):
        for old,new in (("overflow=0","overflow=1"),("pid=777","pid=10"),("count=100","count=101"),
                        ("39100","49000"),("58800","4294967295"),("waits=20","waits=0"),
                        ("frames=80 values","frames=79 values"),("320000000","300000000"),
                        ("rt_grant=0/1","rt_grant=2/1"),("rt_grant=0/1",""),
                        ("no_transparency=0","no_transparency=110"),("resets=1","resets=1.2")):
            with self.subTest(old=old),self.assertRaises(ValueError):
                self.parse([s.replace(old,new) for s in example("card")],"card")
        with self.assertRaises(ValueError):
            self.parse([s for s in example("upload") if "kind=slab_make" not in s],"upload")

    def test_historical_gpu_hang_and_missing_footer(self):
        sessions_dir = ROOT / "Cinder/logs/sessions"
        for stamp,done in [("141222",125),("152413",123)]:
            p=next(sessions_dir.glob(f"*{stamp}*.log"), None) if sessions_dir.is_dir() else None
            lines=report.text_lines(p) if p is not None else af.make_historical_hang_log(done)
            r=faults.historical(lines)
            self.assertEqual((r["status"],r["api"],r["reason"]),("gpu_failure","0x887A0005","0x887A0006"))
            self.assertEqual((r["first_unfinished"]["done"],r["first_unfinished"]["count"],r["first_unfinished"]["op"]),(done,274,5))
            self.assertEqual(r["first_unfinished"]["marker"],"absent")
            self.assertIsNone(r["first_unfinished"]["list_match"])
        for project,glob in [("SpinAB","*-50"),("GPU1","*-card")]:
            hist_dir = ROOT/"Cinder/docs/history"/project/"runs"
            found = next(hist_dir.glob(glob), None) if hist_dir.is_dir() else None
            if found is not None and (found/"logs"/"play.log").is_file():
                d = found/"logs"
                lines = report.text_lines(d/"play.log") + report.text_lines(d/"play.log.err")
            else:
                lines = af.make_missing_footer_log()
            r=faults.historical(lines)
            self.assertEqual(r["status"],"unknown_exit")
            self.assertFalse(r["accepted"])
        p=next(sessions_dir.glob("*181532*.log"), None) if sessions_dir.is_dir() else None
        clean_lines=report.text_lines(p) if p is not None else af.make_clean_exit_log()
        self.assertEqual(faults.historical(clean_lines)["status"],"exited_zero")
        self.assertFalse(faults.historical(clean_lines*2)["complete_tail"])

    def test_only_genuine_pre_input_drain_can_retry(self):
        menu="safe entry: menu driver calls complete=true wall_ms=90000 slow=32 cached_ms=60000 uncached_ms=59999"
        cold=faults.COLD+" made=42 driver_us=120000000"
        rows=[menu,cold]
        self.assertTrue(session.cold_allowed(faults.classify(rows,73)))
        for extra in ["in_world=true",faults.DRAIN,"host GPU failure","device removal: detected","HRESULT(0x887A0006)",
                      "DXGI_ERROR_DEVICE_HUNG",cold,menu]:
            self.assertFalse(session.cold_allowed(faults.classify(rows+[extra],73)))
        for bad in [rows[::-1],[menu],[cold],[menu,cold.replace("120000000","119999999")],
                    [menu.replace("90000","89999"),cold],[menu.replace("slow=32","slow=31"),cold]]:
            self.assertFalse(session.cold_allowed(faults.classify(bad,73)))
        for rc in (0,1,None,74,-2005270523):
            self.assertFalse(session.cold_allowed(faults.classify(rows,rc)))

    def test_dred_marker_does_not_belong_to_another_list(self):
        for phrase,expected in [("matched supplied list","yes"),("matched in-flight list","yes"),
                                ("no matching in-flight list","no"),("flight lookup unavailable","unavailable")]:
            s="device removed: (0x887A0006); breadcrumbs (done/count, list) [\"5/5 None\", \"2/9 None\"]; "
            s+=f"a list stopped at command 2 of 9 (op 5); {phrase}; notes unavailable; command 2 (op 5): no marker; "
            s+="a list stopped at command 0 of 8 (op 5); command 2 (op 5): valid"
            r=faults.classify([s,s],73)
            self.assertEqual(r["first_unfinished"]["list_match"],expected)
            self.assertEqual(r["first_unfinished"]["marker"],"absent")
            self.assertTrue(r["first_unfinished"]["notes_busy"])
            self.assertIsNone(r["api"])
            self.assertEqual(r["reason"],"0x887A0006")

    def test_dred_indexed_barrier_separates_preceding_and_following_work(self):
        line = ("device removal: DRED; a list stopped at command 106 of 283 (op 45); "
                "matched indexed list; last submission 5403; DRED stop=Barrier window=104..107; "
                "command 105 (op 5): indirect dispatch [compute 2dc364df5d3278b8] task=FinalGather_0_1_1_0; "
                "command 106 (op 45): no marker; command 108 (op 6): dispatch [compute 0123456789abcdef]; "
                "a list stopped at command 0 of 93 (op 46); command 106 (op 5): unrelated")
        item = faults.classify([line,line])["first_unfinished"]
        self.assertEqual((item["list_match"],item["marker"]),("yes","absent"))
        self.assertEqual(item["dred"]["last_submission"],5403)
        self.assertEqual(item["dred"]["stop"],"Barrier")
        self.assertEqual([(t["command"],t["position"]) for t in item["dred"]["tasks"]],
                         [(105,"before"),(108,"after")])
        self.assertIn("FinalGather",item["dred"]["tasks"][0]["marker"])
        for reason in ["marker count mismatch","notes unavailable"]:
            bad = line.replace("; DRED stop",f"; {reason}; DRED stop")
            self.assertFalse(faults.classify([bad])["first_unfinished"]["dred"]["tasks"])
        self.assertIsNone(faults.dred_tasks("; DRED stop=Barrier window=108..110",106,283))

    def test_environment_is_frozen(self):
        with patch.dict(os.environ,{"CINDER_PRELOAD_THREADS":"2","NEXT_PSO_OBSERVE":"1","CINDER_WAIT_SPIN_US":"0",
                                    "CPU5_DIAG_MODE":"cache","CINDER_SKIP_PIPELINES":"1","CINDER_CARD_TIMES":"1",
                                    "CINDER_OPT_SENDPREP":"1"}):
            for mode in session.TRIALS:
                env=session.environment(ROOT/"Cinder/runs/example",mode)
                self.assertNotIn("CINDER_SKIP_PIPELINES",env)
                self.assertNotIn("CINDER_PRELOAD_THREADS",env)
                self.assertNotIn("CINDER_OPT_SENDPREP",env)
                self.assertEqual(env["CINDER_WAIT_SPIN_US"],"50")
                self.assertEqual(env["NEXT_PSO_OBSERVE"],str(int(mode=="pso")))
                self.assertEqual(env["CINDER_CARD_TIMES"],str(int(mode=="card")))
                self.assertEqual(env["CPU5_DIAG_MODE"],mode if mode in ("upload","cache") else "control")
            exp_env=session.environment(ROOT/"Cinder/runs/example","card",experiments=("sendprep",))
            self.assertEqual(exp_env["CINDER_OPT_SENDPREP"],"1")
            self.assertEqual(exp_env["CINDER_CARD_TIMES"],"1")
        self.assertRaises(ValueError,session.flags,"mixed")
        self.assertRaises(ValueError,session.flags,"card",experiments=("unknown",))
        self.assertRaises(ValueError,session.flags,"pso",experiments=("sendprep",))
        self.assertRaises(ValueError,session.run_test,"pso",experiments=("sendprep",))

    def test_47_settings_and_header_match_the_actual_source(self):
        gpu1_runs = ROOT/"Cinder/docs/history/GPU1/runs"
        found = next(gpu1_runs.glob("*-card"), None) if gpu1_runs.is_dir() else None
        known={"next":json.loads((ROOT/"Cinder/docs/history/GPU1/hashes.json").read_text("utf-8-sig"))["gpu1"]}
        if found is not None and (found/"logs"/"play.log").is_file():
            d = found/"logs"
            lines=faults.clean(report.text_lines(d/"play.log")+report.text_lines(d/"play.log.err"))
        else:
            lines=[
                "cinder build release, commit gpu1-diag-1",
                f"exe cinder.exe 22466048 bytes, SHA-256 {known['next']['runtime']}",
                af._launch_line("card"),
                af._seed_settings_line(),
                "settings       the title's own values: object_detail_distance=1.0, grass_lod=1.0, small_cull_threshold=1.0",
                "recording threads: 6 workers ready",
                "host pipeline workers: started workers=6",
            ]
        self.assertEqual(len(report.profile(lines)),47)
        self.assertRaises(ValueError,session.check_header,lines,"card",known)
        with patch.object(session,"COMMIT","gpu1-diag-1"):
            session.check_header(lines,"card",known)
            self.assertRaises(ValueError,session.check_header,lines,"control",known)
            self.assertRaises(ValueError,session.check_header,lines+lines,"card",known)
        self.assertRaises(ValueError,report.profile,[s.replace("tree_quality=high","tree_quality=medium") for s in lines])


class AdditionalChecks(unittest.TestCase):
    def test_compare_refuses_mixed_sessions_and_disjoint_load(self):
        import compare
        a=dict(accepted=True,mode="control",run="a",commit="next-r1",settings={},pair={},seed="same",
               info=dict(adapter="AMD",driver="1"),sizes={"2224x1248":3},attempts=[1])
        a["windows"]=Measurements().parse(example(),"control")["windows"]
        b=dict(a,mode="card",run="b")
        out=compare.compare(a,b)
        self.assertEqual(out["by_draws_lower_bound"]["10000"]["observed_delta_ms"],0)
        self.assertIsNone(out["pair_exception"])
        self.assertEqual(out["pairs"],{"control":{},"probe":{}})
        for update in [dict(commit="another"),dict(mode="control"),dict(accepted=False),
                       dict(run="a"),dict(info=dict(adapter="AMD",driver=None)),dict(sizes={"1x1":3}),
                       dict(windows=[dict(a["windows"][0],draws=3200)])]:
            with self.assertRaises(ValueError):
                compare.compare(a,dict(b,**update))

        # Experiment A/B comparison: same mode (control or card) on same commit & pair.
        card_base=dict(b,mode="card",run="card-a")
        card_base["windows"]=Measurements().parse(example("card"),"card")["windows"]
        card_base["windows"][0]["gpu"]=dict(queues=[dict(ms=34.0,gap_ms=10.0,unsent_ms=6.5,queued_ms=3.0,copy_wait_ms=2.2)])
        card_exp=dict(card_base,run="card-b",experiments=["sendprep"])
        card_exp["windows"]=[dict(card_base["windows"][0])]
        card_exp["windows"][0]["gpu"]=dict(queues=[dict(ms=32.5,gap_ms=7.5,unsent_ms=4.1,queued_ms=2.9,copy_wait_ms=2.1)])
        ab=compare.compare(card_base,card_exp)
        self.assertEqual(ab["comparison_kind"],"experiment_ab")
        self.assertEqual(ab["experiments"],{"control":[],"probe":["sendprep"]})
        self.assertAlmostEqual(ab["by_draws_lower_bound"]["10000"]["unsent_delta_ms"],-2.4)

        ctrl_exp=dict(a,mode="control",run="ctrl-b",experiments=["sendprep"])
        self.assertEqual(compare.compare(a,ctrl_exp)["comparison_kind"],"experiment_ab")

        # Reject mismatched mode across experiment A/B, reversed order, or mismatched commit/pair.
        for c_upd,p_upd in [
            ({},dict(mode="card",experiments=["sendprep"])),
            (dict(experiments=["sendprep"]),dict(mode="control",experiments=[])),
            ({},dict(commit="next-r2")),
            ({},dict(pair={"runtime":"0"*64,"build":"0"*64})),
        ]:
            with self.assertRaises(ValueError):
                compare.compare(dict(a,**c_upd),dict(ctrl_exp,**p_upd))

    def test_archived_metadata_migration_allows_only_registered_same_exe_pair(self):
        import compare, slot
        base_known=slot.manifest()
        real_ctrl=ROOT/"Cinder/runs/20261214-125317-337-1a63293e-control"
        real_all_present = all((ROOT/"Cinder/runs"/name/"result.json").is_file() for name in base_known["archived"])

        with tempfile.TemporaryDirectory() as tmp:
            if real_all_present:
                known = base_known
                runs_root = ROOT/"Cinder/runs"
                ctrl_dir = real_ctrl
                card_name = "20261215-021149-688-3f0df1a8-card"
            else:
                runs_root = Path(tmp)
                seed_sha = base_known["seed"]
                r1_runtime = "2ab2b16f1e44f5ba8ba3788d3a9b80a1767aa7943e182a4c75db27610c8cdd0d"
                r1_old_build = "a5b2c236c57ad1a4b16c45a1e5c76b04ac83e0e35cc66ac075de1204a8d68c20"
                r1_new_build = "6d8ea1a09a6f259256befdbb2f8be652747b754ff589965c52528a9ffb320d35"
                r2_pair = {
                    "runtime": "5cff3fd717c1e4270f0b2eab6076523f6c4928ac08df3a8299b1c67d2e70bf71",
                    "build": "20dab54adf07950eaa8e6efd695c022a9b698b79fec7fa97071ef0b82c00d4ca",
                }
                ctrl_dir, ctrl_sha = af.build_archived_run(
                    runs_root, "20261214-125317-337-1a63293e-control",
                    mode="control", commit="next-r1",
                    pair={"runtime": r1_runtime, "build": r1_old_build}, seed_sha=seed_sha,
                )
                card_name = "20261215-021149-688-3f0df1a8-card"
                _, card_sha = af.build_archived_run(
                    runs_root, card_name,
                    mode="card", commit="next-r1",
                    pair={"runtime": r1_runtime, "build": r1_new_build}, seed_sha=seed_sha,
                    utc="20261215-021149-688", started="2026-12-15T02:11:49.688000+00:00", ended="2026-12-15T02:15:00.000000+00:00",
                )
                r2_name = "20261215-030138-636-a4131bcd-control"
                _, r2_sha = af.build_archived_run(
                    runs_root, r2_name,
                    mode="control", commit="next-r2", pair=r2_pair, seed_sha=seed_sha,
                    utc="20261215-030138-636", started="2026-12-15T03:01:38.636000+00:00", ended="2026-12-15T03:05:00.000000+00:00",
                )
                known = dict(
                    base_known,
                    archived={
                        ctrl_dir.name: {
                            "commit": "next-r1",
                            "pair": {"runtime": r1_runtime, "build": r1_old_build},
                            "migrated_to": {
                                "runtime": r1_runtime,
                                "build": r1_new_build,
                                "reason": "目录合并仅更新 BUILD.txt 源码路径元数据，运行程序逐字节一致",
                            },
                            "result_sha": ctrl_sha,
                        },
                        card_name: {
                            "commit": "next-r1",
                            "pair": {"runtime": r1_runtime, "build": r1_new_build},
                            "result_sha": card_sha,
                        },
                        r2_name: {
                            "commit": "next-r2",
                            "pair": r2_pair,
                            "result_sha": r2_sha,
                        },
                    },
                )

            with patch.object(slot, "manifest", return_value=known):
                ctrl=report.validate(ctrl_dir)
                self.assertEqual(ctrl["pair"],known["archived"][ctrl["run"]]["pair"])
                self.assertEqual(ctrl["commit"],"next-r1")
                self.assertTrue(ctrl["pair"]["build"].startswith("a5b2c236"))
                self.assertIsNotNone(ctrl["archived_migration"])
                mig=known["archived"][ctrl["run"]]["migrated_to"]
                same_exe_target={"runtime":mig["runtime"],"build":mig["build"]}
                probe=dict(
                    accepted=True,mode="pso",run="20261215-000000-000-deadbeef-pso",
                    commit=ctrl["commit"],settings=ctrl["settings"],pair=same_exe_target,seed=ctrl["seed"],
                    info=dict(adapter=ctrl["info"]["adapter"],driver=ctrl["info"]["driver"]),
                    sizes=ctrl["sizes"],attempts=[ctrl["attempts"][0]],
                    windows=[dict(w) for w in ctrl["windows"] if w["valid"] and w["raised"]][:2],
                )
                res=compare.compare(ctrl,probe)
                self.assertEqual(res["pairs"]["control"]["build"],known["archived"][ctrl["run"]]["pair"]["build"])
                self.assertEqual(res["pairs"]["probe"]["build"],same_exe_target["build"])
                self.assertEqual(res["pair_exception"]["kind"],"archived_build_metadata_migration")
                self.assertEqual(res["pair_exception"]["archived_run"],ctrl["run"])
                self.assertEqual(res["pair_exception"]["result_sha"],known["archived"][ctrl["run"]]["result_sha"])
                self.assertEqual(res["pair_exception"]["archived_build"],ctrl["pair"]["build"])
                self.assertEqual(res["pair_exception"]["target_build"],same_exe_target["build"])
                self.assertIn("BUILD.txt",res["pair_exception"]["reason"])

                # Same pair remains accepted with no exception.
                same_pair=compare.compare(ctrl,dict(probe,pair=ctrl["pair"]))
                self.assertIsNone(same_pair["pair_exception"])

                # Both archived generations retain their exact identities after daily promotion,
                # and control -> card migration comparison remains comparable within next-r1.
                self.assertTrue({"next-r1","next-r2"} <= {r["commit"] for r in known["archived"].values()})
                for name in known["archived"]:
                    validated=report.validate(runs_root/name)
                    self.assertTrue(validated["accepted"],name)
                    self.assertEqual(validated["commit"],known["archived"][name]["commit"],name)
                card_cmp=compare.compare(ctrl,report.validate(runs_root/card_name))
                self.assertEqual(card_cmp["pair_exception"]["kind"],"archived_build_metadata_migration")

                # Negative cases: cross-EXE/commit (next-r1 vs next-r2), unknown build, forged session name,
                # altered digests/migration, different EXE, settings, seed, driver, adapter, FSR sizes, disjoint load.
                bad_build=dict(same_exe_target,build="0"*64)
                bad_exe=dict(same_exe_target,runtime="1"*64)
                for c_upd,p_upd in [
                    ({},dict(pair=known["next"])),
                    ({},dict(commit=slot.COMMIT,pair=known["next"])),
                    ({},dict(pair=bad_build)),
                    ({},dict(pair=bad_exe)),
                    (dict(run="20261214-125317-337-1a63293e-forged-control"),{}),
                    (dict(result_sha="0"*64),{}),
                    (dict(archived_migration=None),{}),
                    (dict(archived_migration=dict(ctrl["archived_migration"],result_sha="0"*64)),{}),
                    ({},dict(settings=dict(probe["settings"],tree_quality="medium"))),
                    ({},dict(seed="0"*64)),
                    ({},dict(info=dict(adapter=ctrl["info"]["adapter"],driver="99.0.0.0"))),
                    ({},dict(info=dict(adapter="Other GPU",driver=ctrl["info"]["driver"]))),
                    ({},dict(sizes={"1920x1080":1})),
                    ({},dict(windows=[dict(probe["windows"][0],draws=100)])),
                    (dict(windows=[dict(probe["windows"][0],draws=3500)]),dict(windows=[dict(probe["windows"][0],draws=10500)])),
                ]:
                    with self.assertRaises(ValueError):
                        compare.compare(dict(ctrl,**c_upd),dict(probe,**p_upd))

    def test_archived_run_tamper_in_temp_copy_is_rejected(self):
        import slot
        base_known = slot.manifest()
        real_src=ROOT/"Cinder/runs/20261214-125317-337-1a63293e-control"
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            if (real_src/"result.json").is_file():
                dst = tmp_dir / real_src.name
                shutil.copytree(real_src, dst)
                known = base_known
            else:
                pair = {"runtime": "2" * 64, "build": "a" * 64}
                dst, res_sha = af.build_archived_run(
                    tmp_dir, "20261214-125317-337-1a63293e-control",
                    mode="control", commit="next-r1", pair=pair, seed_sha=base_known["seed"],
                )
                known = dict(
                    base_known,
                    archived={dst.name: {"commit": "next-r1", "pair": pair, "result_sha": res_sha}},
                )
            with patch.object(slot, "manifest", return_value=known):
                self.assertTrue(report.validate(dst)["accepted"])
                for rel,edit in [
                    ("result.json",lambda b:b.replace(b'"exited_zero"',b'"failed"',1)),
                    ("attempt-1/state.json",lambda b:b+b" "),
                    ("attempt-1/stdout.log",lambda b:b+b"x"),
                ]:
                    p=dst/rel
                    old=p.read_bytes()
                    try:
                        p.write_bytes(edit(old))
                        with self.assertRaises(ValueError):
                            report.validate(dst)
                    finally:
                        p.write_bytes(old)

    def test_collect_prior_risks_filters_by_time_and_acceptance(self):
        real_ctrl=ROOT/"Cinder/runs/20261214-125317-337-1a63293e-control"
        with tempfile.TemporaryDirectory() as fixture_tmp:
            if (real_ctrl/"result.json").is_file() and (real_ctrl/"report.json").is_file():
                base_runs = ROOT/"Cinder/runs"
                ctrl_dir = real_ctrl
            else:
                base_runs = Path(fixture_tmp)
                non_quad = [
                    "b655edaf00dece847dfa0615c3294ba0",
                    *(f"1000000000000000000000000000000{i}" for i in range(9)),
                ]
                quad = [
                    "04c692d191529d9136d510e010243c9b",
                    "fc8c0263ad2692afff4e20655860dc81",
                    *(f"2000000000000000000000000000000{i}" for i in range(4)),
                ]
                ctrl_dir = af.write_prior_risk_run(
                    base_runs,
                    "20261214-125317-337-1a63293e-control",
                    ended="2026-12-14T12:57:51.464083+00:00",
                    non_quad_keys=non_quad,
                    quad_keys=quad,
                )

            # After CONTROL ended (2026-12-14T12:57:51Z), CONTROL's 10 non-quad + 6 quad + legacy 8+3 are included.
            after=report.collect_prior_risks(before_utc="2026-12-14T13:00:00+00:00", runs_dir=base_runs)
            self.assertEqual(after["summary"]["by_source"]["run:"+ctrl_dir.name],16)
            self.assertEqual(after["summary"]["by_source"]["legacy:review/p01/replay.csv"],11)
            self.assertEqual(after["summary"]["by_quad"],{"non_quad":18,"quad":9,"unknown":0})
            self.assertIn("b655edaf00dece847dfa0615c3294ba0",after["prior"])
            # Quad keys from CONTROL must NOT enter prior.
            self.assertNotIn("04c692d191529d9136d510e010243c9b",after["prior"])
            self.assertNotIn("fc8c0263ad2692afff4e20655860dc81",after["prior"])
            self.assertEqual(len(after["prior"]),18)

            # Earlier cutoff or exclude_run excludes CONTROL (no future/self leakage).
            earlier=report.collect_prior_risks(before_utc="2026-12-14T12:57:51.464083+00:00", runs_dir=base_runs)
            self.assertNotIn("run:"+ctrl_dir.name,earlier["summary"]["by_source"])
            self.assertEqual(earlier["summary"]["prior_keys"],8)
            excluded=report.collect_prior_risks(before_utc="2026-12-14T13:00:00+00:00",exclude_run=ctrl_dir.name, runs_dir=base_runs)
            self.assertEqual(excluded["summary"]["prior_keys"],8)

            # Unverified / accepted=False / tampered state_sha runs in temp runs_dir are excluded.
            with tempfile.TemporaryDirectory() as tmp:
                runs=Path(tmp)
                # 1. Valid earlier copy
                ok_dir=runs/ctrl_dir.name
                shutil.copytree(ctrl_dir,ok_dir)
                # 2. Rejected run (accepted=False)
                bad_dir=runs/"20261214-120000-000-deadbeef-control"
                shutil.copytree(ctrl_dir,bad_dir)
                r_json=json.loads((bad_dir/"result.json").read_text("utf-8"))
                r_json["run"]=bad_dir.name
                (bad_dir/"result.json").write_text(json.dumps(r_json),"utf-8")
                rep_json=json.loads((bad_dir/"report.json").read_text("utf-8"))
                rep_json["run"]=bad_dir.name
                rep_json["accepted"]=False
                (bad_dir/"report.json").write_text(json.dumps(rep_json),"utf-8")
                # 3. Tampered state_sha run
                tamp_dir=runs/"20261214-121000-000-cafebabe-control"
                shutil.copytree(ctrl_dir,tamp_dir)
                r2=json.loads((tamp_dir/"result.json").read_text("utf-8"))
                r2["run"]=tamp_dir.name
                r2["attempts"][0]["state_sha"]="0"*64
                (tamp_dir/"result.json").write_text(json.dumps(r2),"utf-8")
                rep2=json.loads((tamp_dir/"report.json").read_text("utf-8"))
                rep2["run"]=tamp_dir.name
                rep2["attempts"][0]["state_sha"]="0"*64
                (tamp_dir/"report.json").write_text(json.dumps(rep2),"utf-8")

                res=report.collect_prior_risks(before_utc="2026-12-14T13:00:00+00:00",runs_dir=runs,include_legacy=False)
                self.assertEqual(list(res["summary"]["by_source"]),["run:"+ctrl_dir.name])
                self.assertEqual(res["summary"]["prior_keys"],10)

    def test_actual_meter_first_sample(self):
        log=ROOT/"Cinder/qa/meter.log"
        import re
        data=faults.clean(report.text_lines(log))
        n=next(n for n,l in enumerate(data,1) if "times between presents" in l)
        pid=int(re.search(r"pid=(\d+)",next(l for l in data if "next sample:" in l))[1])
        r=dict(start_line=1,line=n,end_line=n,report_frames=100,frames=99,p50=50.,p95=50.,p99=50.,worst=50.)
        self.assertEqual(metrics.sample(data,r,pid),[50000]*99)
        metrics.costs(data,r,len(data)+1,"upload")
        self.assertEqual(r["raw"]["sizes"],{"2224x1248":5})
        self.assertEqual(r["copy_exact"]["totals"]["frames"],100)
        self.assertEqual(len(r["costs"]),7)

    def test_actual_probe_separation(self):
        d=ROOT/"Cinder/qa"
        for mode in ("card","control","invalid","upload","cache"):
            data=faults.clean(report.text_lines(d/f"probe-{mode}.log"))
            self.assertEqual(sum("cpu5 upload:" in l for l in data),int(mode=="upload"))
            self.assertEqual(sum("cpu5 cache window:" in l for l in data),int(mode=="cache"))
            self.assertEqual(sum("next cost:" in l for l in data),7*int(mode=="upload"))

    def test_validator_refuses_zero_frequency_and_duplicate_queued_metadata(self):
        data=example("card")
        with self.assertRaises(ValueError):
            Measurements().parse([l.replace("hz=1000","hz=0") for l in data],"card")
        with self.assertRaises(ValueError):
            Measurements().parse([*data,data[-1]],"card")
