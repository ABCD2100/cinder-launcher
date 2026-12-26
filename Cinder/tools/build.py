"""Local VS toolchain environment for Cargo and the standalone checks."""
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
QA = ROOT / "qa"


def environment():
    vs = r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat"
    raw = subprocess.check_output(
        f'cmd.exe /d /u /c call "{vs}" -arch=amd64 >nul && set', executable=os.environ["COMSPEC"],
        cwd=SRC, encoding="utf-16-le")
    env = {k.upper(): v for k, _, v in (line.partition("=") for line in raw.splitlines()) if k}
    (QA / "tmp").mkdir(parents=True, exist_ok=True)
    caller_ffx = os.environ.get("CINDER_FFX_DIR", "").strip()
    ffx_dir = caller_ffx or str(SRC / "target" / "ffx-fg-v2.4.0" / "stock")
    env.update(PATH=r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64;" + env["PATH"],
               CINDER_BUILD="v1.0.2", CINDER_COMMIT="v1.0.2", RUSTFLAGS="-C target-cpu=x86-64-v3",
               CINDER_FFX_DIR=ffx_dir,
               CARGO_TARGET_DIR=str(SRC / "target"), TEMP=str(QA / "tmp"), TMP=str(QA / "tmp"),
               CINDER_DATA_DIR=str(QA / "data"), CINDER_CACHE_DIR=str(QA / "cache"), CARGO_TERM_COLOR="never")
    for key in ("CINDER_GAME_DIR", "LARP_GAME_DIR", "NEXT_PSO_OBSERVE", "CPU5_DIAG_MODE",
                "CINDER_CARD_TIMES", "LARP_CARD_TIMES", "CINDER_OPT_SENDPREP", "LARP_OPT_SENDPREP"):
        env.pop(key, None)
    # Keep the local checkout, registry and PDB locations out of distributed images.
    home = Path.home()
    cargo = Path(env.get("CARGO_HOME", home / ".cargo"))
    flags = ["-C", "target-cpu=x86-64-v3", f"--remap-path-prefix={ROOT.parent}=.",
             f"--remap-path-prefix={cargo}=cargo", f"--remap-path-prefix={home}=home"]
    if "release" in sys.argv or "--release" in sys.argv:
        flags.extend(["-C", "link-arg=/PDBALTPATH:%_PDB%"])
    del env["RUSTFLAGS"]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    return env


def experiments(env):
    for name in ("conditional", "sendprep"):
        exe = QA / (name + ".exe")
        subprocess.run(["rustc", "+stable", "--test", "--edition=2024", "-C", "target-cpu=x86-64-v3",
                        "-O", ROOT / "experiments" / (name + ".rs"), "-o", exe], cwd=ROOT, env=env, check=True)
        subprocess.run([exe, "--nocapture"], cwd=ROOT, env=env, check=True)
    subprocess.run(["cl", "/nologo", "/EHsc", "/std:c++17", "/O2", "/Foqa/copy_into_block_check.obj",
                    "experiments/copy_into_block_check.cpp", "/link", "d3d12.lib", "dxgi.lib", "dxguid.lib",
                    "/OUT:qa/copy_into_block_check.exe"], cwd=ROOT, env=env, check=True)
    log = QA / "2259-readback.log"
    with log.open("wb") as out:
        subprocess.run([QA / "copy_into_block_check.exe"], cwd=ROOT, env=env, stdout=out, check=True)
    sys.stdout.buffer.write(log.read_bytes())


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(2)
    env = environment()
    if sys.argv[1:] == ["experiments"]:
        experiments(env)
    else:
        sys.exit(subprocess.call(["cargo", "+stable", *sys.argv[1:]], cwd=SRC, env=env))
