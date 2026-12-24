"""Stage the local Fat LTO experiment without replacing the daily runtime."""
import json

import perf_build
import promote
from promote import HERE, slot


def main():
    exe = slot.local(perf_build.ROOT / "x86-64-v3" / "fat" / "run-local" /
                     "build" / perf_build.TARGET / "fat" / "cinder.exe")
    stock = slot.manifest()
    slot.verify_pair(slot.TARGET, stock["next"])
    slot.require(slot.COMMIT.encode("ascii") in exe.read_bytes(), "Fat build version mismatch")
    source = json.loads((HERE / "patches/source.json").read_text(encoding="utf-8"))
    slot.require(source == promote.compute_source_digests(HERE / "src"), "Daily sources changed")
    slot.require(all((HERE / "src" / name).stat().st_mtime_ns <= exe.stat().st_mtime_ns
                     for name in source if name.endswith((".rs", ".cpp", ".toml", ".lock"))),
                 "Rebuild Fat LTO after the latest source edit")
    base = stock["next"]["runtime"]
    out = slot.local(HERE / "isolated" / "benchmark-fat" / base)
    runtime = slot.local(out / "bin/cinder.exe")
    build = slot.local(out / "BUILD.txt")
    manifest = slot.local(out / "package/hashes.json")
    config = slot.local(out / "slot.py")
    slot.idle()
    runtime.parent.mkdir(exist_ok=True, parents=True)
    manifest.parent.mkdir(exist_ok=True, parents=True)
    sha = slot.sha(exe)
    slot.require(sha != base, "Fat and daily executable are identical")
    text = promote.update_build_txt((HERE / "BUILD.txt").read_text("ascii"), slot.COMMIT, sha)
    text = text.replace("(thin LTO)", "(fat LTO, benchmark only)")
    promote.atomic_copy(exe, runtime)
    promote.atomic_write_text(build, text, encoding="ascii")
    data = {"next": {"runtime": sha, "build": slot.sha(build)}, "daily": base,
            "shader-replace": stock["shader-replace"]}
    promote.atomic_write_text(manifest, json.dumps(data, indent=2) + "\n")
    slot_text = promote.update_slot_py((HERE / "slot.py").read_text("utf-8"), slot.COMMIT, slot.sha(manifest))
    promote.atomic_write_text(config, slot_text)
    slot.verify_pair({"runtime": runtime, "build": build}, data["next"])
    print("Fat LTO benchmark ready", sha)


if __name__ == "__main__":
    main()
