"""Parameter refusal using copied launch scripts and an unexecutable fake title."""
from pathlib import Path
import os
import subprocess
import uuid
import shutil

here=Path(__file__).resolve().parents[1]
lab=here/"qa"/("reject-"+uuid.uuid4().hex[:8])
bin=lab/"Cinder/bin"
bin.mkdir(parents=True)
title=lab/"stub"
title.mkdir()
(title/"game_scarlett_master.exe").write_bytes(b'not a program')
(bin.parent/"game-dir.txt").write_text(str(title),"utf-8")
(bin/"cinder.exe").write_bytes(b'not executable')
shutil.copyfile(here/"bin/launch.ps1",bin/"launch.ps1")

pw=Path(os.environ["SystemRoot"])/"System32/WindowsPowerShell/v1.0/powershell.exe"


def refuse(args,why):
    p=subprocess.run([pw,"-NoProfile","-ExecutionPolicy","Bypass","-File",*args],
                     creationflags=subprocess.CREATE_NO_WINDOW,cwd=lab,capture_output=True,timeout=25)
    data=p.stderr+p.stdout
    assert p.returncode and any(k.encode() in data for k in why),(args,p.returncode,data[-500:])
    assert not (bin.parent/"logs").exists() and not (lab/"runs").exists()
    print('PASS',args,why)


for opt in (["-CompileThreads","0"],["-CompileThreads","9"],["-InputMode","auto2"],["-Prompts","unknown"]):
    refuse([bin/"launch.ps1",*opt],["ParameterArgumentValidationError","ValidateSet","ValidateRange"])
for pair in ("wait_spin_us=201","pipeline_wait_ms=-1","kept_mips_mb=16385","gpu_queue=invalid",
             "dstorage_staging_mb=513","preload_threads=9","audio_lock=no"):
    (bin.parent/"options.ini").write_text(pair+"\n","ascii")
    refuse([bin/"launch.ps1"],[pair.partition("=")[0]])
(bin.parent/"options.ini").write_text("wait_spin_us=50","ascii")
refuse([bin/"launch.ps1"],["missing mainline BUILD"])
print("12 parameter rejections, no process or run log created by copied scripts")
