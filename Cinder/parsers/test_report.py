import io
import unittest
from contextlib import redirect_stdout
import report

SETUP = "gpu1 setup: frames=100 device=0 heap=0 buffer=0 map=0 lost_marks=0 unread_layers=0"
Q0 = ("gpu1 queue: frames=100 queue=0 status=ok hz=1000 landed=1 discarded=0 unmarked=0 "
      "valid=1 missing=0 invalid=0 truncated=0 kinds=3 index=1/200 position=1/0 tlas=1/100 "
      "copies=na builds=na fsr=na mip=na texture=na")
Q1 = ("gpu1 queue: frames=100 queue=1 status=idle hz=0 landed=0 discarded=0 unmarked=0 "
      "valid=0 missing=0 invalid=0 truncated=0 kinds=0 index=na position=na tlas=na "
      "copies=na builds=na fsr=na mip=na texture=na")
NORMAL = "\n".join([SETUP, Q0, Q1])


def window(extra=NORMAL, second=10):
    return f"""2026-12-13T18:17:{second:02d}.004048Z INFO host: times between presents over 100 frames: shortest 23.1 ms, median 39.1, 95th percentile 44.8, 99th 50.6, longest 58.8
submit window: frames=100 uploads_ms=3.0
cpu window: frames=100 dropped_total=1 indirect_total=0
host: 25.0 fps, 40.0 ms/frame (5.0 ms preparing: copies 0.1 ms 0.3 MB; 0.0 ms on the GPU; 0.0 ms copying back 0.0 MB), 10980 draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 0 indirect executions
{extra}
"""


def fixture(block, mode="card"):
    return ("larp           build dev (test), commit gpu1-diag-1\npipelines: the world's load is over\n"
            + block + f"launcher session: utc=test pid=1 trial={mode} exit=0\n")


class Tests(unittest.TestCase):
    def test_zero_is_measured_and_absent_is_not(self):
        _, rows = report.parse(fixture(window()))
        counts, reasons, data = report.summarize(rows)
        self.assertEqual(counts["accepted"], 1)
        self.assertFalse(reasons)
        self.assertEqual(data[0, "index"]["ms"], 200)
        self.assertEqual(data[0, "position"]["ms"], 0)
        self.assertNotIn((0, "builds"), data)

    def test_coverage_does_not_impute_missing_stages(self):
        text = window() + window(NORMAL.replace("index=1/200", "index=na"), 15)
        _, _, data = report.summarize(report.parse(fixture(text))[1])
        self.assertEqual(data[0, "index"]["frames"], 100)
        self.assertEqual(data[0, "position"]["frames"], 200)

    def test_weight_by_observed_frames_and_queue_frequency(self):
        second = NORMAL.replace("frames=100", "frames=50").replace("hz=1000", "hz=2000")
        text = window() + window(second, 15).replace("frames=100", "frames=50").replace("over 100", "over 50")
        _, _, values = report.summarize(report.parse(fixture(text))[1])
        self.assertEqual(values[0, "index"]["frames"], 150)
        self.assertEqual(values[0, "index"]["ms"], 300)

    def test_failed_windows_excluded_and_never_reported_as_zero(self):
        for old, new in [("heap=0", "heap=1"), ("map=0", "map=1"), ("buffer=0", "buffer=1"),
                         ("device=0", "device=1"), ("lost_marks=0", "lost_marks=1"),
                         ("status=ok hz=1000", "status=no_clock hz=0"),
                         ("status=ok", "status=overflow"),
                         ("status=ok hz=1000 landed=1","status=partial hz=1000 landed=2")]:
            sample = NORMAL.replace(old, new)
            if "partial" in new:
                sample = sample.replace("missing=0", "missing=1", 1)
            _, rows = report.parse(fixture(window(sample)))
            counts, reasons, data = report.summarize(rows)
            self.assertFalse(counts["accepted"])
            self.assertTrue(reasons)
            self.assertFalse(data)
            with redirect_stdout(io.StringIO()), self.assertRaises(ValueError):
                report.report(rows)

    def test_incomplete_or_corrupt_data_rejected(self):
        for bad in [NORMAL.replace(Q1, Q0), NORMAL.replace(Q0, ""), NORMAL.replace(SETUP, ""),
                    NORMAL.replace("frames=100", "frames=101"), NORMAL.replace("1/200","0/200"),
                    NORMAL.replace("1/200","1/-1"), NORMAL.replace("1/200","1/18446744073709551616"),
                    NORMAL.replace("valid=1","valid=0"), NORMAL.replace("hz=1000","hz=0"),
                    NORMAL.replace("index=", "index=na index="), NORMAL.replace("kinds=3","kinds=0")]:
            with self.subTest(text=bad), self.assertRaises(ValueError):
                report.parse(fixture(window(bad)))

    def test_modes_and_failed_exit(self):
        self.assertEqual(report.parse(fixture(window(""), "control"))[0], "control")
        for text in [fixture(window(),"control"),fixture(window(""),"cache"),
                     fixture(window(""),"upload"),fixture(window(),"bogus"),
                     fixture(window()).replace("exit=0","exit=73"),
                     fixture(window())+"larp: host GPU failure: test",
                     fixture(window()).replace("gpu1-diag-1","stable-trace-1")]:
            with self.assertRaises(ValueError):
                report.parse(text)
