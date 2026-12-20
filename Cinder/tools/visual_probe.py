"""Decode bounded passrec packs. No game, driver or screen access."""
import hashlib
import re

import mip_probe
from slot import require

TREE = {"55679a0547649d0b": "tree", "89d08e561897d4e5": "imposter"}
STAGES = {**TREE, "c1488f485ad606fb":"pack", "4fb416369fc50b6e":"meshlets"}
FOLIAGE = {"d9b6b0349db3f236", "dd815378fda6ddf6", "1e1cb1f01cf77868", "0ab4bb8fa081cbb1", "ec6e4c363cf9ef2b"}
FSR_SLOTS = {("in", "color"): "in", ("out", "color"): "out", ("in", "mv"): "mv", ("in", "depth"): "depth"}
# ffx.rs::surface_format describes the resource. packs.txt uses the DXGI
# footprint of subresource 0, including the R32 plane of D32+stencil.
FFX = {"mv": 18, "depth": 28}
FOOTPRINTS = {"mv": {34: 34}, "depth": {19: 39, 20: 39, 21: 39, 40: 40, 41: 41}}
COPY = re.compile(
    r"  copy file (\S+) role (\w+) place ([\w-]+) resource (0x[0-9a-fA-F]+)"
    r"(?: host (0x[0-9a-fA-F]+))?(?: format (\d+))? footprint (\d+) size (\d+)x(\d+)x(\d+)"
    r" box (\d+),(\d+),(\d+),(\d+) pitch (\d+) rows (\d+)(?: state 0x[0-9a-fA-F]+)?"
)


def unpack(folder):
    mip_probe._root(folder)
    for name in ("packs.txt", "index.txt"):
        mip_probe._plain(folder/name)
    packs, ranges, sizes = {}, {}, {}
    for line in (folder/"packs.txt").read_text("utf-8").splitlines():
        key, name, *numbers = line.split()
        require(key not in packs and re.fullmatch(r"pack-\d+\.bin", name), "重复条目或非法数据包路径")
        start, length, width, height, fmt, pitch, rows = map(int, numbers)
        path = folder/name
        if path not in sizes:
            require(not mip_probe._plain(path), "数据包应为普通文件")
            sizes[path] = path.stat().st_size
        require(start >= 0 and 0 < length == pitch*rows <= 32 << 20 and start+length <= sizes[path]
                and 0 < width <= pitch and height == rows > 0, "错误的读回范围")
        packs[key] = (path, start, length, width, height, fmt, pitch)
        ranges.setdefault(path, []).append((start, start+length))
    for spans in ranges.values():
        spans.sort()
        require(all(a[1] <= b[0] for a, b in zip(spans, spans[1:])), "数据包样本重叠")
    return packs


def pixels(raw, width, height, fmt, pitch):
    """Stored channel values without row padding or alpha. No color space conversion."""
    import numpy as np
    if fmt in (9, 10, 27, 28, 29, 87, 90, 91):
        half = fmt in (9, 10)
        stride = 8 if half else 4
        require(pitch >= width*stride, "颜色行不足")
        rgb = np.ndarray((height, width, 4), "<f2" if half else "u1", raw,
                         strides=(pitch, stride, stride//4))[:, :, :3].astype("f4")
        if not half:
            rgb /= 255
        if fmt in (87, 90, 91):
            rgb = rgb[:, :, ::-1]
    else:
        require(fmt in (24, 26, 67) and pitch >= width*4, f"暂未支持的颜色格式 {fmt}")
        word = np.ndarray((height, width), "<u4", raw, strides=(pitch, 4))
        if fmt == 24:
            rgb = np.stack([(word >> i) & 1023 for i in (0, 10, 20)], axis=2).astype("f4")/1023
        elif fmt == 67:
            # R9G9B9E5_SHAREDEXP: three unsigned mantissas, bias 15, 9 fraction bits.
            mantissa = np.stack([(word >> i) & 511 for i in (0, 9, 18)], axis=2).astype("f4")
            rgb = np.ldexp(mantissa, (word >> 27).astype("i4")[:, :, None] - 24)
        else:
            # R11G11B10_FLOAT has half's exponent but no sign.
            rgb = np.stack([(((word >> i) & ((1 << n)-1)) << (15-n)).astype("<u2").view("<f2")
                            for i,n in ((0,11),(11,11),(22,10))], axis=2).astype("f4")
    require(np.isfinite(rgb).all(), "非有限颜色样本")
    return rgb


def _read(path, start, length):
    with path.open("rb") as stream:
        stream.seek(start)
        raw = stream.read(length)
    require(len(raw) == length, "读取不完整")
    return raw


def _plane_layout(place, sample, resource_fmt, pitch, event, color):
    tw, th = sample["texture"]
    w, h, fmt = sample["width"], sample["height"], sample["format"]
    require(event.get(place) == f"{tw}x{th}/{FFX[place]}" and event["render"] == f"{tw}x{th}"
            and sample["texture"] == color["texture"],
            f"{place} 资源尺寸或 FFX 格式与观测不符")
    require(FOOTPRINTS[place].get(resource_fmt) == fmt and pitch >= 4*w and pitch % 4 == 0,
            f"{place} 的 DXGI 资源格式、读回格式或行距无效")
    # passrec::crop_box must copy a depth-stencil resource whole. Only
    # that exact full image or the color ROI can represent this input.
    left, top = color["origin"]
    cw, ch = color["width"], color["height"]
    roi = [left, top, cw, ch]
    box = [*sample["origin"], w, h]
    require(box == roi or (place == "depth" and box == [0, 0, tw, th]),
            f"{place} 与输入颜色采样区域不符")
    sample.update(resource_format=resource_fmt, ffx_format=FFX[place], roi=roi)
    return box, roi


def _plane(place, raw, sample, resource_fmt, pitch, event, color, preview):
    """Statistics use stored vectors (before FSR scale) and device depth."""
    import numpy as np
    box, roi = _plane_layout(place, sample, resource_fmt, pitch, event, color)
    _, _, w, h = box
    left, top, cw, ch = roi
    if place == "mv":
        xy = np.ndarray((h, w, 2), "<f2", raw, strides=(pitch, 4, 2)).astype("f4")
        require(np.isfinite(xy).all(), "非有限运动矢量")
        x, y = xy[:, :, 0], xy[:, :, 1]
        values = np.hypot(x, y)
    else:
        values = np.ndarray((h, w), "<f4", raw, strides=(pitch, 4))
        require(np.isfinite(values).all(), "非有限深度")
        if box != roi:
            values = values[top:top+ch, left:left+cw]
    stats = dict(min=float(values.min()), max=float(values.max()), mean=float(values.mean(dtype="f8")),
                 p95=float(np.percentile(values, 95)), nonzero=int(np.count_nonzero(values)))
    sample["stats"] = stats
    if place == "mv":
        stats.update(mean_x=float(x.mean(dtype="f8")), mean_y=float(y.mean(dtype="f8")))
        if preview:
            # Signed X/Y in red/green, magnitude in blue. Fixed range across frames.
            return np.stack((0.5+x/64, 0.5+y/64, values/32), axis=2)
    elif preview:
        # Expand small reversed-Z values without inferring a camera projection.
        return np.log1p(values.clip(0, 1)*100000)/np.log1p(100000)


def _decode(pair, slot, event, source, resource_fmt, output):
    import numpy as np
    from PIL import Image
    path, start, length, w, h, fmt, pitch = source
    raw = _read(path, start, length)
    sample = pair[slot]
    sample["sha256"] = hashlib.sha256(raw).hexdigest()
    if slot in FFX:
        mapped = _plane(slot, raw, sample, resource_fmt, pitch, event, pair["in"], output is not None)
    else:
        require(resource_fmt == fmt, "颜色资源和读回格式不符")
        rgb = pixels(raw, w, h, fmt, pitch)
        if output is None:
            return
        mapped = np.maximum(rgb, 0)
        if fmt in (9, 10, 26, 67):
            mapped = (mapped/(1+mapped))**(1/2.2)
    if output is not None:
        dst = output/f"{pair['seq']}-{slot}.png"
        if dst.exists():
            mip_probe._plain(dst)
        Image.fromarray((mapped.clip(0,1)*255).round().astype("u1")).save(dst)


def analyze(folder, rows, first, count, output=None, planes=False, *, retain_partial=False, automatic=False, preview_seqs=()):
    """Require four copies per FSR exec for cars, or color pairs and tree buffers by default."""
    packs = unpack(folder)
    events = {}
    for r in rows:
        if r["seq"] and not r["status"]:
            require(r["seq"] not in events, "重复 FSR 观测序号")
            events[r["seq"]] = r
    observed, pairs, samples, missing = set(), {}, [], []
    textures, draws = [], []
    current = submitted = None
    frames_seen, lost, refused = set(), [], []
    require(not automatic or not planes, "自动采样同时包含树木和车辆")
    for line in (folder/"index.txt").read_text("utf-8").splitlines():
        if line.startswith("frame "):
            submitted = int(line.split()[1])
            if automatic:
                require(first <= submitted < first+count and submitted not in frames_seen, "重复帧或超出自动窗口")
                frames_seen.add(submitted)
            current = None
            continue
        if line.startswith("exec "):
            header, what = line.split(" what ", 1)
            tokens = header.split()
            fields = dict(zip(tokens[::2], tokens[1::2], strict=True))
            require(len(fields)*2 == len(tokens) and {"exec", "frame", "program"} <= fields.keys(), "执行字段重复或缺失")
            frame, exe = int(fields["frame"]), int(fields["exec"])
            require(submitted is None or frame == submitted, "执行记录与提交帧不符")
            require(first <= frame < first+count and exe not in observed, "重复执行或超出采样窗口")
            observed.add(exe)
            if automatic:
                require(submitted is not None, "自动采样缺少提交帧头")
                recorded = int(fields["recorded-at-frame"])
                require(first <= recorded <= frame, "录制帧与提交顺序不符")
            current = fields["program"]
            order = dict(submission=int(fields.get("submission",0)), list=int(fields.get("list",0)),
                         pos=int(fields.get("pos",0)), in_submission=int(fields.get("list-in-submission",0)))
            if current.startswith("foliage:"):
                shader = current.split(":")[1]
                require(not planes and shader in FOLIAGE and
                        {"submission","list","pos","list-in-submission"} <= fields.keys(), "植被绘制标识不符")
                draws.append(dict(frame=frame, execution=exe, program=shader, what=what, **order))
            if current == "amd-fsr":
                meta = dict(item.split("=", 1) for item in what.split())
                require(len(meta) == len(what.split()) and {"seq","status","render","jitter"} <= meta.keys(),
                        "FSR 字段重复或缺失")
                seq = int(meta["seq"])
                require(seq > 0 and seq in events and seq not in pairs and meta["status"]=="0" and
                        meta["render"]==events[seq]["render"] and meta["jitter"]==events[seq]["jitter"],
                        "FSR 调用与原始观测不符")
                pairs[seq] = dict(frame=frame, seq=seq, render=meta["render"], jitter=meta["jitter"])
                if automatic:
                    pairs[seq].update(recorded=recorded, local=events[seq]["local"])
                if planes:
                    pairs[seq]["execution"] = exe
                hosts, resources = set(), set()
            continue
        if not line.startswith("  copy "):
            continue
        require(current is not None, "缺少执行记录")
        if not line.startswith("  copy file "):
            if automatic:
                refused.append((frame, line.strip()))
            missing.append(line.strip())
            continue
        match = COPY.fullmatch(line)
        require(match is not None, "无效的样本索引")
        key, role, place, resource, host, texture_fmt, *shape = match.groups()
        require(key == f"f{frame}-e{exe}-{role}-{place}.prb", "样本缺失或身份错误")
        if automatic and key not in packs:
            lost.append(frame)
            continue
        require(key in packs, "样本缺失或身份错误")
        source = packs.pop(key)
        path, start, length, w, h, fmt, pitch = source
        fmt0, tw, th, layers, x, y, bw, bh, stride, lines = map(int, shape)
        require((fmt0,bw,bh,stride,lines)==(fmt,w,h,pitch,h) and layers==1 and x+w<=tw and y+h<=th,
                "索引和数据包尺寸不符")
        if current == "amd-fsr":
            slot = FSR_SLOTS.get((role, place))
            require(slot and slot not in pairs[seq] and int(resource, 16), "重复或错误的 FSR 样本")
            # Old color-only fixtures omit host/format. A plane's DXGI
            # footprint alone cannot establish the resource identity.
            if automatic or planes or place in FFX or host is not None:
                require(host is not None and texture_fmt is not None, "缺失宿主纹理或 DXGI 资源格式")
                address = int(host, 16)
                require(address and address not in hosts and int(resource, 16) not in resources,
                        "FSR 纹理重复或为空")
                hosts.add(address)
                resources.add(int(resource, 16))
            resource_fmt = int(texture_fmt) if texture_fmt is not None else fmt
            pairs[seq][slot] = dict(width=w, height=h, origin=[x,y], texture=[tw,th], format=fmt)
            textures.append((seq, slot, source, resource_fmt))
        elif current.startswith("foliage:"):
            draw = draws[-1]
            require(role=="in" and place in ("args","count") and place not in draw and fmt==0 and host
                    and h==1 and length==w<=4096, "无效的间接绘制样本")
            if place=="args":
                draw["host"] = int(host,16)
                require(f" at={resource} " in draw["what"], "绘制地址不匹配")
            draw[place] = True if automatic else _read(path,start,length)
        else:
            kind = STAGES.get(current.split(":")[-1])
            require(kind and role=="out" and place.startswith("uav-") and fmt==0 and
                    h==1 and length==w<=4096, "未知剔除样本")
            if automatic:
                samples.append((frame, kind))
                continue
            raw = _read(path, start, length)
            samples.append(dict(frame=frame, execution=exe, program=kind, slot=place, address=int(resource,16),
                                host=int(host or "0",16), **order,
                                bytes=w, nonzero_bytes=w-raw.count(0), sha256=hashlib.sha256(raw).hexdigest()))
    if automatic:
        return _auto_index(first, frames_seen, events, pairs, textures, draws, samples, lost, refused,
                           len(packs), output, preview_seqs)
    require(pairs and all("in" in p and "out" in p for p in pairs.values()), "缺失同次 FSR 调用的前后画面")
    # Retain usable color previews even if an auxiliary buffer was refused.
    # An incomplete burst still fails and cannot pass the GPU checks below.
    for seq, slot, source, resource_fmt in textures:
        _decode(pairs[seq], slot, events[seq], source, resource_fmt, output)
    # Keep valid pairs only for reports that mark the burst as failed.
    # Never infer a zero from an unmapped buffer or accept a malformed copy.
    if missing:
        require(retain_partial and not planes and all(
            re.fullmatch(r"copy refused no buffer mapping role out place uav-compute-\d+-\d+ resource 0x0 host 0x0 format 0 footprint 0 size 0x1x1 box 0,0,0,1 pitch 0 rows 1 state 0x0", line)
            for line in missing), f"有 {len(missing)} 个拒绝或丢失的读回样本，首项 {missing[:1]}")
    frames = {p["frame"] for p in pairs.values()}
    if planes:
        for pair in pairs.values():
            require(FFX.keys() <= pair.keys(), f"FSR seq={pair['seq']} 缺失同次调用的运动矢量或深度")
        require(not packs, "数据包存在未匹配的样本")
        common = frames
    else:
        require({s["program"] for s in samples} >= set(TREE.values()), "缺少树木或远景替代体的 GPU 样本")
        common = frames.intersection(*({s["frame"] for s in samples if s["program"]==kind} for kind in TREE.values()))
        require(common, "没有同时含两种剔除样本和 FSR 画面的提交帧")
    import visual_draw
    decoded = visual_draw.decode(draws, samples) if draws else []
    return dict(pairs=list(pairs.values()), buffers=samples, draws=decoded, refused=len(missing), paired_frames=sorted(frames),
                common_frames=sorted(common), missing_frames=sorted(set(range(first, first+count))-common))


def _auto_index(first, seen, events, pairs, textures, draws, samples, lost, refused, extra, output, preview_seqs):
    """Check all layouts and ranges, decode only requested FSR sequences."""
    from collections import Counter
    require(seen and first in seen, "自动采样缺少首帧")
    last = max(seen)
    planned = {f for f in range(first, last+1) if (f-first)%6 < 2}
    counters = {f:Counter() for f in seen | planned}
    for frame, kind in samples:
        counters[frame][kind] += 1
    for draw in draws:
        counters[draw["frame"]]["draws"] += int("args" in draw)
    for frame in lost:
        counters[frame]["lost"] += 1
    for frame, line in refused:
        kind = "unmapped" if line.startswith("copy refused no buffer mapping role out place uav-") else "refused"
        counters[frame][kind] += 1
    by_frame, ready = {}, {}
    for seq, pair in pairs.items():
        frame = pair["frame"]
        by_frame.setdefault(frame, []).append(pair)
        if set(FSR_SLOTS.values()) <= pair.keys():
            ready[seq] = pair
    for seq, slot, source, resource_fmt in textures:
        pair = pairs[seq]
        _, _, _, w, h, fmt, pitch = source
        if slot in FFX:
            if "in" in pair:
                _plane_layout(slot, pair[slot], resource_fmt, pitch, events[seq], pair["in"])
        else:
            shape = ([2224,1248], [222,299], 1379,699) if slot=="in" else ([3840,2160], [384,518], 2381,1210)
            require((pair[slot]["texture"], pair[slot]["origin"], w, h) == shape and resource_fmt == fmt
                    and fmt in (9,10,24,26,28,29,67,87,90,91) and pitch >= w*(8 if fmt in (9,10) else 4),
                    f"自动采样颜色范围或格式异常 seq={seq}")
    complete = {p["recorded"] for p in ready.values()}
    adjacent = [seq for seq,p in ready.items() if seq+1 in ready
                and ready[seq+1]["frame"] == p["frame"]+1 and ready[seq+1]["recorded"] == p["recorded"]+1]
    common = [p for p in ready.values() if all(counters[p["frame"]][k] for k in TREE.values())]
    table = []
    for frame in sorted(planned | by_frame.keys() | {k for k,v in counters.items() if v}):
        c = counters[frame]
        for p in by_frame.get(frame, [{}]):
            row = dict(frame=frame, planned=int(frame in planned), indexed=int(frame in seen),
                       recorded=p.get("recorded"), seq=p.get("seq"), local=p.get("local"))
            row.update({k:int(k in p) for k in FSR_SLOTS.values()})
            row.update({k:c[k] for k in (*STAGES.values(), "draws","lost","refused","unmapped")})
            table.append(row)
    chosen = set(preview_seqs)
    if output is not None:
        if not chosen and adjacent:
            chosen = {adjacent[0], adjacent[0]+1}
        require(chosen <= ready.keys(), "所选 FSR 序号缺少完整四平面")
        for seq, slot, source, resource_fmt in textures:
            if seq in chosen:
                _decode(pairs[seq], slot, events[seq], source, resource_fmt, output)
    totals = sum(counters.values(), Counter())
    return dict(first=first, last=last, planned=len(planned), frames=len(ready), adjacent=len(adjacent),
                common=len(common), missing=len(planned-complete), unplanned=len(complete-planned),
                gaps=last-first+1-len(seen), lost=len(lost), extra=extra, unmapped=totals["unmapped"],
                refused=totals["refused"], tail=max(events,default=0)-max(ready,default=0),
                previews=sorted(chosen), table=table)
