"""Pinned visual profiles. Verification never installs or updates a runtime."""
import hashlib
import re

import mip_probe
import slot
from slot import require

COMMIT = "v1.0.1"
RUNTIME_PATH = slot.HOME / "src/target/release/cinder.exe"
PROBE_PATH = slot.HOME / "src/target/diag/cinder.exe"
PROBE_SHA = "fc6ba113a58e53cce45d6676fd8ac496d7dc347c55233c708098700608293c19"
# Read-only identity for the original four-burst capture. Never a launch option.
SHARED_RUN = "20261216-031510-441-bb4ef4ef-visual-probe"
SHARED_SHA = "46cb33abb1d0ad3989dbcf8a3a506c7ce470a6e145663c0087043e621feda091"
AUTO_SPEC = "AUTO2/6"
AUTO_ARMED = "r4 auto: armed 2/6 cap=64GiB crop=[0.1, 0.24, 0.62, 0.56]"
PROBE_LIMITS = {"F3": 4, "F4": 2}
PROBE_COUNTS = {"F3": 60, "F4": 16}
PROBE_SPEC = ",".join(f"{k}+{v}" for k,v in PROBE_COUNTS.items())
PROBE_ARMED = "r4 probe: armed key=F3 count=60 F4=16 crop=[0.36, 0.24, 0.28, 0.3] car=[0.05, 0.45, 0.6, 0.35]"
RUNTIME_SHA = "0d104e65fd4b7d8fae5170666762133590a19b0f3577ccf0b67e664e563b08c4"
SETTINGS = "7952987A/settings.ini"
BASE_SHA = "44301ccdb0f5ce3cdb46b28a1500579754d74abe9928ded7e5379142ad2d6b80"
CONTROLS_SHA = "c69d15f149e6d4e0a064e6c4a21b22cd9ce02f95fb63a286f88174ebff87c420"

# Recorded 4K / 30 FPS settings relative to the frozen 60 FPS seed.
BASE = dict(frame_rate="30", directional_shadow_quality="medium", lighting_quality="medium",
            particle_quality="medium", reflection_quality="low", subsurface_scatter_quality="default",
            tessellation="medium", volumetrics_quality="medium", decal_quality="default",
            fur_display_quality="default", hair_simulation_quality="default",
            lens_flares_screen_res_div_exponent="default", pom_quality="default",
            shadow_alpha_shadow_quality="default", shadow_alpha_tinted_shadows="default",
            shadow_grass_shadows="low", shadow_soft_shadows="medium", volumetrics_lighting_quality="low",
            water_reflection_res_x="512", water_reflection_res_y="256", water_tessellation_quality="medium")
PROFILES = {
    "r3": {}, "base": {}, "probe": {}, "auto": {},
    # Normal release runtime. Keep near trees and their distant stand-ins
    # on the same tier without overriding global LOD distances.
    "drive": dict(tree_quality="high", imposter_quality="high",
                  directional_shadow_quality="high", shadow_soft_shadows="high",
                  bvh_quality="high", rt_dynamic_shadows="on",
                  ssro_sample_count="4", upscaler_mode="quality"),
    "tree": {"tree_quality": "default"},
    "quality": {"upscaler_mode": "quality"},
    "soft": {"shadow_soft_shadows": "high"},
    "dynamic": {"rt_dynamic_shadows": "on"},
}


def identity(profile, *, archive=None):
    require(profile in PROFILES, "未知视觉配置")
    if profile == "r3":
        return mip_probe.RUNTIME_PATH, mip_probe.COMMIT, mip_probe.PAIR
    path, digest = (PROBE_PATH, PROBE_SHA) if profile in ("probe", "auto") else (RUNTIME_PATH, RUNTIME_SHA)
    if profile == "probe" and archive == SHARED_RUN:
        digest = SHARED_SHA
    require(re.fullmatch("[0-9a-f]{64}", digest), "尚未固定 R4 运行时 SHA-256")
    descriptor = f"CINDER_COMMIT: {COMMIT}\ncinder.exe SHA-256: {digest}\n".encode("ascii")
    return path, COMMIT, dict(runtime=digest, build=hashlib.sha256(descriptor).hexdigest())


def settings(profile):
    require(profile in PROFILES, "未知视觉配置")
    data = slot.local(slot.SPIN / "baseline" / SETTINGS).read_bytes()
    for changes in (BASE, PROFILES[profile]):
        for key, value in changes.items():
            prefix = (key + " = ").encode()
            data, count = re.subn(rb"(?m)^" + prefix + rb"[^\r\n]+", prefix + value.encode(), data)
            require(count == 1, f"视觉配置项缺失或重复: {key}")
        if changes is BASE:
            require(hashlib.sha256(data).hexdigest() == BASE_SHA, "录像基准设置不符")
    return data


def _check_binaries(root):
    # Cargo's build/deps trees and non-loadable artifacts are not runtime neighbours.
    actual = {p.name for p in mip_probe._root(root).iterdir() if p.suffix.lower() in (".exe", ".dll")}
    require(actual == set(mip_probe.DLLS) | {"cinder.exe"}, f"运行目录缺失或多出 EXE/DLL: {root}")
    mip_probe._plain(root / "cinder.exe")


def verify(profile, *, check_cache=True):
    runtime, _, pair = identity(profile)
    # Walk the large cache once per launch, before the final binary checks.
    if check_cache:
        for _ in mip_probe._walk(mip_probe._root(slot.SPIN / "cache")):
            pass
    for _ in mip_probe._walk(mip_probe._root(slot.SPIN / "baseline")):
        pass
    files = slot.check_seed()
    # The driver's saved camera preference is separate from the frozen seed.
    controls = slot.local(slot.SPIN / "visual-controls.ini")
    if controls.exists():
        slot.verify(controls, CONTROLS_SHA)
        files["visual-controls.ini"] = CONTROLS_SHA
    slot.verify_pair(slot.TARGET, slot.manifest()["next"])
    _check_binaries(slot.HOME / "bin")
    mip_probe.verify_daily()
    if profile == "r3":
        mip_probe.verify()
    else:
        root = runtime.parent
        _check_binaries(root)
        for name, digest in mip_probe.DLLS.items():
            mip_probe._plain(root / name)
            slot.verify(root / name, digest)
        adjacent = dict(mip_probe.ADJACENT)
        if runtime == RUNTIME_PATH:
            adjacent["shader-replace"] = slot.manifest()["shader-replace"]
        for name, digest in adjacent.items():
            mip_probe._check_tree(root / name, digest)
        slot.verify(runtime, pair["runtime"])
    return files


def check():
    verify("base")
    for profile in PROFILES:
        settings(profile)
    print("视觉候选、日常版本、隔离种子及画面配置校验通过。诊断程序在单独运行时核验。")


def check_data(run, profile, *, prepare=False):
    require(run.parent == slot.HOME / "runs" and run.name.endswith("-visual-" + profile),
            "视觉会话路径不符")
    for _ in mip_probe._walk(mip_probe._root(run / "data")):
        pass
    path = run / "data" / SETTINGS
    expected = settings(profile)
    if prepare:
        path.write_bytes(expected)
    require(path.read_bytes() == expected, "视觉会话设置不符")
    return hashlib.sha256(expected).hexdigest()
