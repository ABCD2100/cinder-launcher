"""Unit tests for build.py environment handling and promote.py deployment manifests."""
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import build
import promote
import slot
import verify_package


def _make_stub_ico(sizes: tuple[int, ...]) -> bytes:
    """Build a minimal structurally valid ICO header + directory + dummy entries."""
    header = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    directory = bytearray()
    payloads = bytearray()
    for sz in sizes:
        dim = 0 if sz >= 256 else sz
        payload = b"\x00" * 4
        directory.extend(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(payload), offset))
        payloads.extend(payload)
        offset += len(payload)
    return header + bytes(directory) + bytes(payloads)


class BuildAndPromoteTests(unittest.TestCase):
    def test_shader_payload_requires_layout_variants_and_matching_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            sources = home / "src/shaders/replace"
            built = home / "src/target/shader-replace"
            sources.mkdir(parents=True)
            (built / "heap-2097152").mkdir(parents=True)
            stem = "002e93a6cc2aa355.compute"
            (sources / (stem + ".hlsl")).write_text('#include "view_heap_layout.hlsli"')
            (sources / (stem + ".views")).write_bytes(b"views")
            (built / (stem + ".dxil")).write_bytes(b"DXBC-one")
            large = built / "heap-2097152" / (stem + ".dxil")
            with self.assertRaises(ValueError):
                promote.shader_payload(home)
            large.write_bytes(b"bad!")
            with self.assertRaises(ValueError):
                promote.shader_payload(home)
            large.write_bytes(b"DXBC-two")
            (built / (stem + ".views")).write_bytes(b"old")
            with self.assertRaises(ValueError):
                promote.shader_payload(home)
            (built / (stem + ".views")).write_bytes(b"views")
            (built / "obsolete.dxil").write_bytes(b"DXBC")
            payload = promote.shader_payload(home)
            self.assertEqual(set(payload), {stem + ".dxil", "heap-2097152/" + stem + ".dxil", stem + ".views"})
            self.assertEqual(payload["heap-2097152/" + stem + ".dxil"], slot.sha(large))

    def test_build_environment_preserves_caller_ffx_dir_and_falls_back_when_unset(self):
        fake_vs_out = "PATH=C:\\Windows\\System32\r\n"
        with patch.object(build.subprocess, "check_output", return_value=fake_vs_out):
            with patch.dict(os.environ, {"CINDER_FFX_DIR": r"D:\custom\ffx-sdk"}, clear=False):
                env = build.environment()
                self.assertEqual(env["CINDER_FFX_DIR"], r"D:\custom\ffx-sdk")
            with patch.dict(os.environ, {"CINDER_FFX_DIR": "   "}, clear=False):
                env = build.environment()
                self.assertEqual(env["CINDER_FFX_DIR"], str(build.SRC / "target" / "ffx-fg-v2.4.0" / "stock"))
            saved = os.environ.pop("CINDER_FFX_DIR", None)
            try:
                env = build.environment()
                self.assertEqual(env["CINDER_FFX_DIR"], str(build.SRC / "target" / "ffx-fg-v2.4.0" / "stock"))
            finally:
                if saved is not None:
                    os.environ["CINDER_FFX_DIR"] = saved

    def test_promote_updates_runtime_manifests_and_rejects_mismatched_commit(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home = root / "Cinder"
            (home / "bin").mkdir(parents=True)
            (home / "package").mkdir(parents=True)
            (home / "patches").mkdir(parents=True)
            (home / "tools").mkdir(parents=True)
            (home / "src" / "target" / "release").mkdir(parents=True)
            (home / "src" / "crates" / "demo").mkdir(parents=True)

            (root / "CinderLauncher.exe").write_bytes(b"launcher-v1")
            (home / "src" / "crates" / "demo" / "lib.rs").write_text("pub const X: u32 = 1;\n", encoding="utf-8")
            built_exe = home / "src" / "target" / "release" / "cinder.exe"
            built_exe.write_bytes(b"MZ-stub-embedded-v1.0.2-tag")
            # Simulate Cargo's hard link to target/release/deps/cinder-*.exe.
            deps_copy = home / "src" / "target" / "release" / "cinder-deps.exe"
            os.link(built_exe, deps_copy)
            self.assertEqual(built_exe.lstat().st_nlink, 2)

            (home / "slot.py").write_text(
                'COMMIT = "v1.0.0"\nMANIFEST_SHA = "' + ("0" * 64) + '"\n',
                encoding="utf-8",
            )
            (home / "BUILD.txt").write_text(
                "Cinder v1.0.0\r\nCINDER_COMMIT: v1.0.0\r\ncinder.exe SHA-256: " + ("0" * 64) + "\r\n",
                encoding="ascii",
            )
            (home / "tools" / "visual.py").write_text(
                'COMMIT = "v1.0.0"\nRUNTIME_SHA = "' + ("0" * 64) + '"\n',
                encoding="utf-8",
            )
            (home / "package" / "hashes.json").write_text(
                json.dumps({"next": {"runtime": "0" * 64, "build": "0" * 64}, "launcher": "0" * 64, "seed": "keep"}),
                encoding="utf-8",
            )

            # Reject if cinder.ico is missing.
            with patch.object(slot, "idle"):
                with self.assertRaises(ValueError):
                    promote.promote(home=home, root=root, commit="v1.0.2", verify=False)

            (root / "cinder.ico").write_bytes(_make_stub_ico(verify_package.REQUIRED_ICON_SIZES))
            sources = home / "src/shaders/replace"
            built = home / "src/target/shader-replace"
            sources.mkdir(parents=True)
            built.mkdir(parents=True)
            shader = "002e93a6cc2aa355.compute"
            (sources / (shader + ".hlsl")).write_text("// test shader")
            compiled = built / (shader + ".dxil")
            compiled.write_bytes(b"DXBC-test")

            # Reject if embedded commit tag does not match requested commit.
            with patch.object(slot, "idle"):
                with self.assertRaises(ValueError):
                    promote.promote(home=home, root=root, commit="v1.0.0", verify=False)

                res = promote.promote(home=home, root=root, commit="v1.0.2", verify=False)

            runtime_sha = slot.sha(built_exe)
            self.assertEqual(built_exe.lstat().st_nlink, 1)
            self.assertEqual((home / "bin" / "cinder.exe").lstat().st_nlink, 1)
            self.assertEqual(res["commit"], "v1.0.2")
            self.assertEqual(res["runtime"], runtime_sha)
            self.assertEqual(slot.sha(home / "bin" / "cinder.exe"), runtime_sha)
            self.assertIn(f"CINDER_COMMIT: v1.0.2", (home / "BUILD.txt").read_text("ascii"))
            self.assertIn(f"cinder.exe SHA-256: {runtime_sha}", (home / "BUILD.txt").read_text("ascii"))
            self.assertIn('COMMIT = "v1.0.2"', (home / "tools" / "visual.py").read_text("utf-8"))
            self.assertIn(f'RUNTIME_SHA = "{runtime_sha}"', (home / "tools" / "visual.py").read_text("utf-8"))

            hashes = json.loads((home / "package" / "hashes.json").read_text("utf-8"))
            for folder in (home / "bin", built_exe.parent):
                installed = folder / "shader-replace" / compiled.name
                self.assertEqual(installed.read_bytes(), compiled.read_bytes())
            self.assertEqual(hashes["shader-replace"], promote.shader_digest({compiled.name: slot.sha(compiled)}))
            self.assertEqual(hashes["seed"], "keep")
            self.assertEqual(hashes["next"]["runtime"], runtime_sha)
            self.assertEqual(hashes["next"]["build"], slot.sha(home / "BUILD.txt"))
            self.assertEqual(hashes["launcher"], slot.sha(root / "CinderLauncher.exe"))
            manifest_sha = slot.sha(home / "package" / "hashes.json")
            slot_text = (home / "slot.py").read_text("utf-8")
            self.assertIn('COMMIT = "v1.0.2"', slot_text)
            self.assertIn(f'MANIFEST_SHA = "{manifest_sha}"', slot_text)

            src_digests = json.loads((home / "patches" / "source.json").read_text("utf-8"))
            self.assertEqual(list(src_digests.keys()), ["crates/demo/lib.rs", f"shaders/replace/{shader}.hlsl"])

    def test_build_launcher_passes_win32icon_and_requires_cinder_ico(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("app.manifest", "CinderLauncher.cs", "F10SettingsCatalog.cs", "LauncherI18n.cs"):
                (root / name).write_text("// stub\n", encoding="utf-8")

            with self.assertRaises(ValueError):
                promote.build_launcher(root)

            ico = root / "cinder.ico"
            ico.write_bytes(_make_stub_ico(verify_package.REQUIRED_ICON_SIZES))
            captured: list[list[str]] = []

            def fake_run(cmd, cwd=None, capture_output=False, text=False):
                captured.append(list(cmd))
                out_arg = next(a for a in cmd if a.startswith("/out:"))
                Path(out_arg[len("/out:"):]).write_bytes(b"built-launcher")
                return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

            with patch.object(promote.subprocess, "run", side_effect=fake_run):
                out = promote.build_launcher(root)

            self.assertEqual(out, root / "CinderLauncher.exe")
            self.assertEqual(out.read_bytes(), b"built-launcher")
            self.assertEqual(len(captured), 1)
            self.assertIn(f"/win32icon:{ico}", captured[0])
            self.assertIn(f"/win32manifest:{root / 'app.manifest'}", captured[0])

    def test_verify_launcher_icon_checks_header_and_required_sizes(self):
        verify_package.verify_launcher_icon()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ico = root / "cinder.ico"
            with patch.object(slot, "ROOT", root):
                with self.assertRaises(ValueError):
                    verify_package.verify_launcher_icon()

                ico.write_bytes(b"not-an-ico")
                with self.assertRaises(ValueError):
                    verify_package.verify_launcher_icon()

                ico.write_bytes(_make_stub_ico((16, 24, 32, 48, 64)))
                with self.assertRaises(ValueError):
                    verify_package.verify_launcher_icon()

                ico.write_bytes(_make_stub_ico(verify_package.REQUIRED_ICON_SIZES))
                verify_package.verify_launcher_icon()


if __name__ == "__main__":
    unittest.main()
