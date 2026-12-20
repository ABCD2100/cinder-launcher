import json
import struct
import unittest

from visual_draw import decode


def draw(kind=10, limit=1, stride=12, counted=0, **changes):
    row = dict(frame=7, execution=5, program="0123456789abcdef", submission=3,
               list=4, pos=2, in_submission=1, host=88, args=struct.pack("<3I", 2, 3, 4),
               what=f"kind={kind} max={limit} stride={stride} at=0x1000 counted={counted}")
    return row | changes


def sample(**changes):
    return dict(frame=7, execution=9, program="tree", submission=3, list=4, pos=1,
                in_submission=1, host=88, address=4088, bytes=20, slot="uav-cs-2-3") | changes


class VisualDrawTests(unittest.TestCase):
    def test_draw_and_indexed(self):
        rows = decode([draw(0, 1, 16, args=struct.pack("<4I", 42, 2, 3, 4)),
                       draw(1, 1, 20, execution=6, args=struct.pack("<3IiI", 15, 6, 7, -8, 9))], [])
        json.dumps(rows)
        self.assertEqual(rows[0]["commands"], [dict(vertex_count_per_instance=42,
                         instance_count=2, start_vertex=3, start_instance=4)])
        self.assertEqual(rows[1]["commands"], [dict(index_count_per_instance=15,
                         instance_count=6, start_index=7, base_vertex=-8, start_instance=9)])

    def test_count(self):
        for count in (0, 1, 2, 0xffffffff):
            row, = decode([draw(limit=2, counted=1, count=struct.pack("<I", count),
                                args=draw()["args"]*2)], [sample()])
            self.assertEqual(row["count"], count)
            self.assertEqual(row["effective"], min(2, count))
            self.assertFalse(row["truncated"])
            self.assertEqual(row["commands"], [dict(groups_x=2, groups_y=3, groups_z=4)]*min(2, count))
            self.assertEqual(bool(row["candidates"]), count > 0)

    def test_padded_stride(self):
        row, = decode([draw(stride=16,limit=2,args=struct.pack("<8I",1,2,3,99,4,5,6,99))],[])
        self.assertEqual(row["commands"][1],dict(groups_x=4,groups_y=5,groups_z=6))

    def test_prefix(self):
        for size, count, truncated in [(4096, 342, True), (4096, 341, False),
                                       (11, 1, True), (12, 2, True), (12, 1, False)]:
            row, = decode([draw(limit=342, args=bytes(size), counted=1, count=struct.pack("<I", count))], [])
            self.assertEqual(row["decoded"], min(size//12, count))
            self.assertIs(row["truncated"], truncated)

    def test_order_and_coverage(self):
        samples = [sample(bytes=10), sample(execution=10, program="meshlets", in_submission=0,
                                           list=99, pos=99), sample(execution=11, program="pack",
                                           submission=2, in_submission=8, pos=9)]
        row, = decode([draw()], samples)
        self.assertEqual([(c["execution"], c["offset"], c["covered_bytes"])
                          for c in row["candidates"]], [(11, 8, 12), (10, 8, 12), (9, 8, 2)])
        self.assertNotIn("covered_bytes", samples[0])

    def test_exclusions(self):
        for changes in (dict(frame=6), dict(host=77), dict(address=4100), dict(bytes=8),
                        dict(submission=4), dict(in_submission=2), dict(pos=2), dict(pos=3),
                        dict(list=3)):
            with self.subTest(changes=changes):
                self.assertEqual(decode([draw()], [sample(**changes)])[0]["candidates"], [])

    def test_invalid_draws(self):
        for bad in (draw(2), draw(stride=10), draw(stride=14), draw(limit=1 << 32), draw(program="a"*15),
                    draw(what=draw()["what"]+" counted=1"), draw(counted=1),
                    draw(counted=1, count=bytes(3)), draw(counted=1, count=bytes(5)),
                    draw(count=bytes(4)), draw(host=0), draw(pos=True), draw(args=b""),
                    draw(args=bytearray(12)), draw(limit=500, args=bytes(4097)),
                    draw(what=draw()["what"].replace("0x1000", "0x1001")), {}):
            with self.assertRaises(ValueError):
                decode([bad], [])

    def test_invalid_samples_and_duplicates(self):
        for bad in (sample(program="other"), sample(address=2**64-1), sample(bytes=0),
                    sample(bytes=4097), sample(slot=""), sample(host="88"), sample(frame=-1)):
            with self.assertRaises(ValueError):
                decode([], [bad])
        with self.assertRaises(ValueError):
            decode([draw(), draw()], [])
        with self.assertRaises(ValueError):
            decode([], [sample(), sample()])
