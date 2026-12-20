"""Visual-only evidence. A recorded dispatch is not a GPU visibility verdict."""
import csv
import datetime as dt
import hashlib
import math
import re
from collections import Counter

import metrics
import report
import session
import slot
import timeline
import visual
from slot import require

COUNTS = "tree imp tree_drop imp_drop partial no_src stale none_drawn".split()
INTS = "seq frame us status flags reset effective shared".split() + COUNTS
FIELDS = INTS + "render reactive transparency depth mv scale jitter".split()


def event(line, number):
    tokens = line.split("r4 visual: ", 1)[1].split()
    row = dict(s.split("=", 1) for s in tokens)
    require(len(tokens) == len(row) and set(row) == set(FIELDS), f"观测字段不完整或重复 L{number}")
    for key in INTS:
        require(row[key].isascii() and row[key].isdecimal(), f"无效计数 L{number}")
        row[key] = metrics.number(int(row[key]))
    require(row["shared"] <= 1 and row["reset"] <= row["effective"] <= 255, "无效重置或遮罩标记")
    for key in ("reactive", "transparency"):
        require(row[key] in ("bound", "absent", "unresolved", "conflict"), "无效遮罩状态")
    for key in ("depth", "mv"):
        require(re.fullmatch(r"\d+x\d+/\d+", row[key]), "资源描述格式错误")
    for key in ("scale", "jitter"):
        values = row[key].split(",")
        require(len(values) == 2 and all(math.isfinite(float(v)) for v in values), "运动输入无效")
    stamp = dt.datetime.fromisoformat(line.split()[0])
    require(stamp.tzinfo is not None, "缺 UTC 时间")
    return dict(line=number, local=stamp.astimezone().isoformat(timespec="milliseconds"), **row)


def check_profile(lines, profile):
    expected = report.read(slot.HOME / "seed.json")["settings"]
    expected.update(visual.BASE)
    expected.update(visual.PROFILES[profile])
    expected = {k:v for k,v in expected.items() if v != "default"}
    matches = [s.split("options set: ", 1)[1] for s in lines if s.startswith("settings ") and "options set: " in s]
    require(len(matches) == 1, "缺少唯一的实际启动设置")
    items = matches[0].split(", ")
    require(len(items) == len(expected) and dict(x.split("=", 1) for x in items) == expected, "实际启动设置不匹配")
    defaults = [s for s in lines if "the title's own values:" in s]
    require(len(defaults) == 1 and all(re.search(r"\b"+key+r"=1(?:\.0+)?(?:,|$)", defaults[0])
            for key in ("object_detail_distance", "grass_lod", "small_cull_threshold")), "距离或剔除基线不符")
    require(any("recording threads: 6 " in s for s in lines), "录制线程数不符")
    return expected


def collect(lines, profile, sizes):
    size = "2560x1440" if profile == "quality" else "2224x1248"
    require(set(sizes) == {size}, "实测 FSR 输入尺寸与档位不符")
    events = [event(s, n) for n,s in enumerate(lines, 1) if "r4 visual:" in s]
    skips = [n for n,s in enumerate(lines, 1) if "r4 skip:" in s]
    ok = [e for e in events if not e["status"]]
    if profile == "r3":
        require(not events and not skips, "R3 含候选记录")
        return None, []
    require(len(ok) >= sizes[size] > 0 and all(e["render"] == size for e in ok), "缺少 R4 调度或尺寸不符")
    require(sorted(e["seq"] for e in ok) == list(range(1, len(ok)+1))
            and all(e["seq"] == 0 for e in events if e["status"]), "成功调度序号缺失或重复")
    summary = {k:sum(e[k] for e in events) for k in COUNTS}
    summary.update(calls=len(events), failures=len(events)-len(ok), skip_lines=skips,
                   resets=sum(bool(e["effective"]) for e in ok),
                   forced=sum(e["effective"] != e["reset"] for e in ok),
                   shared=sum(e["shared"] for e in ok),
                   masks={k:dict(Counter(e[k] for e in ok)) for k in ("reactive", "transparency")})
    return summary, events


def probe_windows(triggers, *, shared=False):
    limit = 4 if shared else sum(visual.PROBE_LIMITS.values())
    require(1 <= len(triggers) <= limit, "没有触发 GPU 采样或次数超过上限")
    windows = []
    for line in triggers:
        match = re.search(r"r4 probe: presents (\d+)\.\.=(\d+) key=(F[34])$", line)
        require(match is not None, "GPU 采样窗口记录格式错误")
        first, last = map(int, match.groups()[:2])
        key = match[3]
        require(shared or sum(w["key"]==key for w in windows) < visual.PROBE_LIMITS[key],
                f"{key} 采样超过上限")
        require(first >= 2 and last-first+1 == visual.PROBE_COUNTS[key], "GPU 采样窗口长度错误")
        require(not windows or first > windows[-1]["last"]+12, "GPU 采样窗口重叠或过近")
        windows.append(dict(first=first, last=last, key=key))
    return windows


def decode_windows(run, data, rows):
    import mip_probe
    import visual_probe
    root = run/f"attempt-{data['probe_attempt']}"/"frames"
    windows = probe_windows(data.pop("triggers"), shared=run.name==visual.SHARED_RUN)
    data["windows"] = windows
    preview = run/"probe"
    preview.mkdir(exist_ok=True)
    mip_probe._root(preview)
    for win in windows:
        first, key = win["first"], win["key"]
        try:
            folder = root/f"record-toggle-{first}"
            dest = preview/f"{key}-{first}"
            dest.mkdir(exist_ok=True)
            mip_probe._root(dest)
            sample = visual_probe.analyze(folder, rows, first, visual.PROBE_COUNTS[key], dest,
                                          planes=key=="F4", retain_partial=True)
            win["sample"] = sample
            require(not sample["refused"], f"有 {sample['refused']} 个缓冲区缺少映射，保留可核验的样本")
            require(not sample["missing_frames"], f"同帧采样缺口 {len(sample['missing_frames'])} 帧")
        except (ValueError, KeyError, TypeError, IndexError, OverflowError, OSError, ImportError) as e:
            win["error"] = str(e)
    require(not any("error" in w for w in windows), "部分 GPU 窗口不完整，见各段核验结果")


def decode_auto(run, data, rows, preview_seqs=()):
    import mip_probe
    import visual_probe
    triggers = data.pop("triggers")
    starts = [re.search(r"r4 auto: first=(\d+)$", s) for s in triggers if "r4 auto: first=" in s]
    stops = [re.search(r"r4 auto: stop=(error|limit) frame=(\d+)$", s) for s in triggers if "r4 auto: stop=" in s]
    require(not any("r4 probe: presents" in s for s in triggers) and len(starts)==1 and starts[0]
            and len(stops)<=1 and all(stops), "未收到唯一自动采样起点或有混合触发，请保留原始日志")
    first = int(starts[0][1])
    root = mip_probe._root(run/f"attempt-{data['probe_attempt']}"/"frames")
    folder = root/f"record-toggle-{first}"
    require(first>0 and list(root.glob("record-toggle-*")) == [folder], "自动采样目录与触发不符")
    preview = run/"probe"
    preview.mkdir(exist_ok=True)
    mip_probe._root(preview)
    result = visual_probe.analyze(folder, rows, first, 1_000_000, preview,
                                  automatic=True, preview_seqs=preview_seqs)
    table = result.pop("table")
    result["stop"] = stops[0][1] if stops else None
    result["stop_frame"] = int(stops[0][2]) if stops else None
    data["auto"] = result
    with (run/"auto.csv").open("w", newline="", encoding="utf-8-sig") as f:
        writer = csv.DictWriter(f, fieldnames=list(table[0]))
        writer.writeheader()
        writer.writerows(table)
    require(result["adjacent"] and result["common"], "缺少相邻完整四平面或同帧树木及替代体")
    require(not stops and not any(result[k] for k in ("missing","unplanned","lost","extra","gaps","refused","unmapped"))
            and result["tail"] <= 5, "自动采样存在缺口或提前停止，已保留可用记录，详见 auto.csv")


def check_drive(lines, state, folder):
    require("controls_sha" in state and "replay_sha" not in state and not state.get("sampler_sha")
            and not (folder/"frames").exists() and not list(folder.glob("cpu-*.csv")),
            "免采集试驾混入额外采样或回放")
    markers = ("r4 probe:", "r4 auto:", "r4 visual:", "next sample:", "CINDER_CAPTURE=")
    require(not any(token in line for line in lines for token in markers), "试驾日志含采样标记")


def check_drive_settings(lines):
    # The option list alone is insufficient. Check the first settings block
    # written by the title, and the separate upscaler context's dimensions.
    applied = [s for s in lines if "the title's first settings apply: ours put in:" in s]
    require(len(applied)==1, "未确认试驾设置首次写入")
    for key, value in visual.PROFILES["drive"].items():
        if key != "upscaler_mode":
            require(f"{key} {value} (the title's " in applied[0], f"试驾设置未应用 {key}")
    contexts = [s for s in lines if "FSR: the title's upscaler context made " in s]
    require(contexts and all("max_render=2560x1440 max_upscale=3840x2160" in s for s in contexts),
            "未确认 FSR 质量档和 4K 输出上下文")


def validate(run):
    obj = report.read(run / "result.json")
    profile = obj["profile"]
    require(isinstance(profile, str) and profile in visual.PROFILES, "未知画面配置")
    _, commit, pair = visual.identity(profile, archive=run.name)
    digest = hashlib.sha256(visual.settings(profile)).hexdigest()
    require(run.name.endswith("-visual-"+profile) and obj["run"] == run.name and obj["trial"] == "visual"
            and obj["settings_sha"] == digest and obj["variant"] == commit and not obj.get("experiments")
            and obj["status"] == "exited_zero", "视觉会话版本、收尾或设置不符")
    attempts = obj["attempts"]
    n = len(attempts)
    require(n in (1,2) and obj["active_attempt"] == n == len(list(run.glob("attempt-*"))), "尝试次数不符")
    known = dict(slot.manifest(), next=pair)
    previous_end = None
    for i,item in enumerate(attempts,1):
        state, lines = report.check_attempt(run/f"attempt-{i}", item, run, "visual", i, known, commit)
        require(previous_end is None or previous_end <= state["started"], "重开与前一次尝试重叠")
        if profile == "drive":
            check_drive(lines, state, run/f"attempt-{i}")
        previous_end = state["ended"]
        require(state["profile"] == profile and state["settings_sha"] == digest
                and item["status"] == ("exited_zero" if i == n else "cold_drained"), "尝试身份或顺序不符")
    actual = check_profile(lines, profile)
    if profile == "drive":
        check_drive_settings(lines)
        return dict(run=run.name, commit=commit, profile=profile, runtime_sha=pair["runtime"],
                    settings=actual), []
    table = timeline.analyze(lines, "control", strict=True)
    require(all(w["priority"] is not None and w.get("refresh") is not None for w in table["windows"]), "统计窗不完整")
    require(table["summary"]["raised"]["windows"], "没有进入世界后的合格窗口")
    metrics.attach(lines, table, state["pid"], "control")
    counts, rows = collect(lines, profile, table["sizes"])
    data = dict(run=run.name, commit=commit, profile=profile, runtime_sha=pair["runtime"],
                settings=actual, sizes=table["sizes"], stats=table["interval_stats"], observations=counts)
    if "replay_sha" in state:
        data["replay"] = dict(sha256=state["replay_sha"],attempt=n,world_every=8)
    if profile in ("probe","auto"):
        data["probe_attempt"] = n
        data["triggers"] = [line for line in lines if "r4 probe: presents " in line or "r4 auto:" in line]
    return data, rows


def save(run):
    try:
        data, rows = validate(run)
    except (ValueError, KeyError, TypeError, IndexError, OverflowError, OSError) as e:
        print("视觉会话未通过数据核验，请保留原始日志。", e)
        return 2
    if rows:
        with (run/"visual.csv").open("w", newline="", encoding="utf-8-sig") as f:
            writer = csv.DictWriter(f, fieldnames=list(rows[0]))
            writer.writeheader()
            writer.writerows(rows)
    if "probe_attempt" in data:
        try:
            if data["profile"] == "auto":
                decode_auto(run, data, rows)
            else:
                decode_windows(run, data, rows)
        except (ValueError, KeyError, TypeError, IndexError, OverflowError, OSError, ImportError) as e:
            data["probe_error"] = str(e)
    session.write_json(run/"visual.json", data)
    if data["profile"] == "drive":
        message = ("试驾程序、首次画面设置和 FSR 上下文核验通过。"
                   "未启用额外采集。请按实际驾驶画面判断树冠与车轮。")
        (run/"visual.md").write_text(message+"\n", encoding="utf-8")
        print(message, run)
        return 0
    stats = data["stats"]["world"]
    message = [f"# {data['commit']} · {data['profile']}", "",
               f"世界段 {stats['fps']:.2f} FPS，P99 {stats['p99_ms']:.2f} ms。仅作画面对照的背景信息。",
               "日志核验通过，树冠和车底仍需查看录像。"]
    if "replay" in data:
        folder = f"attempt-{data['replay']['attempt']}"
        message[-1] = (f"已核验[手柄回放]({folder}/drive.txt)和日志。"
                       f"[游戏截图]({folder}/frames/)按世界段每 8 帧采样，可能漏掉短暂显隐。"
                       "输入相同不保证路线相同，需核对实际画面。")
    if rows:
        c = data["observations"]
        message += ["", f"FSR 调用 {c['calls']} 次，失败 {c['failures']} 次，跳过 {len(c['skip_lines'])} 次，恢复重置 {c['forced']} 次。",
                    f"树木/替代体剔除调度录制 {c['tree']}/{c['imp']} 次，观测到丢弃 {c['tree_drop']}/{c['imp_drop']} 次。",
                    "visual.csv 使用本机时间和 CPU 录制序号。各项计数为相邻 FSR 调用间的全局活动，不代表 GPU 实际实例数或对应录像帧。"]
    if "probe_attempt" in data:
        message += ["", "## GPU 采样", "CPU 日志单独核验。采样完整也仍需核对目标是否在画面内。"]
        for win in data.get("windows", []):
            key, first = win["key"], win["first"]
            sample = win.get("sample", {})
            detail = win.get("error", "样本完整")
            message.append(f"- [{key} · {first}–{win['last']}](probe/{key}-{first}/) "
                           f"同帧覆盖 {len(sample.get('common_frames', []))}/{visual.PROBE_COUNTS[key]}，{detail}")
            if key == "F3" and sample:
                stages = Counter(s["program"] for s in sample["buffers"])
                draws = sample["draws"]
                message.append(f"  打包与网格剔除缓冲区 {stages['pack']}/{stages['meshlets']} 份，"
                               f"匹配植被绘制 {len(draws)} 次，其中参数截断 {sum(d['truncated'] for d in draws)} 次。"
                               "零份表示未采到，地址重合仅为写入候选。")
        if "auto" in data:
            a = data["auto"]
            message += [f"[自动采样索引](auto.csv) {a['first']}–{a['last']}，每 6 帧采 2 帧。"
                        f"计划 {a['planned']} 帧，四平面齐全 {a['frames']} 帧，连续对 {a['adjacent']} 组，"
                        f"同时有树木和替代体样本 {a['common']} 帧。",
                        f"计划缺口 {a['missing']} 帧，计划外 {a['unplanned']} 帧，索引缺帧 {a['gaps']}，"
                        f"末次完整样本后还有 {a['tail']} 次成功 FSR。"
                        f"缺包条目 {a['lost']}，多余条目 {a['extra']}，辅助缓冲区缺映射 {a['unmapped']}，"
                        f"其他拒绝 {a['refused']}。",
                        f"逐项核对索引及范围，仅解码[预览](probe/)序号 {a['previews']}。"]
            if a["stop"]:
                message.append(f"采样提前停止于 {a['stop_frame']} 帧，原因 {a['stop']}。")
        if "probe_error" in data:
            message.append("GPU 采样核验失败，CPU 记录已保留。"+data["probe_error"])
        elif data["profile"] == "probe":
            absent = set(visual.PROBE_COUNTS)-{w["key"] for w in data["windows"]}
            if absent:
                message.append("未采集 "+"、".join(sorted(absent))+"，对应问题仍缺 GPU 证据。")
        message.append("预览名以 FSR 序号开头。运动矢量为原始值，深度未线性化。树木缓冲区非零字节数不代表实例数。")
    text = "\n".join(message)+"\n"
    (run/"visual.md").write_text(text, encoding="utf-8")
    print(text, run)
    return 2 if "probe_error" in data else 0
