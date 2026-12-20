"""Fault injection only against a self-contained C# stub tree. Never call the real entry here."""
import contextlib
from unittest.mock import patch
import os
import unittest

import entry
import report
import session
import slot
from tools import lab
import verify_package


@contextlib.contextmanager
def selected(root):
    assert root.parent==slot.HOME/"qa" and root.name.startswith("stub-")
    home=root/"Cinder"
    pkg=home/"package"
    target=dict(runtime=root/"Cinder/bin"/slot.EXE,build=root/"Cinder"/slot.BUILD)
    assert (root/"stub game/game_scarlett_master.exe").read_bytes()==b"stub"
    assert slot.sha(target["runtime"])!=slot.sha(slot.TARGET["runtime"])
    with (patch.multiple(slot,HOME=home,ROOT=root,SPIN=home/"isolated",PKG=pkg,TARGET=target,
                         MANIFEST_SHA=slot.sha(pkg/"hashes.json")),
          patch.multiple(session,HOME=home,SPIN=home/"isolated"),
          patch.object(report,"HOME",home),patch.dict(os.environ,{"NEXT_FIXTURE":"normal"})):
        yield


class SessionTests(unittest.TestCase):
    def test_package_checks_the_launcher_independently_of_the_runtime(self):
        launcher = slot.ROOT / "CinderLauncher.exe"
        self.assertFalse(launcher.exists())
        launcher.write_bytes(b"launcher fixture")
        try:
            expected = {"launcher": slot.sha(launcher)}
            verify_package.verify_launcher(expected)
            launcher.write_bytes(b"replaced launcher")
            with self.assertRaises(ValueError):
                verify_package.verify_launcher(expected)
            with self.assertRaises(KeyError):
                verify_package.verify_launcher({})
        finally:
            launcher.unlink()

    @classmethod
    def setUpClass(cls):
        cls.tree=lab.create()
        cls.context=selected(cls.tree)
        cls.context.__enter__()

    @classmethod
    def tearDownClass(cls):
        cls.context.__exit__(None,None,None)

    def setUp(self):
        self.assertEqual(slot.current(),slot.manifest()["next"])
        self.assertEqual(slot.ROOT,self.tree)

    def tearDown(self):
        self.assertEqual(slot.current(),slot.manifest()["next"])

    def test_missing_main_build_never_starts_or_replaces_the_exe(self):
        target=slot.TARGET["build"]
        temp=target.with_suffix(".missing")
        target.rename(temp)
        try:
            with patch.object(session,"attempt",side_effect=AssertionError("unexpected process")), self.assertRaises(FileNotFoundError):
                entry.execute("first")
            self.assertFalse(target.exists())
            self.assertEqual(slot.current()["runtime"],slot.manifest()["next"]["runtime"])
        finally:
            temp.rename(target)

    def test_reject_later_user_edit(self):
        for target in [*slot.TARGET.values(),slot.PKG/"hashes.json"]:
            old=target.read_bytes()
            try:
                target.write_bytes(old+b"user")
                with patch.object(session,"attempt",side_effect=AssertionError("unexpected process")), self.assertRaises(ValueError):
                    entry.execute("first")
                self.assertEqual(target.read_bytes(),old+b"user")
            finally:
                target.write_bytes(old)

    def test_racing_edit_on_the_second_file_is_preserved(self):
        original=session.attempt
        target=slot.TARGET["build"]
        old=target.read_bytes()
        def race(*args):
            target.write_bytes(old+b"user")
            return original(*args)
        try:
            with patch.object(session,"attempt",race), self.assertRaises(ValueError):
                entry.execute("first")
            self.assertEqual(target.read_bytes(),old+b"user")
            self.assertEqual(slot.current()["runtime"],slot.manifest()["next"]["runtime"])
            self.assertFalse((lab.latest(self.tree)/"attempt-1/stdout.log").exists())
        finally:
            target.write_bytes(old)

    def test_bad_seed_unexpected_user_script_and_modified_configuration_rejected_before_start(self):
        for f in ("baseline/seed.txt","baseline/extra","controls.ini","user.ps1","options.ini","user.env","game-dir.txt"):
            p=slot.SPIN/f
            old=p.read_bytes() if p.exists() else None
            p.write_bytes(b"changed")
            try:
                with patch.object(session,"attempt",side_effect=AssertionError("unexpected process")),self.assertRaises(ValueError):
                    entry.execute("first")
            finally:
                if old is None:
                    p.unlink()
                else:
                    p.write_bytes(old)

    def test_failed_merge_is_never_a_restart(self):
        with patch.dict(os.environ,{"NEXT_FIXTURE":"cold"}),patch.object(session,"merged",side_effect=OSError("merge fault")):
            with self.assertRaisesRegex(OSError,"merge fault"):
                entry.execute("first")
        run=lab.latest(self.tree)
        folder=run/"attempt-1"
        info=lab.read(folder/"state.json")
        self.assertEqual((info["exit"],info["state"],info["failed_at"]),(73,"failed","exited"))
        self.assertTrue((folder/"stdout.log").stat().st_size)
        self.assertIn("cold hold drained",(folder/"stderr.log").read_text("utf-8"))
        self.assertFalse((run/"attempt-2").exists())
        self.assertFalse((folder/"sessions").exists())
        self.assertRaises(ValueError,report.validate,run)

    def test_sampler_failure_cannot_lose_exit_and_archive(self):
        with patch.object(session,"sample",side_effect=OSError("no sampler")):
            self.assertEqual(entry.execute("first"),0)
        run=lab.latest(self.tree)
        r=report.validate(run)
        self.assertTrue(r["warnings"])
        self.assertIsNone(r["process"])
        self.assertEqual(r["attempts"][0]["exit"],0)

    def test_strict_rejects_wrong_pid_cross_stream_tamper_missing_tail_and_duplicates(self):
        self.assertEqual(entry.execute("first"),0)
        run=lab.latest(self.tree)
        f=run/"attempt-1"
        tail=next((f/"sessions").glob("*.log"))
        for path in (f/"stdout.log",f/"stderr.log",f/"state.json",tail):
            old=path.read_bytes()
            for edit in (old+b"changed",old.split(b"launcher session:")[0] if path==tail else old[:-10]):
                path.write_bytes(edit)
                with self.assertRaises((ValueError,KeyError)):
                    report.validate(run)
            path.write_bytes(old)
        duplicate=tail.parent/"other.log"
        duplicate.write_bytes(tail.read_bytes())
        with self.assertRaises(ValueError):
            report.validate(run)
        duplicate.unlink()
        result=lab.read(run/"result.json")
        for key,value in [("trial","cache"),("active_attempt",2),("status","running")]:
            session.write_json(run/"result.json",dict(result,**{key:value}))
            with self.assertRaises(ValueError):
                report.validate(run)
        result["attempts"][0]["pid"]+=1
        session.write_json(run/"result.json",result)
        with self.assertRaises(ValueError):
            report.validate(run)

    def test_busy_reader_retries_only_the_atomic_rename(self):
        path=self.tree/"retry.json"
        session.write_json(path,{"n":1})
        original=type(path).replace
        calls=[]
        def transient(src,dst):
            calls.append(src)
            if len(calls)<3:
                self.assertEqual(lab.read(path),{"n":1})
                raise PermissionError("busy reader")
            return original(src,dst)
        with patch.object(type(path),"replace",transient):
            session.write_json(path,{"n":2})
        self.assertEqual(len(calls),3)
        self.assertEqual(len(set(calls)),1)
        self.assertEqual(lab.read(path),{"n":2})
        with patch.object(type(path),"replace",side_effect=PermissionError("busy forever")), self.assertRaises(PermissionError):
            session.write_json(path,{"n":3})
        self.assertEqual(lab.read(path),{"n":2})

    def test_failed_state_write_after_exit_does_not_relaunch(self):
        real=session.write_json
        def fail(path,obj):
            if obj.get("state")=="exited":
                raise OSError("state write fault")
            real(path,obj)
        with patch.dict(os.environ,{"NEXT_FIXTURE":"cold"}),patch.object(session,"write_json",fail):
            self.assertRaises(OSError,entry.execute,"first")
        run=lab.latest(self.tree)
        self.assertEqual(lab.read(run/"result.json")["status"],"failed")
        self.assertEqual(lab.read(run/"attempt-1/state.json")["exit"],73)
        self.assertFalse((run/"attempt-2").exists())
