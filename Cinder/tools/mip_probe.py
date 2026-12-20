"""Pinned UPLOAD probe. No auto-install, fallback or change to the daily pair."""
import hashlib
import os
import stat
import slot
from slot import require

COMMIT = "next-r3-probe"
SUFFIX = "-upload-mip"
BUNDLE = slot.HOME / "src/target/mip-probe"
RUNTIME_PATH = BUNDLE / "larp.exe"
CACHE = slot.SPIN / "mip-cache"
RUNTIME_SHA = "d2bf788e162432c4a1cc7de75b41bc8598c9075bf7dccd7c8c20399496cb955f"
DESCRIPTOR = f"LARP_COMMIT: {COMMIT}\nlarp.exe SHA-256: {RUNTIME_SHA}\n".encode("ascii")
PAIR = {"runtime": RUNTIME_SHA, "build": hashlib.sha256(DESCRIPTOR).hexdigest()}
DLLS = {
    "libxell.dll": "d2030dcd694fda8f2ec7e044b13e6db8f0b56d4ba9113a5efad334e3f3ded8c7",
    "libxess_fg.dll": "ec5e0c65e075570c6ede72618bb666d0be0c2e10b2ea9762c0fe8cb8e375ab27",
    "msvcp140.dll": "def46aa6a8f72f27bafac0c43334419486a4d1dcdb6c479a8ef7034b3e1fa4cb",
    "vcruntime140.dll": "184146852727a9db4eea06178716bec3cdbb1015c911f6b0f915b184ad7775b2",
    "vcruntime140_1.dll": "e6bfb3662ab4b1969a73441dbe35c96d51441b6bff8cf1fe7430bd5b246ca605",
}
# SHA256 of sorted '<file SHA256>  <relative POSIX path>\n' entries.
ADJACENT = {
    "D3D12": "45566daf062bcedfbc3e2c705adb1ae43b9e7af244395111c2e4ad5874fc6262",
    "shader-replace": "27d7c278c52cd43f5f5a5353fc9bca8a386e1ee62d2a96a5c101e04bb5a88206",
}
EXPLICIT = {
    "sdl": "d2621cabe272d4c7736b70d9196474cc79a3aadc269f89cd5409a5914bc1b9c8",
    "fsr": "27947bc0f078e2552a0b354c6fc8967c271e4aacd2c25fc370f9d89526cb9c37",
    "dlss": "d47bcf534665ff9c3a1d114d7c89d7282622e69b3e341d4906e52a8ca82f7dd1",
}


def _plain(path):
    meta = path.lstat()
    require(not getattr(meta, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            and (stat.S_ISDIR(meta.st_mode) or (stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1)),
            f"拒绝链接或特殊文件: {path}")
    return stat.S_ISDIR(meta.st_mode)


def _root(path):
    path = slot.local(path)
    for p in (path, *path.parents):
        require(_plain(p), f"应为目录: {p}")
        if p == slot.ROOT:
            break
    return path


def _walk(directory):
    for path in directory.iterdir():
        if _plain(path):
            yield from _walk(path)
        else:
            yield path


def _check_tree(root, expected):
    files = sorted(_walk(_root(root)), key=lambda p: p.relative_to(root).as_posix())
    data = "".join(f"{slot.sha(f)}  {f.relative_to(root).as_posix()}\n" for f in files)
    require(hashlib.sha256(data.encode()).hexdigest() == expected, f"依赖目录校验不符: {root}")
    return files


def verify_daily():
    """Use the tested DLL and resource identities, not a rescan as a new baseline."""
    root = _root(slot.HOME / "bin")
    for name, digest in DLLS.items():
        _plain(root / name)
        slot.verify(root / name, digest)
    # The historical MIP probe keeps its own immutable replacements. Daily
    # replacements are pinned from build outputs in the signed-off slot.
    daily = {**ADJACENT, **EXPLICIT, "shader-replace": slot.manifest()["shader-replace"]}
    for folder, digest in daily.items():
        _check_tree(root / folder, digest)


def verify():
    """Read-only preflight; never infer an allowed binary from archive fields."""
    root = _root(BUNDLE)
    files = {**DLLS, "larp.exe": PAIR["runtime"], "PROBE.txt": PAIR["build"]}
    require({p.name for p in root.iterdir()} == set(files) | set(ADJACENT),
            "MIP 候选目录不完整或含额外文件")
    for name, digest in files.items():
        _plain(root / name)
        slot.verify(root / name, digest)
    for folder, digest in ADJACENT.items():
        _check_tree(root / folder, digest)
    for folder, digest in EXPLICIT.items():
        _check_tree(slot.HOME / "bin" / folder, digest)
    for _ in _walk(_root(slot.SPIN / "baseline")):
        pass
    if os.path.lexists(CACHE):
        _root(CACHE)


def check_data(run):
    require(run.parent == slot.HOME / "runs" and run.name.endswith(SUFFIX), "MIP 会话路径不符")
    for _ in _walk(_root(run / "data")):
        pass


def prepare_cache():
    """Only after the user starts a probe, never during static verification."""
    _root(slot.SPIN)
    cache = slot.local(CACHE)
    require(cache == slot.SPIN / "mip-cache", "MIP 缓存路径不符")
    cache.mkdir(exist_ok=True)
    for _ in _walk(_root(cache)):
        pass
    (cache / "pipelines").mkdir(exist_ok=True)
    _root(cache / "pipelines")
    return cache


def scoped(known, trial, experiments, run_name):
    require(trial == "upload" and not experiments and run_name.endswith(SUFFIX),
            "MIP 只接受专用 UPLOAD 基线")
    return dict(known, next=dict(PAIR))


def check_windows(lines, windows):
    require(windows and all("mip_probe" in w for w in windows)
            and sum("cpu5 mip:" in line for line in lines) == len(windows),
            "MIP 采样缺失、重复或与统计窗口不匹配")
