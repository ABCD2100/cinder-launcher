"""Offline passrec fixtures using the Rust index and pack writers' layout."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import numpy as np
from PIL import Image

import slot
import visual_probe


class PlaneTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(slot, "ROOT", self.root))
        self.reset_pack()
        self.mv = np.array([[[3, 4], [-3, -4]], [[0, 0], [0, -2]]], dtype="<f2")
        self.depth = np.array([[0, .25], [.5, 1]], dtype="<f4")

    def reset_pack(self):
        self.index = ["frame 50 flips - present 301 host-present 302"]
        self.rows, self.packs, self.raw = [], [], bytearray()

    def copy(self, exe, role, place, fmt, footprint, size, origin, data):
        name = f"f50-e{exe}-{role}-{place}.prb"
        h, w = data.shape[:2]
        pitch = (w*4+255)//256*256
        start = len(self.raw)
        for row in data:
            self.raw.extend(row.tobytes())
            self.raw.extend(b"\xff"*(pitch-w*4))  # NaN padding must be ignored.
        n = len(self.packs)+1
        self.index.append(f"  copy file {name} role {role} place {place} resource 0xa{n} host 0xb{n} "
                          f"format {fmt} footprint {footprint} size {size}x1 box {origin},{w},{h} "
                          f"pitch {pitch} rows {h} state 0x40")
        self.packs.append(f"{name} pack-0.bin {start} {pitch*h} {w} {h} {footprint} {pitch} {h}")

    def dispatch(self, omit=(), full=False, mv=(34,34), depth=(41,41)):
        seq = len(self.rows)+1
        exe = seq+10
        self.rows.append(dict(seq=seq, status=0, frame=880+seq, render="8x4", jitter="-0,0.25",
                              depth="8x4/28", mv="8x4/18", scale="1,1"))
        self.index.append(f"exec {exe} frame 50 submission 300 list-in-submission 0 list 32 pos 1 "
                          f"recorded-at-frame 49 program amd-fsr what render=8x4 jitter=-0,0.25 seq={seq} status=0")
        if "in" not in omit:
            self.copy(exe, "in", "color", 28, 28, "8x4", "3,1", np.zeros((2,2,4), "u1"))
        if "mv" not in omit:
            self.copy(exe, "in", "mv", *mv, "8x4", "3,1", self.mv)
        if "depth" not in omit:
            data = self.depth
            if full:
                data = np.full((4,8), .75, "<f4")
                data[1:3, 3:5] = self.depth
            self.copy(exe, "in", "depth", *depth, "8x4", "0,0" if full else "3,1", data)
        if "out" not in omit:
            self.copy(exe, "out", "color", 28, 28, "16x8", "6,2", np.zeros((4,4,4), "u1"))

    def read(self, output=None, planes=True):
        (self.root/"index.txt").write_text("\n".join(self.index), "utf-8")
        (self.root/"packs.txt").write_text("\n".join(self.packs), "utf-8")
        (self.root/"pack-0.bin").write_bytes(self.raw)
        return visual_probe.analyze(self.root, self.rows, 50, 2, output, planes)

    def test_planes_without_trees(self):
        self.dispatch()
        result = self.read(self.root)
        json.dumps(result, allow_nan=False)
        self.assertEqual(result["buffers"], [])
        self.assertEqual(result["common_frames"], [50])
        self.assertEqual(result["missing_frames"], [51])
        pair = result["pairs"][0]
        self.assertEqual(pair["execution"], 11)
        self.assertEqual(pair["mv"]["ffx_format"], 18)
        self.assertEqual(pair["mv"]["format"], 34)
        self.assertEqual(pair["mv"]["stats"], dict(min=0, max=5, mean=3, p95=5, nonzero=3,
                                                   mean_x=0, mean_y=-.5))
        self.assertEqual(pair["depth"]["stats"]["mean"], .4375)
        self.assertEqual(pair["depth"]["ffx_format"], 28)
        for name, size in (("in", (2,2)), ("out", (4,4)), ("mv", (2,2)), ("depth", (2,2))):
            with Image.open(self.root/f"1-{name}.png") as image:
                self.assertEqual(image.size, size)
                if name == "mv":
                    self.assertEqual(image.getpixel((0,0)), (139,143,40))
                    self.assertEqual(image.getpixel((1,0)), (116,112,40))
        self.assertRaisesRegex(ValueError, "树木", self.read, planes=False)

    def test_full_depth_uses_color_roi(self):
        self.dispatch(full=True, depth=(19,39))
        self.dispatch()
        pairs = self.read(self.root)["pairs"]
        full, crop = [p["depth"] for p in pairs]
        self.assertEqual(full["roi"], [3,1,2,2])
        self.assertEqual(full["origin"], [0,0])
        self.assertEqual(full["sha256"], hashlib.sha256(self.raw[1024:2048]).hexdigest())
        self.assertEqual(full["stats"], crop["stats"])
        with Image.open(self.root/"1-depth.png") as a, Image.open(self.root/"2-depth.png") as b:
            self.assertEqual(a.size, (2,2))
            self.assertEqual(a.getpixel((0,0)), 0)
            self.assertEqual(a.getpixel((1,1)), 255)
            np.testing.assert_array_equal(np.asarray(a), np.asarray(b))

    def test_missing_copy_or_split_executions(self):
        for name in ("in", "out", "mv", "depth"):
            with self.subTest(name=name):
                self.dispatch(omit=(name,))
                with self.assertRaises(ValueError):
                    self.read()
                self.reset_pack()
        self.dispatch(omit=("depth",))
        self.dispatch(omit=("mv",))
        self.assertRaises(ValueError, self.read)

    def test_dxgi_not_ffx(self):
        for name, formats in (("mv",(18,18)), ("mv",(33,34)), ("mv",(34,41)),
                              ("depth",(28,28)), ("depth",(39,39)), ("depth",(41,39)), ("depth",(19,41))):
            with self.subTest(name=name, formats=formats):
                self.dispatch(**{name:formats})
                self.assertRaisesRegex(ValueError, "DXGI", self.read)
                self.reset_pack()

    def test_event_identity(self):
        self.dispatch()
        row = self.rows[0]
        for edit in (dict(mv="8x4/34"), dict(depth="8x4/41"), dict(depth="9x4/28"),
                     dict(mv="8x3/18"), dict(seq=2), dict(status=1), dict(jitter="0,0")):
            with self.subTest(edit=edit):
                self.rows = [dict(row, **edit)]
                self.assertRaises(ValueError, self.read)
        self.rows = [row, row]
        self.assertRaises(ValueError, self.read)

    def test_bad_index_or_pack(self):
        self.dispatch(full=True)
        for lines, i, old, new in (
            (self.index, 1, "frame 50", "frame 51"),
            (self.index, 1, "seq=1", "seq=2 seq=1"),
            (self.index, 2, "size 8x4", "size 9x4"),
            (self.index, 3, "e11-", "e12-"),
            (self.index, 3, "role in", "role out"),
            (self.index, 3, "3,1,2,2", "4,1,2,2"),
            (self.index, 3, "host 0xb2 ", ""),
            (self.index, 4, "format 41 ", ""),
            (self.index, 4, "resource 0xa3", "resource 0xa2"),
            (self.index, 4, "host 0xb3", "host 0xb2"),
            (self.index, 4, "size 8x4x1", "size 8x4x2"),
            (self.index, 4, "pitch 256", "pitch 255"),
            (self.index, 4, "0,0,8,4", "1,0,8,4"),
            (self.packs, 2, "1024 1024", "512 1024"),
            (self.packs, 2, "4 41 256", "4 40 256"),
        ):
            with self.subTest(old=old, new=new):
                saved = lines[i]
                self.assertIn(old, saved)
                lines[i] = saved.replace(old, new)
                self.assertRaises(ValueError, self.read)
                lines[i] = saved
        self.index.append(self.index[3])
        self.assertRaises(ValueError, self.read)

    def test_larger_partial_depth_is_not_full(self):
        self.dispatch(full=True)
        self.index[4] = self.index[4].replace("0,0,8,4", "0,0,7,4")
        self.packs[2] = self.packs[2].replace("8 4 41", "7 4 41")
        self.assertRaisesRegex(ValueError, "区域", self.read)

    def test_full_depth_must_match_render_even_if_event_matches_texture(self):
        self.dispatch(full=True, depth=(40,40))
        self.assertEqual(self.read()["pairs"][0]["depth"]["stats"]["mean"], .4375)
        self.rows[0]["render"] = "7x4"
        self.index[1] = self.index[1].replace("render=8x4", "render=7x4")
        self.assertRaisesRegex(ValueError, "尺寸", self.read)

    def test_short_mv_row(self):
        self.dispatch()
        self.index[3] = self.index[3].replace("pitch 256", "pitch 4")
        self.packs[1] = self.packs[1].replace("512 512 2 2 34 256", "512 8 2 2 34 4")
        self.assertRaisesRegex(ValueError, "行距", self.read)

    def test_nonfinite_even_without_preview(self):
        self.dispatch()
        for offset in (512, 1024):
            saved = self.raw[offset:offset+4]
            self.raw[offset:offset+4] = b"\xff"*4
            self.assertRaisesRegex(ValueError, "非有限", self.read)
            self.raw[offset:offset+4] = saved
