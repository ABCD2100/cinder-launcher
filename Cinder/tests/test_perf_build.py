import io
from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest
from unittest.mock import patch

import perf_build as perf


class PerfBuild(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "test path"
        self.root.mkdir()
        self.tool = self.root / "llvm-profdata.exe"
        self.tool.write_bytes(b"stub")
        self.enterContext(patch.object(perf, "ROOT", self.root))
        self.enterContext(patch.object(perf.build, "environment", side_effect=lambda: {
            "RUSTFLAGS": "-C target-cpu=x86-64-v3", "CARGO_ENCODED_RUSTFLAGS": "old",
            "LLVM_PROFILE_FILE": "stale"}))
        self.commands = self.enterContext(patch.object(perf.subprocess, "run", side_effect=self.simulate))
        self.enterContext(patch("sys.stdout", new_callable=io.StringIO))
        self.enterContext(patch("sys.stderr", new_callable=io.StringIO))

    def simulate(self, cmd, *, cwd, check, env=None):
        self.assertTrue(check)
        self.assertEqual(cwd, perf.build.SRC)
        if cmd[0] == "cargo":
            profile = cmd[cmd.index("--profile") + 1]
            exe = Path(env["CARGO_TARGET_DIR"]) / perf.TARGET / profile / "cinder.exe"
            exe.parent.mkdir(parents=True, exist_ok=True)
            exe.write_bytes(b"stub")
        elif cmd[0] == self.tool:
            self.assertEqual(cmd[1:3], ["merge", "-o"])
            cmd[3].write_bytes(b"merged")
        else:
            self.assertEqual(cmd[1:], ["translate", self.root])
            Path(env["LLVM_PROFILE_FILE"]).write_bytes(b"raw")

    def test_plain_build_preserves_thin_release_and_isolates_fat(self):
        profiles = tomllib.loads((perf.build.SRC / "Cargo.toml").read_text("utf-8"))["profile"]
        self.assertEqual(profiles["release"]["lto"], "thin")
        self.assertEqual(profiles["fat"]["inherits"], "release")
        self.assertEqual(profiles["fat"]["lto"], "fat")
        perf.main(["build", "--profile", "release"])
        cmd = self.commands.call_args.args[0]
        self.assertIn("--locked", cmd)
        self.assertEqual(cmd[cmd.index("--target") + 1], perf.TARGET)
        self.assertEqual(cmd[cmd.index("--profile") + 1], "release")
        env = self.commands.call_args.kwargs["env"]
        self.assertNotIn("RUSTFLAGS", env)
        self.assertNotIn("LLVM_PROFILE_FILE", env)
        self.assertEqual(env["CARGO_ENCODED_RUSTFLAGS"], "-Ctarget-cpu=x86-64-v3")

    def test_training_cycle_and_stale_profiles(self):
        def stage(action, *args):
            perf.main([action, "--cpu", "native", *args])
            return self.commands.call_args.kwargs.get("env", {})

        gen = stage("generate")
        raw = Path(gen["CARGO_TARGET_DIR"]).parent / "raw"
        prefix = "-Ctarget-cpu=native\x1f"
        self.assertEqual(gen["CARGO_ENCODED_RUSTFLAGS"], prefix + f"-Cprofile-generate={raw}")
        with self.assertRaises(SystemExit):
            stage("generate")
        with self.assertRaises(SystemExit):
            stage("merge", "--llvm-profdata", str(self.tool))
        for _ in range(2):
            stage("sample", "--input", str(self.root))
        stage("merge", "--llvm-profdata", str(self.tool))
        cmd = self.commands.call_args.args[0]
        self.assertEqual(len(cmd[4:]), 2)
        self.assertEqual(cmd[4:], sorted(raw.glob("*.profraw")))
        use = stage("use")
        merged, = raw.parent.glob("*.profdata")
        self.assertEqual(use["CARGO_ENCODED_RUSTFLAGS"], prefix + f"-Cprofile-use={merged}")
        self.assertNotEqual(use["CARGO_TARGET_DIR"], gen["CARGO_TARGET_DIR"])
        with self.assertRaises(SystemExit):
            perf.main(["use"])  # Other CPU.
        stage("sample", "--input", str(self.root))
        with self.assertRaises(SystemExit):
            stage("use")
        stage("merge", "--llvm-profdata", str(self.tool))
        self.assertNotEqual(stage("use")["CARGO_ENCODED_RUSTFLAGS"], use["CARGO_ENCODED_RUSTFLAGS"])

    def test_failed_or_empty_sample_cannot_enter_merge(self):
        perf.main(["generate"])
        raw = Path(self.commands.call_args.kwargs["env"]["CARGO_TARGET_DIR"]).parent / "raw"
        self.commands.side_effect = subprocess.CalledProcessError(1, "translate")
        with self.assertRaises(SystemExit):
            perf.main(["sample", "--input", str(self.root)])
        self.commands.side_effect = None
        with self.assertRaises(SystemExit):
            perf.main(["sample", "--input", str(self.root)])
        self.assertEqual(list(raw.glob("*.profraw")), [])
        (raw / "empty.profraw").touch()
        with self.assertRaises(SystemExit):
            perf.main(["merge", "--llvm-profdata", str(self.tool)])

    def test_invalid_options_do_not_run_tools(self):
        for argv in [["build", "--cpu", "other"], ["generate", "--session", "../outside"],
                     ["sample"], ["build", "--input", "file"], ["run"], ["use"]]:
            with self.assertRaises(SystemExit):
                perf.main(argv)
        self.commands.assert_not_called()
