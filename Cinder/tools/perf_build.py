"""Opt-in Windows builds and offline instrumentation PGO for cinder.exe."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import subprocess
import uuid

import build


TARGET = "x86_64-pc-windows-msvc"
ROOT = build.SRC / "target" / "perf"


def require_file(path):
    if not path.is_file() or not path.stat().st_size:
        raise ValueError(f"missing or empty file: {path}")
    return path


def profdata_tool(override):
    if override:
        return require_file(override.resolve())
    sysroot = subprocess.check_output(
        ["rustc", "+stable", "--print", "sysroot"], cwd=build.SRC, text=True).strip()
    tool = Path(sysroot) / "lib" / "rustlib" / TARGET / "bin" / "llvm-profdata.exe"
    if not tool.is_file():
        raise ValueError("need stable llvm-tools-preview or --llvm-profdata PATH")
    return tool


def run(args):
    root = ROOT / args.cpu / args.profile / ("run-" + args.session)
    raw = root / "raw"
    instrumented = root / "generate" / TARGET / args.profile / "cinder.exe"
    if args.action == "sample":
        require_file(instrumented)
        inputs = [path.resolve(strict=True) for path in args.input]
        # Only a successful offline translation may contribute a new sample.
        pending = raw / f"{uuid.uuid4().hex}.pending"
        env = os.environ.copy()
        env.update(LLVM_PROFILE_FILE=str(pending), CINDER_DATA_DIR=str(root / "data"),
                   CINDER_CACHE_DIR=str(root / "cache"),
                   CINDER_SHADER_REPLACE=str(build.SRC / "target" / "shader-replace"))
        subprocess.run([instrumented, "translate", *inputs], cwd=build.SRC, env=env, check=True)
        profile = pending.with_suffix(".profraw")
        require_file(pending).rename(profile)
        return profile

    if args.action in ("merge", "use"):
        samples = sorted(raw.glob("*.profraw"))
        if not samples:
            raise ValueError(f"no .profraw samples in {raw}")
        # Cargo fingerprints flags, so changed data must also change the -C path.
        fingerprint = hashlib.sha256()
        for path in samples:
            with require_file(path).open("rb") as stream:
                fingerprint.update(hashlib.file_digest(stream, "sha256").digest())
        merged = root / (fingerprint.hexdigest() + ".profdata")
        if args.action == "merge":
            pending = root / f"{uuid.uuid4().hex}.tmp"
            subprocess.run([profdata_tool(args.llvm_profdata), "merge", "-o", pending, *samples],
                           cwd=build.SRC, check=True)
            require_file(pending).replace(merged)
            return merged
        if not merged.is_file():
            raise ValueError("run merge for the current samples before use")
        require_file(merged)

    flags = [f"-Ctarget-cpu={args.cpu}"]
    if args.action == "generate":
        if instrumented.exists() or (raw.exists() and any(raw.iterdir())):
            raise ValueError("choose a fresh --session for a new instrumented build")
        raw.mkdir(parents=True, exist_ok=True)
        flags.append(f"-Cprofile-generate={raw}")
    elif args.action == "use":
        flags.append(f"-Cprofile-use={merged}")
    out = root / args.action
    env = build.environment()
    env.pop("RUSTFLAGS", None)
    env.pop("LLVM_PROFILE_FILE", None)
    env.update(CARGO_TARGET_DIR=str(out), CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags))
    # --target keeps profile instrumentation off host build scripts and proc macros.
    subprocess.run(["cargo", "+stable", "build", "--locked", "--target", TARGET,
                    "--profile", args.profile, "-p", "cinder", "--bin", "cinder"],
                   cwd=build.SRC, env=env, check=True)
    return require_file(out / TARGET / args.profile / "cinder.exe")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build", "generate", "sample", "merge", "use"))
    parser.add_argument("--cpu", choices=("x86-64-v3", "native"), default="x86-64-v3")
    parser.add_argument("--profile", choices=("release", "fat"), default="fat")
    parser.add_argument("--session", default="local", help="fresh name for each training series")
    parser.add_argument("--input", type=Path, nargs="+", help="sample only: offline shader inputs")
    parser.add_argument("--llvm-profdata", type=Path, help="merge only: matching LLVM executable")
    args = parser.parse_args(argv)
    if not re.fullmatch(r"[a-zA-Z0-9_-]{1,32}", args.session):
        parser.error("invalid --session (use 1-32 letters, digits, underscores or hyphens)")
    if bool(args.input) != (args.action == "sample"):
        parser.error("--input is required for sample and invalid for other stages")
    if args.llvm_profdata and args.action != "merge":
        parser.error("--llvm-profdata is only valid for merge")
    try:
        print(run(args))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
