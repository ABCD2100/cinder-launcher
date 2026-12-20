"""Local pre-delivery manifest. No launch or deployment."""
from pathlib import Path
import hashlib
import json
import os
import struct
import sys

here=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(here))
import slot


def files():
    # Keep the inventory independent of game settings, saves and caches.
    for pattern in ("*.py", "*.cmd", "*.md", ".gitignore", "seed.json",
                    "BUILD.txt", "bin/launch.ps1", "bin/cinder.exe"):
        yield from here.glob(pattern)
    for child in ["experiments","tools","parsers","package","review","patches","src","tests"]:
        for parent,dirs,names in os.walk(here/child):
            dirs[:]=[d for d in dirs if d not in ("target","__pycache__")]
            for name in names:
                yield Path(parent)/name
    for p in (here/"docs").rglob("*"):
        if p.is_file() and p.suffix in (".md",".py",".ps1") and "runs" not in p.relative_to(here).parts:
            yield p
    for p in (here/"qa").iterdir():
        if p.is_file() and p.suffix in (".log",".txt",".csv",".json") and not p.name.startswith("final-"):
            yield p


REQUIRED_ICON_SIZES = (16, 24, 32, 48, 64, 256)


def verify_launcher(known):
    slot.verify(slot.ROOT/"CinderLauncher.exe", known["launcher"])


def verify_launcher_icon(path=None):
    ico = slot.local(slot.ROOT/"cinder.ico" if path is None else path)
    slot.require(ico.is_file(), f"缺少启动器图标源文件 {ico.name}")
    raw = ico.read_bytes()
    slot.require(len(raw) >= 22, f"启动器图标文件损坏 {ico.name}")
    reserved, ico_type, count = struct.unpack_from("<HHH", raw, 0)
    slot.require(reserved == 0 and ico_type == 1 and count >= len(REQUIRED_ICON_SIZES), f"启动器图标头无效 {ico.name}")
    slot.require(len(raw) >= 6 + count * 16, f"启动器图标目录截断 {ico.name}")
    sizes = set()
    for idx in range(count):
        w, h, _cc, _res, _planes, _bpp, size_bytes, offset = struct.unpack_from("<BBBBHHII", raw, 6 + idx * 16)
        dim_w = 256 if w == 0 else w
        dim_h = 256 if h == 0 else h
        slot.require(dim_w == dim_h and size_bytes > 0 and offset + size_bytes <= len(raw), f"启动器图标条目无效 {ico.name}")
        sizes.add(dim_w)
    missing = [s for s in REQUIRED_ICON_SIZES if s not in sizes]
    slot.require(not missing, f"启动器图标缺少分辨率 {missing}: {ico.name}")


def check():
    known=slot.manifest()
    verify_launcher(known)
    verify_launcher_icon()
    for name in ("amd_fidelityfx_dx12.dll", "dittosr.ini"):
        slot.verify(here/"bin"/"dittosr"/name, known["dittosr"][name])
    slot.verify_pair(slot.TARGET,known["next"])
    slot.check_seed()
    build=slot.TARGET["build"].read_text("ascii")
    assert "CINDER_COMMIT: "+slot.COMMIT in build and known["next"]["runtime"] in build
    assert slot.COMMIT.encode() in slot.TARGET["runtime"].read_bytes()
    files_source=json.loads((here/"patches/source.json").read_text("utf-8"))
    for k,h in files_source.items():
        slot.verify(here/"src"/k,h)
    import mip_probe
    mip_probe.verify_daily()
    import visual
    assert known["next"]["runtime"] == visual.RUNTIME_SHA
    assert slot.COMMIT == visual.COMMIT
    for folder in (here.parent, here, here/"tools", here/"experiments", here/"src/docs/launchers"):
        assert not any(folder.glob("*.cmd")) and not any(folder.glob("*.bat")), folder
    assert (here/"tools/entry.py").is_file() and (here/"tools/build.py").is_file()
    print("Cinder daily pair, dependencies, seed, tools and",len(files_source),"source digests OK")
    print(slot.COMMIT,known["next"])
    print("hashes.json",slot.sha(here/"package/hashes.json"))


if __name__=="__main__":
    assert __debug__
    check()
    manifest=here/"SHA256SUMS.txt"
    entries={p.relative_to(here).as_posix():slot.sha(p) for p in files()}
    text="".join(f"{v}  {k}\n" for k,v in sorted(entries.items()))
    if sys.argv[1:]==["write"]:
        manifest.write_text(text,encoding="utf-8",newline="\n")
    else:
        assert sys.argv[1:]==["verify"]
    previous={line[66:]:line[:64] for line in manifest.read_text("utf-8").splitlines()}
    if previous!=entries:
        changed=sorted(k for k in previous.keys()|entries.keys() if previous.get(k)!=entries.get(k))
        raise ValueError("changed package files: "+str(changed))
    print("Local inventory verified",len(entries),"files SHA256SUMS.txt",slot.sha(manifest))
