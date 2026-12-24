"""Read-only verification of the installed Cinder runtime, run records and isolated seed."""
import contextlib
import hashlib
import json
import msvcrt
import os
from pathlib import Path
import subprocess

HOME = Path(__file__).resolve().parent
ROOT = HOME.parent
PKG = HOME / "package"
SPIN = HOME / "isolated"
EXE, BUILD = "cinder.exe", "BUILD.txt"
TARGET = {"runtime":HOME/"bin"/EXE, "build":HOME/BUILD}
POWERSHELL = Path(os.environ['SystemRoot'])/"System32/WindowsPowerShell/v1.0/powershell.exe"
COMMIT = "v1.0.1"
MANIFEST_SHA = "d844e271492934d841b5229eb7b25e221e0f44b1a11d5b5d30bbaa7f1914ea7c"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def local(path):
    # The mainline runtime, manifest and seed must never be redirected.
    path = path.absolute()
    require(path.is_relative_to(ROOT) and ".." not in path.parts, f"路径越界 {path}")
    for p in [path, *path.parents]:
        if p == ROOT:
            break
        require(not p.is_symlink() and not os.path.isjunction(p), f"拒绝链接路径 {p}")
    return path


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verify(path, expected):
    require(sha(local(path)) == expected, f"文件校验失败，保留现场 {path}")


def manifest():
    path = PKG/"hashes.json"
    verify(path, MANIFEST_SHA)
    return json.loads(path.read_text(encoding="utf-8"))


def verify_pair(paths, pair):
    for key, path in paths.items():
        verify(path, pair[key])


def current():
    return {k:sha(local(p)) if p.is_file() else None for k,p in TARGET.items()}


def busy():
    ps = "Get-Process -Name 'cinder','cinder-cpu3','cinder-cpu4','CinderLauncher' -ErrorAction SilentlyContinue | ForEach-Object { $_.Id }; exit 0"
    r = subprocess.run([POWERSHELL,"-NoProfile","-NonInteractive","-Command",ps],
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True,
                       creationflags=subprocess.CREATE_NO_WINDOW, timeout=20)
    require(not r.stderr, "无法检查运行进程")
    return r.stdout.decode("ascii").split()


@contextlib.contextmanager
def exclusive():
    with local(HOME/"session.lockfile").open("a+b") as f:
        f.seek(0)
        try:
            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError as e:
            raise ValueError("另一次测试或切换仍在运行") from e
        try:
            yield
        finally:
            msvcrt.locking(f.fileno(), msvcrt.LK_UNLCK, 1)


def idle():
    require(not busy(), "请先退出全部 Cinder 游戏和启动器")


def check_seed():
    verify(HOME/"seed.json",manifest()["seed"])
    files = json.loads((HOME/"seed.json").read_text(encoding="utf-8"))["files"]
    require(not (SPIN/"user.ps1").exists(),"测试目录出现额外 user.ps1")
    require(local(SPIN/"cache/pipelines").is_dir(),"缺少 Cinder/isolated 隔离缓存")
    for k,h in files.items():
        verify(SPIN/k,h)
    actual = set()
    for f in (SPIN/"baseline").rglob("*"):
        if local(f).is_file():
            actual.add(f.relative_to(SPIN).as_posix())
    require(actual=={k for k in files if k.startswith("baseline/")},"种子文件集合有变")
    return files


def check():
    pair = current()
    print("主线 Cinder/bin/cinder.exe 和 Cinder/BUILD.txt 的 SHA-256",pair)
    processes = busy()
    print("运行中的 Cinder / 启动器 PID",processes or "无")
    print("可用日志与未收尾记录")
    for base in (HOME/"logs/sessions", HOME/"docs/history/SpinAB/runs", HOME/"docs/history/GPU1/runs", HOME/"runs"):
        if not base.exists():
            continue
        for p in sorted(base.iterdir())[-10:]:
            label = ""
            if p.is_dir():
                if base.parent == HOME:
                    try:
                        label = json.loads((p/"result.json").read_text(encoding="utf-8"))["status"]
                        if label in ("running","preparing") and not processes:
                            label += "（没有活动进程，可能中断，保留原始流）"
                    except (OSError,ValueError,KeyError):
                        label = "未收尾，查看 attempt-*/state.json 和原始流"
                else:
                    label = "有归档" if list(p.glob("logs/sessions/*.log")) else "缺归档"
            print(" ",base.relative_to(ROOT)/p.name,label)
    known = manifest()
    verify_pair(TARGET,known["next"])
    print("当前主线", COMMIT, "，文件对一致。只读检查不会启动或切换程序。")
    check_seed()
    print("隔离配置和测试种子核验通过")
