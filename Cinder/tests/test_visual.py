"""Mocked process boundary only. All writable paths live in a temporary tree."""
import contextlib
import hashlib
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

import numpy as np

import entry
import faults
import mip_probe
import report
import session
import slot
import visual
import visual_report
import visual_probe
from tests.test_measurements import example


def probe_pack(folder, count=1):
    folder.mkdir(parents=True)
    index, packs = [], []
    raw = bytearray()
    def sample(exe, role, place, fmt):
        name = f"f{frame}-e{exe}-{role}-{place}.prb"
        w = 1 if fmt else 4
        index.append(f"  copy file {name} role {role} place {place} resource 0x10 "
                     f"footprint {fmt} size {w}x1x1 box 0,0,{w},1 pitch 4 rows 1")
        packs.append(f"{name} pack-0.bin {len(raw)} 4 {w} 1 {fmt} 4 1")
        raw.extend(bytes([64,0,32,255]))
    for i in range(count):
        frame = 2090+i
        for exe, shader in enumerate(visual_probe.TREE, 1+3*i):
            index.append(f"exec {exe} frame {frame} program cs:{shader} what dispatch")
            sample(exe, "out", "uav-cs-2-3", 0)
        index.append(f"exec {3*i+3} frame {frame} program amd-fsr what render=2224x1248 jitter=0,0 seq={i+1} status=0")
        sample(3*i+3, "in", "color", 28)
        sample(3*i+3, "out", "color", 28)
    (folder/"pack-0.bin").write_bytes(raw)
    (folder/"packs.txt").write_text("\n".join(packs))
    (folder/"index.txt").write_text("\n".join(index))


def auto_pack(folder):
    folder.mkdir(parents=True)
    index, packs = [], []
    for i in range(2):
        frame = 2090+i
        index.append(f"frame {frame} flips - present 10 host-present 11")
        offset = 0
        for j, (role,place,fmt,size,box) in enumerate([
                ("out","uav-compute-1-1",0,"4x1",(0,0,4,1)),
                ("out","uav-compute-1-1",0,"4x1",(0,0,4,1)),
                ("in","color",10,"2224x1248",(222,299,1379,699)),
                ("in","mv",34,"2224x1248",(222,299,1379,699)),
                ("in","depth",41,"2224x1248",(222,299,1379,699)),
                ("out","color",67,"3840x2160",(384,518,2381,1210))]):
            exe = i*3+min(j,2)+1
            header = f"exec {exe} frame {frame} recorded-at-frame {frame} program "
            if j < 2:
                index.append(header+f"compute:{list(visual_probe.TREE)[j]} what dispatch")
            if j == 2:
                index.append(header+f"amd-fsr what render=2224x1248 jitter=0,0 seq={99+i} status=0")
            x,y,w,h = box
            pitch = 4 if not fmt else (w*(8 if fmt==10 else 4)+255)//256*256
            name = f"f{frame}-e{exe}-{role}-{place}.prb"
            index.append(f"  copy file {name} role {role} place {place} resource 0xa{j} host 0xb{j} "
                         f"format {fmt} footprint {fmt} size {size}x1 box {x},{y},{w},{h} pitch {pitch} rows {h}")
            packs.append(f"{name} pack-{i}.bin {offset} {pitch*h} {w} {h} {fmt} {pitch} {h}")
            offset += pitch*h
        with (folder/f"pack-{i}.bin").open("wb") as f:
            f.truncate(offset)
    (folder/"packs.txt").write_text("\n".join(packs))
    (folder/"index.txt").write_text("\n".join(index))


class VisualTests(unittest.TestCase):
    def setUp(self):
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        self.popen = self.enterContext(patch.object(subprocess, "Popen", side_effect=AssertionError))
        self.reports = Mock()
        self.reports.save.return_value = 0
        self.enterContext(patch.dict(sys.modules, visual_report=self.reports))

    def test_profiles(self):
        base = visual.settings("base")
        self.assertEqual(hashlib.sha256(base).hexdigest(),
                         "44301ccdb0f5ce3cdb46b28a1500579754d74abe9928ded7e5379142ad2d6b80")
        self.assertEqual(base, visual.settings("r3"))
        self.assertEqual(visual.identity("r3"), (mip_probe.RUNTIME_PATH, mip_probe.COMMIT, mip_probe.PAIR))
        self.assertNotEqual(visual.identity("r3")[0], slot.TARGET["runtime"])
        self.assertEqual(base, visual.settings("auto"))
        for line in (b"resolution = 3840x2160", b"frame_rate = 30", b"upscaler = fsr",
                     b"upscaler_mode = balanced", b"frame_generation = off"):
            self.assertIn(line, base.splitlines())
        for name, key, old, new in (("tree","tree_quality","high","default"),
                                    ("quality","upscaler_mode","balanced","quality"),
                                    ("soft","shadow_soft_shadows","medium","high"),
                                    ("dynamic","rt_dynamic_shadows","off","on")):
            self.assertEqual(visual.settings(name),
                             base.replace(f"{key} = {old}".encode(), f"{key} = {new}".encode()))
        self.assertRaises(ValueError, visual.settings, "unknown")

    def test_auto_coverage_and_missing_tail(self):
        run = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(slot, "ROOT", run))
        folder = run/"attempt-1/frames/record-toggle-2090"
        auto_pack(folder)
        rows = [dict(seq=n,status=0,render="2224x1248",jitter="0,0",mv="2224x1248/18",
                     depth="2224x1248/28",local="12:01") for n in (99,100)]
        def analyze():
            return visual_probe.analyze(folder, rows, 2090, 100, automatic=True)
        with patch.object(visual_probe, "_decode", side_effect=AssertionError):
            result = analyze()
            self.assertEqual((result["planned"],result["adjacent"],result["missing"]),(2,1,0))
            valid = (folder/"index.txt").read_text()
            (folder/"index.txt").write_text(valid+"".join(f"\nframe {n} flips - present 11 host-present 12"
                                                           for n in range(2092,2098)))
            result = analyze()
            self.assertEqual((result["planned"], result["missing"]),(4,2))
            packs = (folder/"packs.txt").read_text()
            (folder/"packs.txt").write_text(packs.rsplit("\n",1)[0])
            result = analyze()
            self.assertEqual((result["frames"],result["lost"],result["missing"]),(1,1,3))
            (folder/"packs.txt").write_text(packs)
            (folder/"index.txt").write_text(valid.replace("222,299,1379","221,299,1379"))
            self.assertRaises(ValueError, analyze)
            (folder/"index.txt").write_text(valid.replace("jitter=0,0","jitter=0,1"))
            self.assertRaises(ValueError, analyze)
            (folder/"index.txt").write_text(valid)
        start = "r4 auto: first=2090"
        for triggers in ([],[start,start],[start,"r4 probe: presents 1..=60 key=F3"]):
            self.assertRaises(ValueError,visual_report.decode_auto,run,dict(probe_attempt=1,triggers=triggers),rows)
        data = dict(probe_attempt=1,triggers=[start,"r4 auto: stop=limit frame=2091"])
        with patch.object(visual_probe,"_decode"):
            self.assertRaises(ValueError,visual_report.decode_auto,run,data,rows)
        self.assertEqual(data["auto"]["stop"],"limit")
        self.assertTrue((run/"auto.csv").is_file())

    def test_drive_uses_release_without_capture(self):
        self.fixture()
        with patch.dict("os.environ", dict(CINDER_CAPTURE="bad", CINDER_CAPTURE_WORLD="1",
                                           NEXT_VISUAL_PROBE="AUTO2/6", NEXT_CAPTURE="visual",
                                           CPU5_DIAG_MODE="upload", NEXT_PSO_OBSERVE="1")):
            self.assertRaises(ValueError, session.run_test, "visual", profile="drive", replay=b"drive")
            self.popen.assert_not_called()
            run, code = session.run_test("visual",profile="drive")
        self.assertEqual(code,0)
        self.assertEqual(self.popen.call_count,2)
        session.sample.assert_not_called()
        for call in self.popen.call_args_list:
            self.assertEqual(call.args[0][0],visual.RUNTIME_PATH)
            self.assertFalse(any(k.startswith(("CINDER_CAPTURE","NEXT_VISUAL_")) or k in
                             ("NEXT_CAPTURE","CPU5_DIAG_MODE","NEXT_PSO_OBSERVE","CINDER_INPUT_SCRIPT")
                             for k in call.kwargs["env"]))
        self.assertFalse(list(run.glob("attempt-*/frames")))
        settings = (run/"data"/visual.SETTINGS).read_text().splitlines()
        for item in ("tree_quality = high","imposter_quality = high","rt_dynamic_shadows = on",
                     "shadow_soft_shadows = high","directional_shadow_quality = high","bvh_quality = high",
                     "ssro_sample_count = 4","upscaler_mode = quality","frame_generation = off",
                     "motion_blur = off","texture_detail = full","resolution = 3840x2160",
                     "object_detail_distance = default","grass_lod = default","small_cull_threshold = default"):
            self.assertIn(item,settings)

    def test_drive_rejects_wrong_dimensions_and_telemetry(self):
        settings = ", ".join(f"{k} {v} (the title's low)" for k,v in visual.PROFILES["drive"].items())
        applied = "settings   the title's first settings apply: ours put in: "+settings
        context = "FSR: the title's upscaler context made max_render=2560x1440 max_upscale=3840x2160"
        visual_report.check_drive_settings([applied,context])
        for lines in ([context], [applied], [applied,context.replace("2560x1440","2224x1248")],
                      [applied.replace("imposter_quality high","imposter_quality medium"),context]):
            self.assertRaises(ValueError,visual_report.check_drive_settings,lines)
        with tempfile.TemporaryDirectory() as folder:
            for marker in ["r4 auto:", "next sample:", "r4 visual:", "CINDER_CAPTURE=<path>"]:
                self.assertRaises(ValueError,visual_report.check_drive,[marker],{"controls_sha":"x"},Path(folder))

    def test_auto_limits(self):
        with patch.object(session.shutil, "disk_usage") as disk:
            disk.return_value.free = (80 << 30)-1
            self.assertRaises(ValueError, session.check_auto_space, slot.HOME)
            disk.return_value.free += 1
            session.check_auto_space(slot.HOME)
        self.assertRaises(ValueError, session.run_test, "visual", profile="auto", replay=b"input")
        self.popen.assert_not_called()

    def test_check_and_rejections(self):
        with patch.object(slot, "exclusive", side_effect=AssertionError), patch.object(visual, "verify") as verify:
            self.assertEqual(entry.execute("visual-check"), 0)
            verify.assert_called_once_with("base")
        with patch.object(visual, "RUNTIME_SHA", "PENDING"):
            self.assertRaises(ValueError, visual.identity, "base")
        self.assertRaises(ValueError, entry.execute, "visual", ("sendprep",))
        self.assertRaises(ValueError, entry.execute, "control", profile="base")
        self.assertRaises(ValueError, session.run_test, "visual", profile="bad")
        self.popen.assert_not_called()

    def test_probe_incomplete_and_misaligned(self):
        self.fixture()
        folder = slot.HOME/"pack"
        probe_pack(folder)
        row = dict(seq=1,status=0,render="2224x1248",jitter="0,0")
        def read(**changes):
            return visual_probe.analyze(folder,[dict(row, **changes)],2090,24)
        self.assertEqual(read()["buffers"][0]["nonzero_bytes"],3)
        for change in [dict(seq=2), dict(jitter="0,1"), dict(status=1), dict(render="1x1")]:
            self.assertRaises(ValueError, read, **change)
        for file, changes in (("index.txt", [("frame 2090","frame 2089"), (" role in "," role out "),
                                            ("exec 2","exec 1"), ("copy file","copy refused")]),
                              ("packs.txt",[("pack-0.bin","../pack-0.bin"), (" 4 1 1 28", " 7 1 1 28")])):
            path = folder/file
            text = path.read_text()
            for src,dst in changes:
                self.assertIn(src,text)
                path.write_text(text.replace(src,dst))
                self.assertRaises(ValueError, read)
            path.write_text(text)
        (folder/"pack-0.bin").write_bytes(bytes(15))
        self.assertRaises(ValueError, read)

    def test_indirect_pack_and_correlation(self):
        self.fixture()
        folder = slot.HOME/"pack"
        probe_pack(folder)
        idx = folder/"index.txt"
        lines = idx.read_text().replace("resource 0x10 footprint 0", "resource 0x10 host 0x42 format 0 footprint 0")
        lines += ("\nexec 4 frame 2090 submission 2 list-in-submission 0 list 1 pos 0 recorded-at-frame 2090 "
                  "program foliage:d9b6b0349db3f236 what kind=10 max=1 stride=12 at=0x10 counted=0\n"
                  "  copy file f2090-e4-in-args.prb role in place args resource 0x10 host 0x42 format 0 "
                  "footprint 0 size 12x1x1 box 0,0,12,1 pitch 12 rows 1 state 0x0")
        idx.write_text(lines)
        with (folder/"packs.txt").open("a") as f:
            f.write("\nf2090-e4-in-args.prb pack-0.bin 16 12 12 1 0 12 1")
        with (folder/"pack-0.bin").open("ab") as f:
            f.write(bytes([2,0,0,0,1,0,0,0,1,0,0,0]))
        rows = [dict(seq=1,status=0,render="2224x1248",jitter="0,0")]
        result = visual_probe.analyze(folder,rows,2090,1)
        self.assertEqual(result["draws"][0]["commands"][0]["groups_x"],2)
        self.assertEqual(len(result["draws"][0]["candidates"]),2)
        idx.write_text(lines.replace("at=0x10","at=0x14"))
        self.assertRaises(ValueError,visual_probe.analyze,folder,rows,2090,1)

    def test_two_windows_keep_good_one(self):
        self.fixture()
        run = slot.HOME/"two"
        probe_pack(run/"attempt-1/frames/record-toggle-2090",60)
        data = dict(probe_attempt=1,triggers=["r4 probe: presents 2000..=2015 key=F4",
                                              "r4 probe: presents 2090..=2149 key=F3"])
        rows = [dict(seq=i+1,status=0,render="2224x1248",jitter="0,0") for i in range(60)]
        self.assertRaises(ValueError,visual_report.decode_windows,run,data,rows)
        self.assertIn("error", data["windows"][0])
        self.assertEqual(len(data["windows"][1]["sample"]["common_frames"]),60)

    def test_probe_formats_and_padding(self):
        import struct
        for fmt,raw in [(10,struct.pack("<4e",1,0,0,0)),(26,struct.pack("<I",15<<6)),
                        (24,struct.pack("<I",1023)),(87,bytes([0,0,255,0]))]:
            rgb=visual_probe.pixels(raw+bytes(8),1,1,fmt,len(raw)+8)
            self.assertTrue(np.array_equal(rgb, [[[1,0,0]]]))
        self.assertRaises(ValueError,visual_probe.pixels,bytes(4),1,1,0,4)

    def test_binary_allowlist(self):
        root = Mock()
        files = [Path(name) for name in (*mip_probe.DLLS, "cinder.exe", "cinder.pdb", ".cargo-lock", "deps")]
        with patch.object(mip_probe, "_root", return_value=root), patch.object(mip_probe, "_plain"):
            root.iterdir.return_value = files
            visual._check_binaries(Path("release"))
            for extra in ("other.DlL", "other.EXE"):
                root.iterdir.return_value = files + [Path(extra)]
                self.assertRaises(ValueError, visual._check_binaries, Path("release"))

    def fixture(self):
        seed = (slot.SPIN / "baseline" / visual.SETTINGS).read_bytes()
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        home = root / "Cinder"
        spin = home / "isolated"
        ini = spin / "baseline" / visual.SETTINGS
        ini.parent.mkdir(parents=True)
        ini.write_bytes(seed)
        (spin/"controls.ini").write_bytes(b"controls")
        (spin / "game-dir.txt").write_text(str(root), "utf-8")
        (home / "seed.json").write_bytes(b"seed")
        known = dict(next=dict(runtime="3"*64, build="r3"), seed=slot.sha(home / "seed.json"))
        self.enterContext(patch.multiple(slot, ROOT=root, HOME=home, SPIN=spin, idle=Mock(),
                                         TARGET=dict(runtime=home/"daily"), manifest=Mock(return_value=known)))
        self.enterContext(patch.multiple(session, HOME=home, SPIN=spin, priority=Mock(return_value="AboveNormal"),
                                         sample=Mock(side_effect=OSError)))
        self.enterContext(patch.object(report, "HOME", home))
        self.enterContext(patch.multiple(visual, RUNTIME_PATH=home/"release", RUNTIME_SHA="4"*64,
                                         verify=Mock(return_value={"baseline/"+visual.SETTINGS:slot.sha(ini),
                                                                   "controls.ini":slot.sha(spin/"controls.ini")})))
        self.enterContext(patch.object(Path, "is_file", return_value=True))
        self.popen.side_effect = self.capture
        return ini

    def capture(self, args, **kwargs):
        env = kwargs["env"]
        flags = " ".join(k+"="+("<path>" if k.removeprefix("CINDER_") in (*session.PATH_KEYS,"CONTROLS_INI","INPUT_SCRIPT","CAPTURE") else v)
                         for k,v in env.items() if k.startswith("CINDER_"))
        profile = "probe" if args[0]==visual.PROBE_PATH else "r3" if args[0]==mip_probe.RUNTIME_PATH else "base"
        if env.get("NEXT_VISUAL_PROBE") == "AUTO2/6":
            self.assertEqual(profile, "probe")
            profile = "auto"
        _,commit,pair = visual.identity(profile)
        lines = [f"cinder build fixture, commit {commit}", "exe fixture SHA-256 "+pair["runtime"],
                 "launch --execute no --console "+flags,
                 "safe entry: menu driver calls complete=true wall_ms=90000 slow=32"]
        cold = self.popen.call_count == 1
        if profile == "auto":
            self.assertNotIn("NEXT_VISUAL_CROP", env)
            lines.extend([visual.AUTO_ARMED, "r4 auto: first=2090"])
            auto_pack(Path(env["CINDER_CAPTURE"])/"record-toggle-2090")
        if profile == "probe":
            self.assertEqual(env["NEXT_VISUAL_PROBE"], "F3+60,F4+16")
            self.assertNotIn("NEXT_VISUAL_CROP", env)
            lines.append(visual.PROBE_ARMED)
            if not cold:
                lines.append("r4 probe: presents 2090..=2149 key=F3")
            probe_pack(Path(env["CINDER_CAPTURE"])/"record-toggle-2090",60)
        lines.append(faults.COLD+" driver_us=120000000" if cold else "in_world=true")
        kwargs["stdout"].write(("\n".join(lines)+"\n").encode())
        return Mock(pid=71, wait=Mock(return_value=73 if cold else 0))

    def test_controls_writeback_is_private_to_each_attempt(self):
        self.fixture()
        saved = slot.SPIN/"visual-controls.ini"
        saved.write_bytes(b"auto center")
        visual.verify.return_value["visual-controls.ini"] = slot.sha(saved)
        paths = []
        def edit(args, **kwargs):
            path = Path(kwargs["env"]["CINDER_CONTROLS_INI"])
            self.assertEqual(path.read_bytes(), b"auto center")
            paths.append(path)
            path.write_bytes(b"edited")
            return self.capture(args, **kwargs)
        self.popen.side_effect = edit
        self.assertEqual(entry.execute("visual", profile="tree"), 0)
        run = self.reports.save.call_args.args[0]
        self.assertEqual(paths, [run/f"attempt-{n}"/"controls.ini" for n in (1,2)])
        self.assertEqual((slot.SPIN/"controls.ini").read_bytes(), b"controls")
        self.assertEqual(saved.read_bytes(), b"auto center")
        self.assertTrue(all(p.read_bytes()==b"edited" for p in paths))

    def test_replay_needs_visual_mode_and_runtime_acknowledgement(self):
        self.fixture()
        script = b"f480 press A 450\n"
        self.assertRaises(ValueError,session.run_test,"control",replay=script)
        run,rc = session.run_test("visual",profile="tree",replay=script)
        self.assertNotEqual(rc,0)
        folder = run/"attempt-1"
        self.assertEqual((folder/"drive.txt").read_bytes(),script)
        self.assertIn("手柄回放",report.read(folder/"state.json")["header_error"])
        self.assertEqual(self.popen.call_args.kwargs["env"]["CINDER_CAPTURE"],str(folder/"frames"))
        def acknowledged(args, **kwargs):
            p = self.capture(args, **kwargs)
            kwargs["stderr"].write(b"input script: played on pad slot 0, which is connected from now on\n")
            return p
        self.popen.side_effect = acknowledged
        run,rc = session.run_test("visual",profile="tree",replay=script)
        self.assertEqual(rc,0)
        item = report.read(run/"result.json")["attempts"][0]
        folder = run/"attempt-1"
        _,commit,pair = visual.identity("tree")
        known = dict(slot.manifest(),next=pair)
        report.check_attempt(folder,item,run,"visual",1,known,commit)
        (folder/"drive.txt").write_bytes(b"changed")
        self.assertRaises(ValueError,report.check_attempt,folder,item,run,"visual",1,known,commit)

    def test_controls_change_after_verification_blocks_start(self):
        self.fixture()
        (slot.SPIN/"controls.ini").write_bytes(b"changed")
        self.assertRaises(ValueError, entry.execute, "visual", profile="base")
        self.popen.assert_not_called()

    def test_worker_retry_and_latest(self):
        ini = self.fixture()
        original = ini.read_bytes()
        with patch.object(sys, "argv", ["entry.py","visual","--worker"]):
            self.assertEqual(entry.main(), 0)
        run = self.reports.save.call_args.args[0]
        self.assertTrue(run.name.endswith("-visual-base"))
        self.assertEqual(self.popen.call_count, 2)
        for call in self.popen.call_args_list:
            self.assertEqual(call.args[0][0], visual.RUNTIME_PATH)
            env = call.kwargs["env"]
            self.assertEqual(env["NEXT_CAPTURE"], "visual")
            self.assertEqual(env["CINDER_CACHE_DIR"], str(slot.SPIN/"cache"))
            self.assertEqual(env["CINDER_DATA_DIR"], str(run/"data"))
        self.assertEqual(ini.read_bytes(), original)
        self.assertEqual((run/"data"/visual.SETTINGS).read_bytes(), visual.settings("base"))
        self.assertRaises(ValueError, report.validate, run)
        self.assertEqual(report.latest(), 0)
        self.assertEqual(self.reports.save.call_count, 2)
        self.reports.save.return_value = 2
        self.assertEqual(entry.execute("visual", profile="r3"), 2)
        self.assertEqual(self.popen.call_args.args[0][0], mip_probe.RUNTIME_PATH)
        self.assertEqual(self.popen.call_args.kwargs["env"]["NEXT_CAPTURE"], "1")

    def test_visual_archive_and_report(self):
        seed = (slot.HOME/"seed.json").read_bytes()
        self.fixture()
        (slot.HOME/"seed.json").write_bytes(seed)
        slot.manifest.return_value["seed"] = slot.sha(slot.HOME/"seed.json")
        self.reports.save.side_effect = visual_report.save
        self.enterContext(patch.object(session, "check_auto_space"))

        def capture(args, **kwargs):
            p = self.capture(args, **kwargs)
            if self.popen.call_count == 1:
                return p
            actual = report.read(slot.HOME/"seed.json")["settings"]
            actual.update(visual.BASE)
            actual.update(visual.PROFILES[profile])
            row = ", ".join(f"{k}={v}" for k,v in actual.items() if v!="default")
            dims = "2560x1440" if profile == "quality" else "2224x1248"
            lines = ["settings fixture options set: "+row, "recording threads: 6 ready",
                     "the title's own values: object_detail_distance=1, grass_lod=1, small_cull_threshold=1"]
            if profile == "drive":
                written = ", ".join(f"{k} {v} (the title's medium)"
                                    for k,v in visual.PROFILES["drive"].items() if k != "upscaler_mode")
                lines.extend(["settings       the title's first settings apply: ours put in: "+written,
                              "FSR: the title's upscaler context made max_render=2560x1440 max_upscale=3840x2160"])
            elif profile != "r3":
                lines += [f"2026-12-15T06:03:01.001Z INFO r4 visual: seq={n+1} frame={n} us={n*33333} "
                          f"status=0 render={dims} flags=41 reset=0 effective={int(n==1)} "
                          "reactive=bound transparency=absent shared=0 depth=2224x1248/1 "
                          "mv=2224x1248/2 scale=-1,1 jitter=0,0 tree=1 imp=1 tree_drop=0 "
                          "imp_drop=0 partial=0 no_src=0 stale=0 none_drawn=0" for n in range(100)]
            if profile=="auto":
                lines = [s.replace("depth=2224x1248/1 ", "depth=2224x1248/28 ").replace(
                    "mv=2224x1248/2 ", "mv=2224x1248/18 ") for s in lines]
            if profile != "drive":
                lines.extend(s.replace("2224x1248:99,1920x1088:1",dims+":100") for s in example(pid=71))
            kwargs["stderr"].write(("\n".join(lines)+"\n").encode())
            return p

        self.popen.side_effect = capture
        for profile in visual.PROFILES:
            self.assertEqual(entry.execute("visual", profile=profile), 0)
            run = self.reports.save.call_args.args[0]
            data = report.read(run/"visual.json")
            self.assertEqual(data["profile"],profile)
            if profile=="auto":
                self.assertEqual(data["auto"]["previews"],[99,100])
                self.assertEqual(data["auto"]["common"],2)
                self.assertTrue((run/"probe/100-depth.png").is_file())
                self.assertEqual(len((run/"auto.csv").read_text("utf-8-sig").splitlines()),3)
            if profile=="probe":
                self.assertEqual(data["windows"][0]["sample"]["paired_frames"], list(range(2090,2150)))
                self.assertTrue((run/"probe/F3-2090/1-out.png").is_file())
            self.assertEqual((run/"visual.csv").exists(),profile not in ("r3","drive"))
            if profile == "drive":
                self.assertNotIn("stats",data)
                self.assertTrue((run/"visual.md").is_file())
            if profile not in ("r3","drive"):
                self.assertEqual(data["observations"]["tree"],100)
                self.assertEqual(data["observations"]["forced"],1)
                raw = (run/"attempt-1"/"stderr.log").read_text().splitlines()
                raw = [s for s in raw if "r4 visual:" in s]
                extra = raw[0].replace("seq=1 ", "seq=101 ")
                for replacement in (extra, raw[2]):
                    self.assertRaises(ValueError, visual_report.collect, raw[1:]+[replacement], profile, data["sizes"])
            self.assertFalse((run/"report.json").exists())
            with (run/"attempt-1"/"stderr.log").open("ab") as f:
                f.write(b"changed")
            self.assertRaises(ValueError,visual_report.validate,run)

    def test_bad_telemetry_rejected(self):
        for line in ("r4 visual: frame=1","r4 visual: status=0 status=0"):
            self.assertRaises(ValueError, visual_report.collect,[line],"base",{"2224x1248": 1})
        self.assertRaises(ValueError,visual_report.collect,[],"base",{"2224x1248": 1})
        self.assertRaises(ValueError,visual_report.collect,[],"r3",{"2560x1440": 1})

    def test_independent_budgets(self):
        def burst(i,key):
            first = 100*i+10
            return f"r4 probe: presents {first}..={first+visual.PROBE_COUNTS[key]-1} key={key}"
        both = [burst(i,"F3") for i in range(4)]+[burst(i,"F4") for i in [4,5]]
        self.assertEqual(len(visual_report.probe_windows(both)),6)
        self.assertRaises(ValueError,visual_report.probe_windows,both,shared=True)
        self.assertRaises(ValueError,visual_report.probe_windows,both[:4]+[burst(4,"F3")])
        self.assertRaises(ValueError,visual_report.probe_windows,both[4:]+[burst(6,"F4")])

    def test_shared_exponent(self):
        import struct
        word = (16 << 27) | (64 << 18) | (128 << 9) | 256
        raw = struct.pack("<4I",word,0,0xffffffff,0)
        rgb = visual_probe.pixels(raw,1,2,67,8)
        self.assertEqual(rgb[:,0].tolist(),[[1,.5,.25],[65408]*3])
        self.assertRaises(ValueError,visual_probe.pixels,raw,1,1,67,3)

    def test_refused_buffer_stays_incomplete(self):
        self.fixture()
        folder = slot.HOME/"partial"
        probe_pack(folder)
        with (folder/"index.txt").open("a") as f:
            f.write("\nexec 4 frame 2090 program compute:55679a0547649d0b what dispatch\n"
                    "  copy refused no buffer mapping role out place uav-compute-1-2 resource 0x0 host 0x0 "
                    "format 0 footprint 0 size 0x1x1 box 0,0,0,1 pitch 0 rows 1 state 0x0")
        args = (folder,[dict(seq=1,status=0,render="2224x1248",jitter="0,0")],2090,1)
        self.assertRaises(ValueError,visual_probe.analyze,*args)
        result = visual_probe.analyze(*args,retain_partial=True)
        self.assertEqual((len(result["pairs"]),result["refused"]),(1,1))

    def test_manual_window(self):
        start = "INFO r4 probe: presents 4231..=4290 key=F3"
        car = "INFO r4 probe: presents 4303..=4318 key=F4"
        windows = visual_report.probe_windows([start,car])
        self.assertEqual([w["first"] for w in windows],[4231,4303])
        for lines in ([], [start,start], [start.replace("4290","4291")], [car,start],
                      [start.replace("F3","F8")], [start, car.replace("4303..=4318","4302..=4317")],
                      ["r4 probe: presents 2090..=2113 crop=[]"]):
            self.assertRaises(ValueError,visual_report.probe_windows,lines)

    def test_no_key_keeps_cpu_report(self):
        self.fixture()
        folder = slot.HOME/"missed"
        folder.mkdir()
        data = dict(probe_attempt=1, triggers=[], stats={"world":{"fps":24,"p99_ms":60}},
                    commit=visual.COMMIT, profile="probe", observations=dict(calls=1, failures=0,
                    skip_lines=[], forced=0, tree=2, imp=2, tree_drop=0, imp_drop=0))
        with patch.object(visual_report,"validate",return_value=(data,[{"seq":1}])):
            self.assertEqual(visual_report.save(folder),2)
        self.assertTrue((folder/"visual.csv").is_file())
        self.assertIn("probe_error",report.read(folder/"visual.json"))
        self.assertIn("CPU 记录已保留",(folder/"visual.md").read_text("utf-8"))

    def test_probe_identity_and_isolation(self):
        import os
        self.fixture()
        with patch.dict(os.environ, NEXT_VISUAL_PROBE="12+10", NEXT_VISUAL_CROP="0,0,1,1"):
            self.assertEqual(entry.execute("visual", profile="base"), 0)
            env = self.popen.call_args.kwargs["env"]
            self.assertNotIn("NEXT_VISUAL_PROBE",env)
            self.assertNotIn("NEXT_VISUAL_CROP",env)
            self.assertNotIn("CINDER_CAPTURE",env)
        with patch.object(visual,"PROBE_SHA","PENDING"):
            self.assertRaises(ValueError, visual.identity, "probe")
        self.assertEqual(visual.settings("probe"), visual.settings("base"))

    def test_wrong_runtime_blocks_retry(self):
        self.fixture()
        def wrong_header(args, **kwargs):
            return self.capture([mip_probe.RUNTIME_PATH], **kwargs)
        self.popen.side_effect = wrong_header
        self.assertNotEqual(entry.execute("visual", profile="tree"), 0)
        run = self.reports.save.call_args.args[0]
        self.assertEqual(report.read(run/"result.json")["status"], "identity_mismatch")
        self.assertEqual(self.popen.call_count, 1)


if __name__ == "__main__":
    unittest.main()
