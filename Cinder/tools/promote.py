"""Promote locally built Cinder runtime and/or launcher into the verified package slot.

Keeps development builds (`Cinder/src/target/release/cinder.exe`) decoupled from
the pinned formal slot (`Cinder/bin/cinder.exe`), while giving contributors a
single reproducible command to install their self-built binaries and regenerate
BUILD.txt, package/hashes.json, slot.py, tools/visual.py, patches/source.json,
and SHA256SUMS.txt without touching saves, settings, caches, or third-party DLLs.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parents[1]
ROOT = HERE.parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))
if str(HERE / "tools") not in sys.path:
    sys.path.insert(0, str(HERE / "tools"))

import slot

COMMIT_RE = re.compile(r"^(v[0-9]+\.[0-9]+\.[0-9]+|next-r[1-9][0-9]*|next-r3-probe|next-r4-visual)$")


def atomic_copy(src: Path, dst: Path) -> None:
    tmp = dst.with_name(dst.name + ".promote.tmp")
    shutil.copy2(src, tmp)
    os.replace(tmp, dst)


def break_hardlink(path: Path) -> None:
    """Replace a hard-linked Cargo output with an independent regular file (st_nlink == 1)."""
    if path.lstat().st_nlink > 1:
        atomic_copy(path, path)


def atomic_write_text(path: Path, text: str, *, encoding: str = "utf-8", newline: str | None = None) -> None:
    tmp = path.with_name(path.name + ".promote.tmp")
    with tmp.open("w", encoding=encoding, newline=newline) as fh:
        fh.write(text)
    os.replace(tmp, path)


def build_launcher(root: Path = ROOT) -> Path:
    ico = root / "cinder.ico"
    manifest = root / "app.manifest"
    cs_files = [root / "CinderLauncher.cs", root / "F10SettingsCatalog.cs", root / "LauncherI18n.cs"]
    for required in [ico, manifest, *cs_files]:
        slot.require(required.is_file(), f"缺少启动器构建文件: {required}")
    csc = Path(os.environ.get("WINDIR", r"C:\Windows")) / r"Microsoft.NET\Framework64\v4.0.30319\csc.exe"
    slot.require(csc.is_file(), f"未找到 .NET Framework csc.exe: {csc}")
    out_exe = root / "CinderLauncher.exe"
    tmp_exe = root / "CinderLauncher.promote.tmp.exe"
    cmd = [
        str(csc),
        "/nologo",
        "/target:winexe",
        "/platform:anycpu",
        "/codepage:65001",
        "/reference:System.Windows.Forms.dll,System.Drawing.dll,System.Xml.Linq.dll",
        f"/win32icon:{ico}",
        f"/win32manifest:{manifest}",
        f"/out:{tmp_exe}",
        *(str(p) for p in cs_files),
    ]
    proc = subprocess.run(cmd, cwd=root, capture_output=True, text=True)
    if proc.returncode != 0:
        if tmp_exe.exists():
            tmp_exe.unlink()
        raise RuntimeError(f"启动器编译失败 (exit={proc.returncode}):\n{proc.stdout}\n{proc.stderr}")
    os.replace(tmp_exe, out_exe)
    return out_exe


def compute_source_digests(src_dir: Path) -> dict[str, str]:
    digests: dict[str, str] = {}
    for parent, dirs, names in os.walk(src_dir):
        dirs[:] = sorted(d for d in dirs if d not in ("target", "__pycache__", ".git"))
        for name in sorted(names):
            path = Path(parent) / name
            rel = path.relative_to(src_dir).as_posix()
            digests[rel] = slot.sha(path)
    return dict(sorted(digests.items()))


def shader_payload(home: Path) -> dict[str, str]:
    """Match apps/cinder/build.rs. Never promote stale files left in target."""
    sources = home / "src" / "shaders" / "replace"
    built = home / "src" / "target" / "shader-replace"
    payload = {}
    for src in sorted(sources.glob("*.hlsl")):
        layout = any(line.lstrip().startswith("#include") and "view_heap_layout.hlsli" in line
                     for line in src.read_text(encoding="utf-8").splitlines())
        variants = [Path(".")]
        if layout:
            variants.append(Path("heap-2097152"))
        if src.stem == "191ecaed66eea3b1.compute":
            variants += [Path("nvidia-od") / v for v in variants]
        for variant in variants:
            rel = variant / src.with_suffix(".dxil").name
            binary = built / rel
            slot.require(binary.is_file() and binary.stat().st_mtime_ns >= src.stat().st_mtime_ns,
                         f"缺少或过期的替换着色器 {rel}")
            with binary.open("rb") as stream:
                slot.require(stream.read(4) == b"DXBC", f"无效的 DXIL 容器 {rel}")
            payload[rel.as_posix()] = slot.sha(binary)
        for ext in (".views", ".interface"):
            metadata = src.with_suffix(ext)
            if metadata.exists():
                digest = slot.sha(metadata)
                slot.require(slot.sha(built / metadata.name) == digest, f"替换着色器元数据不一致 {metadata.name}")
                payload[metadata.name] = digest
    if sources.exists() or home == HERE:
        slot.require(payload, "替换着色器目录为空")
    return payload


def shader_digest(payload: dict[str, str]) -> str:
    entries = "".join(f"{sha}  {name}\n" for name, sha in sorted(payload.items()))
    return hashlib.sha256(entries.encode()).hexdigest()


def update_build_txt(text: str, commit: str, runtime_sha: str) -> str:
    text, c_count = re.subn(r"(?m)^CINDER_COMMIT: [^\r\n]+", f"CINDER_COMMIT: {commit}", text)
    text, s_count = re.subn(r"(?m)^cinder\.exe SHA-256: [0-9a-fA-F]{64}", f"cinder.exe SHA-256: {runtime_sha}", text)
    slot.require(c_count == 1 and s_count == 1, "BUILD.txt 缺少唯一的 CINDER_COMMIT 或 cinder.exe SHA-256 行")
    return text


def update_visual_py(text: str, commit: str, runtime_sha: str) -> str:
    text, c_count = re.subn(r'(?m)^COMMIT = "[^"]+"', f'COMMIT = "{commit}"', text)
    text, s_count = re.subn(r'(?m)^RUNTIME_SHA = "[0-9a-f]{64}"', f'RUNTIME_SHA = "{runtime_sha}"', text)
    slot.require(c_count == 1 and s_count == 1, "tools/visual.py 缺少唯一的 COMMIT 或 RUNTIME_SHA 声明")
    return text


def update_slot_py(text: str, commit: str, manifest_sha: str) -> str:
    text, c_count = re.subn(r'(?m)^COMMIT = "[^"]+"', f'COMMIT = "{commit}"', text)
    text, m_count = re.subn(r'(?m)^MANIFEST_SHA = "[0-9a-f]{64}"', f'MANIFEST_SHA = "{manifest_sha}"', text)
    slot.require(c_count == 1 and m_count == 1, "slot.py 缺少唯一的 COMMIT 或 MANIFEST_SHA 声明")
    return text


def promote(
    *,
    home: Path = HERE,
    root: Path = ROOT,
    commit: str | None = None,
    runtime_src: Path | None = None,
    launcher_only: bool = False,
    compile_launcher: bool = False,
    dry_run: bool = False,
    verify: bool = True,
) -> dict[str, str]:
    slot_file = home / "slot.py"
    build_file = home / "BUILD.txt"
    visual_file = home / "tools" / "visual.py"
    hashes_file = home / "package" / "hashes.json"
    source_json = home / "patches" / "source.json"
    bin_runtime = home / "bin" / "cinder.exe"
    launcher_exe = root / "CinderLauncher.exe"

    slot_text = slot_file.read_text(encoding="utf-8")
    current_commit_match = re.search(r'(?m)^COMMIT = "([^"]+)"', slot_text)
    slot.require(current_commit_match is not None, "无法从 slot.py 读取当前 COMMIT")
    target_commit = commit or current_commit_match.group(1)
    slot.require(bool(COMMIT_RE.fullmatch(target_commit)), f"非法版本标识: {target_commit}")
    slot.require((root / "cinder.ico").is_file(), f"缺少启动器图标源文件: {root / 'cinder.ico'}")

    src_exe = runtime_src or (home / "src" / "target" / "release" / "cinder.exe")
    shaders = {}
    shader_dirs = [home / "bin" / "shader-replace"]
    # visual.py's base profile also runs this executable. An adjacent copy
    # takes precedence over the shared target directory in shader_replace.rs.
    if src_exe == home / "src/target/release/cinder.exe":
        shader_dirs.append(src_exe.parent / "shader-replace")
    if launcher_only:
        slot.require(bin_runtime.is_file(), f"缺少已安装运行程序: {bin_runtime}")
        runtime_sha = slot.sha(bin_runtime)
    else:
        slot.require(src_exe.is_file(), f"缺少自编译运行程序: {src_exe}")
        slot.require(
            target_commit.encode("ascii") in src_exe.read_bytes(),
            f"运行程序未包含版本标识 {target_commit}，请使用对应 CINDER_COMMIT 重新构建",
        )
        runtime_sha = slot.sha(src_exe)
        shaders = shader_payload(home)
        if shaders and home == HERE:
            import mip_probe
            for installed in shader_dirs:
                slot.local(installed)
                if installed.exists():
                    paths = mip_probe._walk(mip_probe._root(installed))
                    extra = {p.relative_to(installed).as_posix() for p in paths} - shaders.keys()
                    slot.require(not extra, f"{installed} 有额外着色器文件，保留现场 {sorted(extra)}")

    if not dry_run:
        slot.idle()
    if compile_launcher and not dry_run:
        build_launcher(root)
    slot.require(launcher_exe.is_file(), f"缺少图形启动器: {launcher_exe}")
    launcher_sha = slot.sha(launcher_exe)
    raw_build = build_file.read_bytes()
    new_build_text = update_build_txt(raw_build.decode("ascii"), target_commit, runtime_sha)
    new_visual_text = update_visual_py(visual_file.read_text(encoding="utf-8"), target_commit, runtime_sha)
    known = json.loads(hashes_file.read_text(encoding="utf-8"))

    result = {
        "commit": target_commit,
        "runtime": runtime_sha,
        "launcher": launcher_sha,
    }
    if dry_run:
        return result

    if not launcher_only:
        for directory in shader_dirs:
            for rel, digest in shaders.items():
                dst = directory / rel
                if home == HERE:
                    slot.local(dst)
                dst.parent.mkdir(parents=True, exist_ok=True)
                if not dst.is_file() or slot.sha(dst) != digest:
                    atomic_copy(home / "src" / "target" / "shader-replace" / rel, dst)
                    slot.require(slot.sha(dst) == digest, f"替换着色器部署失败 {rel}")
        if shaders:
            known["shader-replace"] = shader_digest(shaders)
        break_hardlink(src_exe)
        if src_exe.resolve() != bin_runtime.resolve():
            atomic_copy(src_exe, bin_runtime)

    atomic_write_text(build_file, new_build_text, encoding="ascii", newline="")
    build_sha = slot.sha(build_file)
    atomic_write_text(visual_file, new_visual_text, encoding="utf-8", newline="\n")

    source_digests = compute_source_digests(home / "src")
    atomic_write_text(
        source_json,
        json.dumps(source_digests, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )

    known["next"] = {"runtime": runtime_sha, "build": build_sha}
    known["launcher"] = launcher_sha
    atomic_write_text(
        hashes_file,
        json.dumps(known, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    manifest_sha = slot.sha(hashes_file)
    new_slot_text = update_slot_py(slot_text, target_commit, manifest_sha)
    atomic_write_text(slot_file, new_slot_text, encoding="utf-8", newline="\n")

    result["build"] = build_sha
    result["manifest"] = manifest_sha

    if verify:
        subprocess.run(
            [sys.executable, "-E", "-s", "-B", "-X", "utf8", str(home / "tools" / "verify_package.py"), "write"],
            cwd=home,
            check=True,
        )
        subprocess.run(
            [sys.executable, "-E", "-s", "-B", "-X", "utf8", str(home / "tools" / "verify_package.py"), "verify"],
            cwd=home,
            check=True,
        )
        subprocess.run(
            [str(slot.POWERSHELL), "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(home / "tests" / "MainlinePreflight.ps1")],
            cwd=home,
            # Let Windows PowerShell find its own Get-FileHash. Python can
            # otherwise forward incompatible PowerShell 7 modules from pwsh.
            env={k: v for k, v in os.environ.items() if k.upper() != "PSMODULEPATH"},
            check=True,
        )
    return result


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Deploy locally built Cinder runtime/launcher and refresh formal package manifests."
    )
    parser.add_argument("--commit", help="Version tag matching slot.py/launch.ps1 (default: keep current COMMIT)")
    parser.add_argument("--runtime", type=Path, help="Path to built cinder.exe (default: Cinder/src/target/release/cinder.exe)")
    parser.add_argument("--launcher-only", action="store_true", help="Keep Cinder/bin/cinder.exe unchanged and only refresh launcher/manifests")
    parser.add_argument("--build-launcher", action="store_true", help="Compile CinderLauncher.exe using csc.exe with cinder.ico and app.manifest before promoting")
    parser.add_argument("--dry-run", action="store_true", help="Validate inputs and print digests without modifying any files")
    parser.add_argument("--no-verify", action="store_true", help="Skip verify_package.py and MainlinePreflight.ps1 after updating files")
    args = parser.parse_args()

    res = promote(
        commit=args.commit,
        runtime_src=args.runtime,
        launcher_only=args.launcher_only,
        compile_launcher=args.build_launcher,
        dry_run=args.dry_run,
        verify=not args.no_verify,
    )
    print(json.dumps(res, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
