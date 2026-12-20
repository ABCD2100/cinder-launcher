"""Double-click front end. No fallback to the public launcher or its save directory."""
import argparse
import subprocess
import sys
import traceback
import uuid
from pathlib import Path

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import session
import slot
import visual


def execute(action,experiments=(),profile=None):
    slot.require(profile is None or action=="visual","--profile 仅支持 visual")
    if action in ("visual","visual-check"):
        slot.require(not experiments,"视觉会话不能混用实验开关")
    if action=="visual-check":
        visual.check()
        return 0
    if action=="check":
        slot.check()
        return 0
    if action=="report":
        import report
        return report.latest()
    with slot.exclusive():
        slot.require(action in (*session.TRIALS,"first","mip","visual"),"无效入口")
        slot.idle()
        if action=="visual":
            import visual_report
            run,code = session.run_test("visual",profile="base" if profile is None else profile)
            report_code = visual_report.save(run)
            return code or report_code
        target = "control" if action=="first" else action
        if action=="mip":
            slot.require(not experiments,"MIP 采样不能混用实验开关")
            run,code = session.run_test("upload",mip=True)
        else:
            run,code = session.run_test(target,experiments=experiments) if experiments else session.run_test(target)
        import report
        report_code = report.save(run)
        return code or report_code


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("action",choices=["first","check","report","mip","visual","visual-check",*session.TRIALS])
    parser.add_argument("--profile",choices=tuple(visual.PROFILES))
    parser.add_argument("--worker",action="store_true")
    parser.add_argument("--sendprep",action="store_true")
    a = parser.parse_args()
    if a.profile is not None and a.action!="visual":
        parser.error("--profile 仅支持 visual")
    experiments = ("sendprep",) if a.sendprep else ()
    if experiments:
        slot.require(a.action in ("control","card"),"实验开关 --sendprep 仅支持 control 或 card 模式")
    if a.worker or a.action not in ("first","mip","visual",*session.TRIALS):
        return execute(a.action,experiments=experiments,profile=a.profile)
    # A separate non-console owner can finish waiting and archiving even when
    # the user closes this display window. It never relies on a pipe to us.
    print("本地隔离测试。请在游戏内正常退出，等待归档完成。保护重开最多一次。",flush=True)
    if a.action=="visual":
        print("视觉对照",a.profile or "base","，4K，30 FPS 上限，关闭插帧。",flush=True)
        if a.profile == "drive":
            print("试驾档，树木与远景替代体均为高，动态阴影开启，FSR 质量。"
                  "只保留常规日志，无需按键、录屏或采样。",flush=True)
        if a.profile == "auto":
            print("自动采树木和车辆，无需按键。首个 FSR 成功后每 6 帧采相邻 2 帧。"
                  "AUTO WAIT 等待，AUTO REC 采集中，AUTO LIMIT 容量已达，AUTO ERROR 采集异常。"
                  "建议驾驶 2～3 分钟，过目标路段再开 8 秒，正常退出。需 80 GiB 可用空间。",flush=True)
        if a.profile == "probe":
            print("左上角小帧率栏显示就绪后，F4 采左侧车轮，F3 提前采中央树冠。看到 REC 松键。"
                  "等 REC 和 WAIT 消失再采，F3 树木 4 次、F4 车辆 2 次，独立计数。最后继续驾驶 8 秒再正常退出。",flush=True)
    if a.action=="mip":
        print("MIP 采样：next-r3-probe，固定 UPLOAD 基线，不启用 #3326 或 #4404。",flush=True)
        print("首次预热可能较久。进世界后按同一路线游玩 3–5 分钟，再正常退出。",flush=True)
    if a.action=="first":
        print("CONTROL 隔离测试。使用已安装的 Next 主线，不切换程序。",flush=True)
    if a.sendprep:
        print("实验开关：CINDER_OPT_SENDPREP=1（#3326 提交拆分）",flush=True)
    log = slot.local(slot.HOME/"console"/(session.stamp()+"-"+uuid.uuid4().hex[:8]+".txt"))
    log.parent.mkdir(exist_ok=True)
    with log.open("xb") as f:
        worker_cmd = [sys.executable,"-E","-s","-B","-X","utf8",Path(__file__).resolve(),a.action,"--worker"]
        if a.action=="visual":
            worker_cmd.extend(["--profile",a.profile or "base"])
        if a.sendprep:
            worker_cmd.append("--sendprep")
        r = subprocess.Popen(worker_cmd,creationflags=subprocess.CREATE_NO_WINDOW,
                             stdin=subprocess.DEVNULL,stdout=f,stderr=subprocess.STDOUT)
    # Only the display reads the progress log. Closing it cannot break
    # the worker's stdout or take ownership of its game process.
    with log.open("rb") as progress:
        while True:
            try:
                r.wait(timeout=1)
            except subprocess.TimeoutExpired:
                pass
            chunk = progress.read()
            if chunk:
                print(chunk.decode("utf-8",errors="replace"),end="",flush=True)
            if r.returncode is not None:
                break
    if r.returncode:
        if a.action=="visual":
            print("视觉会话未通过，请保留日志并运行 visual-check。",log)
        elif a.action=="mip":
            print("MIP 采样未通过。请保留原始日志，不要用普通 upload 替代专用 mip 会话。",log)
        else:
            print("请保留日志并停止重试。用 tools/entry.py check 检查主线版本。",log)
    return r.returncode


if __name__=="__main__":
    try:
        sys.exit(main())
    except Exception:
        traceback.print_exc()
        sys.exit(1)
