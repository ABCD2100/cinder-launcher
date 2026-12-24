"""Build a Windows x64 release ZIP from an independently reviewed, fully populated directory."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PS = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
TITLE = "Cinder-Launcher-v1.0.1"
ZIP = TITLE + "-Windows-x64.zip"
INVENTORY = "packaging/files.json"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inventory(root):
    result = {}
    for path in root.rglob("*"):
        if path.is_symlink() or path.is_junction():
            raise ValueError(f"Unexpected link: {path}")
        if path.is_file():
            result[path.relative_to(root).as_posix()] = digest(path)
    return result


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def powershell(root, name, *args, rejection=None):
    proc = subprocess.run(
        [PS, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", root / name, *args],
        cwd=root, capture_output=True
    )
    if rejection:
        require(proc.returncode != 0 and rejection.encode() in proc.stderr, proc.stderr[:600])
        print("PASS rejected", rejection)
    else:
        require(proc.returncode == 0, proc.stderr[:600])
        print(proc.stdout.decode("ascii", errors="replace").strip())


def verify(root):
    subprocess.run([sys.executable, "-B", "-X", "utf8", root / "Cinder/tools/verify_package.py", "verify"],
                   check=True, cwd=root)
    powershell(root, "Cinder/tests/MainlinePreflight.ps1")


def check_import(root, external, pre):
    script = "Setup-Dependencies.ps1"
    powershell(root, script, rejection="Missing dependencies")
    source = root.parent / "离线 DLL"
    for name in external:
        path = source / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes((ROOT / "Cinder/bin" / name).read_bytes())
    args = ("-Source", source)
    last = source / "vcruntime140_1.dll"
    data = last.read_bytes()
    last.unlink()
    powershell(root, script, *args, rejection="Missing dependency")
    last.write_bytes(b"invalid")
    powershell(root, script, *args, rejection="Dependency digest mismatch")
    last.write_bytes(data)
    target = root / "Cinder/bin/msvcp140.dll"
    target.write_bytes(b"preserve")
    powershell(root, script, *args, rejection="Dependency digest mismatch")
    require(target.read_bytes() == b"preserve", "Overwrote existing file")
    target.unlink()
    lock = root / "external-dlls.json"
    saved = lock.read_bytes()
    lock.write_bytes(b"{}")
    powershell(root, script, *args, rejection="Wrong dependency manifest")
    lock.write_bytes(saved)
    require(inventory(root) == pre, "Failed setup changed the package")
    powershell(root, script, *args)
    powershell(root, script, *args)
    powershell(root, script)
    verify(root)


def main():
    require(sys.version_info >= (3, 12) and __debug__, "Use Python 3.12+ without -O")
    lock = ROOT / INVENTORY
    require(lock.is_file(), "Use a separate clean staging directory with packaging/files.json")
    reviewed = json.loads(lock.read_text(encoding="utf8"))
    reviewed[INVENTORY] = digest(lock)
    require(inventory(ROOT) == reviewed, "Review changed files before packing")
    require("LOCAL-ONLY.txt" not in reviewed and "RELEASE.txt" in reviewed, "Expected a release directory")
    require((ROOT / "RELEASE.txt").read_text(encoding="utf8").splitlines()[0] ==
            "Cinder Launcher v1.0.1 | Windows x64", "Incorrect release marker")
    require(reviewed["Cinder/options.ini"] == reviewed["Cinder/options.example.ini"], "Non-default options")
    external = json.loads((ROOT / "external-dlls.json").read_text(encoding="ascii"))
    exclude = {"Cinder/bin/" + name: value for name, value in external.items()}
    require(len(exclude) == 8 and exclude.items() <= reviewed.items(), "External DLL mismatch")
    powershell(ROOT, "Setup-Dependencies.ps1")
    verify(ROOT)
    keep = {name: value for name, value in reviewed.items() if name not in exclude}
    require(not set(keep.values()).intersection(exclude.values()), "Duplicate external binary")
    require(sum(k.lower().endswith(".dll") for k in keep) == 7, "Unexpected DLL count")
    require(len({k.casefold() for k in keep}) == len(keep), "Ambiguous Windows paths")
    out = ROOT.parent / ZIP
    checksum = out.with_suffix(".zip.sha256")
    require(not out.exists() and not checksum.exists(), "Use a new output directory")
    with tempfile.TemporaryDirectory(prefix="Cinder 核验 ", dir=ROOT.parent) as tmp:
        candidate = Path(tmp) / ZIP
        with zipfile.ZipFile(candidate, "x", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
            for name in sorted(keep):
                z.write(ROOT / name, TITLE + "/" + name)
            for name in ("Cinder/qa", "Cinder/isolated/cache/pipelines"):
                z.mkdir(TITLE + "/" + name + "/")
        with zipfile.ZipFile(candidate) as z:
            require(z.testzip() is None, "ZIP CRC failure")
            z.extractall(tmp)
        unpacked = Path(tmp) / TITLE
        require(inventory(unpacked) == keep, "Extracted inventory mismatch")
        check_import(unpacked, external, keep)
        require(inventory(unpacked) == reviewed, "Restored package differs from reviewed inputs")
        final_hash = digest(candidate)
        candidate.rename(out)
        checksum.write_text(f"{final_hash}  {out.name}\n", encoding="ascii")
        print(f"PASS {len(keep)} files, {out.stat().st_size} bytes, SHA256 {final_hash}")


if __name__ == "__main__":
    main()
