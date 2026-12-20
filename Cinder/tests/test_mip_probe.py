"""Synthetic only: no external process, real title, user data or installed binaries."""
import contextlib
import io
import json
import os
from pathlib import Path
import stat
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

import entry
import faults
import metrics
import mip_probe as probe
import report
import session
import slot
from tests.test_measurements import example


def mip_row():
    values = [100, 2, 192, 96, 2, 193, 9216, 1, 96, 384, 384, 4, 100, 1, 20, 5, 200]
    return "cpu5 mip: " + " ".join(f"{k}={v}" for k, v in zip(metrics.MIP_KEYS, values))


class Synthetic(unittest.TestCase):
    def setUp(self):
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        home = self.home = root / "Cinder"
        spin = self.spin = home / "isolated"
        (spin / "baseline").mkdir(parents=True)
        (spin / "cache/pipelines").mkdir(parents=True)
        (spin / "baseline/seed.txt").write_bytes(b"fixed")
        (spin / "game-dir.txt").write_text(str(root / "fake"), encoding="utf-8")
        (spin / "controls.ini").write_bytes(b"controls")
        files = {n: slot.sha(spin / n) for n in ("baseline/seed.txt","game-dir.txt","controls.ini")}
        self.seed = home / "seed.json"
        self.seed.write_text(json.dumps(dict(settings=dict(detail="high"),files=files)), "utf-8")
        targets = {"runtime":home/"ordinary.txt", "build":home/"label.txt"}
        for k,p in targets.items():
            p.write_text(k,"ascii")
        original = {k:slot.sha(p) for k,p in targets.items()}
        self.known = {"next":original,"seed":slot.sha(self.seed)}
        self.enterContext(patch.multiple(slot,ROOT=root,HOME=home,SPIN=spin,TARGET=targets,
                                         manifest=Mock(return_value=self.known),idle=Mock()))
        self.enterContext(patch.multiple(session,HOME=home,SPIN=spin,priority=Mock(return_value="AboveNormal"),
                                         sample=Mock(side_effect=OSError("synthetic: no sampler"))))
        self.enterContext(patch.object(report,"HOME",home))
        self.enterContext(patch.multiple(probe,CACHE=spin/"mip-cache",RUNTIME_PATH=home/"probe.txt",
                                         verify=Mock()))
        self.enterContext(patch.dict(os.environ,{"CINDER_OPT_SENDPREP":"1","CINDER_OPT_MIP_INDEX":"1",
                                                 "CINDER_CACHE_DIR":"daily","CINDER_DATA_DIR":"daily"}))
        old = Path.is_file
        virtual = {root/"fake/game_scarlett_master.exe", home/"bin/sdl/SDL3.dll"}
        self.enterContext(patch.object(Path,"is_file",lambda p: p in virtual or old(p)))
        self.calls = []
        self.rows = [mip_row()]
        self.cold = False
        self.swap = False
        self.popen = self.enterContext(patch.object(subprocess,"Popen",side_effect=self.capture))

    def capture(self,args,**kw):
        self.calls.append((args,kw["env"]))
        assert kw["cwd"] == self.spin and args[0] in (probe.RUNTIME_PATH,slot.TARGET["runtime"])
        env = kw["env"]
        flags = " ".join(f"{k}=" + ("<path>" if k.removeprefix("CINDER_") in (*session.PATH_KEYS,"CONTROLS_INI") else v)
                         for k,v in env.items() if k.startswith("CINDER_"))
        mip = args[0] == probe.RUNTIME_PATH
        use_probe = mip and not self.swap
        commit = probe.COMMIT if use_probe else slot.COMMIT
        pair = probe.PAIR if use_probe else self.known["next"]
        lines = [f"cinder build fixture, commit {commit}", "exe fixture SHA-256 "+pair["runtime"],
                 "launch --execute no --console "+flags, "gpu Fixture (vendor 0), driver A",
                 "settings fixture options set: detail=high",
                 "the title's own values: object_detail_distance=1, grass_lod=1, small_cull_threshold=1",
                 "recording threads: 6 ready", "host pipeline workers: started workers=8",
                 "safe entry: menu driver calls complete=true wall_ms=90000 slow=32"]
        hold = self.cold and len(self.calls)==1
        if hold:
            lines.append(faults.COLD+" made=42 driver_us=120000000")
        else:
            lines.extend(example("upload",pid=777))
            if mip:
                lines.extend(self.rows)
        kw["stdout"].write(("\n".join(lines)+"\n").encode())
        return Mock(pid=777,wait=Mock(return_value=73 if hold else 0))

    def latest(self):
        return max((self.home/"runs").iterdir())

    def test_mip_end_to_end(self):
        self.assertEqual(entry.execute("mip"),0)
        run = self.latest()
        args,env = self.calls[0]
        self.assertEqual(self.popen.call_count,1)
        self.assertEqual(args[0],probe.RUNTIME_PATH)
        self.assertEqual(args[3:],["--execute","--","-skipToIIS"])
        self.assertEqual(env["CPU5_DIAG_MODE"],"upload")
        self.assertEqual(env["CINDER_CACHE_DIR"],str(probe.CACHE))
        self.assertEqual(env["CINDER_DATA_DIR"],str(run/"data"))
        self.assertEqual((run/"data/seed.txt").read_bytes(),b"fixed")
        self.assertTrue((probe.CACHE/"pipelines").is_dir())
        self.assertFalse(any((self.spin/"cache/pipelines").iterdir()))
        self.assertNotIn("CINDER_OPT_SENDPREP",env)
        self.assertNotIn("CINDER_OPT_MIP_INDEX",env)
        self.assertTrue(run.name.endswith(probe.SUFFIX))
        t = report.validate(run)
        self.assertEqual((t["commit"],t["pair"]),(probe.COMMIT,probe.PAIR))
        self.assertEqual(t["windows"][0]["mip_probe"]["eligible_lookups"],1)
        self.assertIn("MIP 批次探针",report.describe(t))
        self.assertEqual(entry.execute("report"),0)
        self.assertEqual(report.read(run/"report.json")["variant"],probe.COMMIT)

    def test_ordinary_upload_unchanged(self):
        self.assertEqual(entry.execute("upload"),0)
        args,env = self.calls[0]
        self.assertEqual(args[0],slot.TARGET["runtime"])
        self.assertEqual(env["CINDER_CACHE_DIR"],str(self.spin/"cache"))
        self.assertFalse(probe.CACHE.exists())
        t = report.validate(self.latest())
        self.assertEqual((t["commit"],t["pair"]),(slot.COMMIT,self.known["next"]))
        self.assertNotIn("variant",t)
        self.assertNotIn("mip_probe",t["windows"][0])

    def test_only_verified_cold_hold_retries_same_profile(self):
        self.cold = True
        self.assertEqual(entry.execute("mip"),0)
        self.assertEqual(len(self.calls),2)
        args,env = self.calls[0]
        for n,(actual,values) in enumerate(self.calls,1):
            controls = self.latest()/f"attempt-{n}"/"controls.ini"
            self.assertEqual((actual,values),(args,dict(env,CINDER_CONTROLS_INI=str(controls))))
            self.assertEqual(controls.read_bytes(),b"controls")
        self.assertEqual(len(report.validate(self.latest())["attempts"]),2)

    def test_missing_duplicate_or_wrong_window_rejected(self):
        for rows in ([],[mip_row(),mip_row()],[mip_row().replace("frames=100","frames=99")]):
            self.rows = rows
            with self.subTest(rows=rows):
                self.assertNotEqual(entry.execute("mip"),0)
                self.assertFalse(report.read(self.latest()/"report.json")["accepted"])

    def test_wrong_runtime_record_cannot_pass(self):
        self.swap = True
        self.assertNotEqual(entry.execute("mip"),0)
        self.assertEqual(report.read(self.latest()/"result.json")["status"],"identity_mismatch")
        self.assertEqual(len(self.calls),1)

    def test_relabel_rejected(self):
        self.assertEqual(entry.execute("mip"),0)
        run = self.latest()
        result = report.read(run/"result.json")
        for changes in [dict(variant="next-r2"),dict(trial="control"),dict(experiments=["sendprep"])]:
            session.write_json(run/"result.json",dict(result,**changes))
            self.assertRaises(ValueError,report.validate,run)
        session.write_json(run/"result.json",result)
        state_path = run/"attempt-1/state.json"
        state = report.read(state_path)
        session.write_json(state_path,dict(state,pair=self.known["next"]))
        result["attempts"][0]["state_sha"] = slot.sha(state_path)
        session.write_json(run/"result.json",result)
        self.assertRaises(ValueError,report.validate,run)

    def test_bad_cache_link_and_experiment_rejected_before_launch(self):
        self.assertRaises(ValueError,entry.execute,"mip",("sendprep",))
        self.assertRaises(ValueError,session.run_test,"control",mip=True)
        probe.CACHE.mkdir()
        alias = probe.CACHE/"alias"
        alias.write_bytes(b"ordinary fixture")
        real = Path.lstat
        for count, attrs in [(2,0),(1,stat.FILE_ATTRIBUTE_REPARSE_POINT)]:
            # No link privileges or actual reparse points needed in the test directory.
            def metadata(p):
                if p==alias:
                    return Mock(st_mode=stat.S_IFREG,st_nlink=count,st_file_attributes=attrs)
                return real(p)
            with self.subTest(count=count,attrs=attrs), patch.object(Path,"lstat",metadata):
                self.assertRaisesRegex(ValueError,"拒绝链接",entry.execute,"mip")
        self.assertFalse(self.calls)

    def test_bad_daily_pair_or_candidate_never_falls_back(self):
        probe.verify.side_effect = ValueError("pin")
        self.assertRaisesRegex(ValueError,"pin",entry.execute,"mip")
        probe.verify.side_effect = None
        slot.TARGET["build"].write_bytes(b"changed")
        self.assertRaises(ValueError,entry.execute,"mip")
        self.assertFalse(self.calls)

    def test_unexpected_or_changed_dependency_rejected(self):
        root = self.home/"fixture"
        root.mkdir()
        (root/"test.txt").write_bytes(b"changed")
        self.assertRaises(ValueError,probe._check_tree,root,"0"*64)


if __name__ == "__main__":
    unittest.main()
