"""Offline decoding of single-argument ExecuteIndirect snapshots."""
import re
from struct import Struct

from slot import require


_WHAT = re.compile(
    r"kind=(0|1|10) max=([0-9]{1,10}) stride=([0-9]{1,10}) "
    r"at=(0x[0-9a-fA-F]{1,16}) counted=([01])"
)
_LAYOUT = {
    0: (Struct("<4I"), ("vertex_count_per_instance", "instance_count", "start_vertex", "start_instance")),
    1: (Struct("<3IiI"), ("index_count_per_instance", "instance_count", "start_index",
                          "base_vertex", "start_instance")),
    10: (Struct("<3I"), ("groups_x", "groups_y", "groups_z")),
}
_META = ("frame", "execution", "program", "submission", "list", "pos", "in_submission", "host")


def _uint(row, key, bits=64, minimum=0):
    n = row.get(key)
    require(type(n) is int and minimum <= n < 1 << bits, f"无效的 {key}")
    return n


def _check(row):
    require(isinstance(row, dict) and isinstance(row.get("program"), str), "缺少执行记录或程序标识")
    for key in ("frame", "execution", "submission", "list"):
        _uint(row, key)
    for key in ("pos", "in_submission"):
        _uint(row, key, 32)
    _uint(row, "host", minimum=1)


def _order(row):
    # passrec orders command lists by submission position, never by list ID.
    return row["submission"], row["in_submission"], row["pos"]


def _arguments(draw):
    require(re.fullmatch(r"[0-9a-fA-F]{16}", draw["program"]), "错误的绘制程序哈希")
    what = draw.get("what")
    match = isinstance(what, str) and _WHAT.fullmatch(what)
    require(match, "错误的 ExecuteIndirect 描述")
    kind, limit, stride, address, counted = match.groups()
    kind, limit, stride = int(kind), int(limit), int(stride)
    address, counted = int(address, 16), counted == "1"
    layout, fields = _LAYOUT[kind]
    require(stride >= layout.size and stride%4 == 0 and 0 < limit < 1 << 32, "错误的间接命令步长或上限")
    require(address and address % 4 == 0 and address + limit*stride <= 1 << 64, "错误的间接参数地址")
    raw, counter = draw.get("args"), draw.get("count")
    require(type(raw) is bytes and 0 < len(raw) <= min(4096, limit*stride), "错误的参数前缀")
    if counted:
        require(type(counter) is bytes and len(counter) == 4, "计数缓冲区必须为四字节")
        counter = int.from_bytes(counter, "little")
    else:
        require(counter is None, "意外的计数缓冲区")
    effective = min(limit, counter) if counted else limit
    decoded = min(effective, len(raw)//stride)
    commands = [dict(zip(fields, layout.unpack_from(raw, i*stride), strict=True))
                for i in range(decoded)]
    result = {key: draw[key] for key in _META}
    result.update(kind=kind, max=limit, stride=stride, address=address, counted=counted,
                  count=counter, effective=effective, captured_bytes=len(raw), decoded=decoded,
                  truncated=decoded < effective, commands=commands)
    return result


def decode(draws, samples):
    """Return JSON-ready rows in draw order. Only complete active records are decoded.

    Candidates are earlier UAV views covering the first active argument byte.
    covered_bytes measures contiguous coverage of active arguments from that byte.
    Even full coverage does not establish that the shader wrote those arguments.
    """
    require(isinstance(draws, (list, tuple)) and isinstance(samples, (list, tuple)), "需要绘制和 UAV 列表")
    by_host, seen = {}, set()
    for sample in samples:
        _check(sample)
        require(sample["program"] in ("tree", "imposter", "pack", "meshlets"), "未知 UAV 程序")
        address = _uint(sample, "address", minimum=1)
        size = _uint(sample, "bytes", minimum=1)
        require(size <= 4096 and address + size <= 1 << 64, "错误的 UAV 采样范围")
        slot = sample.get("slot")
        require((type(slot) is int and 0 <= slot < 1 << 32) or
                (isinstance(slot, str) and re.fullmatch(r"uav-[A-Za-z0-9_]+(?:-[0-9]+)*", slot)),
                "无效的 UAV 槽位")
        key = sample["frame"], sample["execution"], slot
        require(key not in seen, "重复 UAV 样本")
        seen.add(key)
        by_host.setdefault((sample["frame"], sample["host"]), []).append(sample)
    for group in by_host.values():
        group.sort(key=_order)

    results, executions = [], set()
    for draw in draws:
        _check(draw)
        key = draw["frame"], draw["execution"]
        require(key not in executions, "重复绘制记录")
        executions.add(key)
        row = _arguments(draw)
        row["candidates"] = []
        active_bytes = row["effective"] * row["stride"]
        for sample in by_host.get((row["frame"], row["host"]), ()):
            if _order(sample) >= _order(row) or not active_bytes:
                break
            if sample["in_submission"] == row["in_submission"] and sample["submission"] == row["submission"]:
                if sample["list"] != row["list"]:
                    continue
            offset = row["address"] - sample["address"]
            if 0 <= offset < sample["bytes"]:
                candidate = {k: sample[k] for k in (*_META, "slot", "address", "bytes")}
                candidate.update(offset=offset, covered_bytes=min(active_bytes, sample["bytes"] - offset))
                row["candidates"].append(candidate)
        results.append(row)
    return results
