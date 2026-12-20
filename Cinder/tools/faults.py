"""Pure, session-local failure classification. Never infer a successful exit."""
import re

ANSI = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]")
FAIL = re.compile(r"host GPU (?:device removed|failure)|device removal:|device removed:|"
                  r"DXGI_ERROR_DEVICE_(?:REMOVED|HUNG|RESET)|0x887a000[567]\b|"
                  r"DXGI_ERROR_DRIVER_INTERNAL_ERROR|0x887a0020\b", re.I)
STOP = re.compile(r"a list stopped at command (\d+) of (\d+) \(op (\d+)\)")
COLD = "safe entry: cold hold drained before input"
DRAIN = "safe entry: preload drain timed out"


def clean(lines):
    return [ANSI.sub("", s.rstrip("\r\n")).lstrip("\ufeff") for s in lines]


def dred_tasks(part, done, count):
    """Keep the stopping op separate from nearby work, even at a barrier."""
    stop = re.search(r"; DRED stop=(\w+) window=(\d+)\.\.(\d+)", part)
    if not stop or not (0 <= int(stop[2]) <= done < int(stop[3]) <= count):
        return None
    submission = re.search(r"; last submission (\d+)", part)
    match = "matched indexed list" in part or "matched supplied list" in part
    aligned = match and "notes unavailable" not in part and "marker count mismatch" not in part
    tasks = []
    if aligned:
        for index,op,note in re.findall(r"; command (\d+) \(op (\d+)\): ([^;]+)", part):
            index = int(index)
            if not 0 <= index < count or abs(index-done)>6 or note.strip()=="no marker":
                continue
            tasks.append(dict(command=index, op=int(op), marker=note.strip(),
                              position="before" if index<done else "at" if index==done else "after"))
    return dict(stop=stop[1], window=[int(stop[2]),int(stop[3])],
                last_submission=int(submission[1]) if submission else None,
                aligned=aligned, tasks=tasks)


def classify(lines, exit_code=None):
    lines = clean(lines)
    hits, stopped, holds, timeouts, menu = [], None, [], [], []
    api = reason = adapter = driver = cold_driver_us = None
    entered = False
    for i, line in enumerate(lines, 1):
        if line.startswith("gpu "):
            g = re.search(r"^gpu\s+(.+?) \(vendor .*?\), driver ([^,]+)", line)
            if g:
                adapter, driver = g.groups()
        if "in_world=true" in line:
            entered = True
        if COLD in line:
            holds.append(i)
            duration = re.search(r"\bdriver_us=(\d+)\b",line)
            cold_driver_us = int(duration[1]) if duration else None
        if DRAIN in line:
            timeouts.append(i)
        if "safe entry: menu driver calls" in line and "complete=true" in line:
            menu.append(dict(line=i, **{k:int(v) for k,v in re.findall(
                r"\b(wall_ms|cached_ms|uncached_ms|slow|peak_ms|calls)=(\d+)", line)}))
        if FAIL.search(line):
            hits.append(i)
            front, sep, rest = line.lower().partition("device removed:")
            if sep and not reason:
                hr = re.search(r"0x[0-9a-f]{8}\b", rest.split(";")[0])
                if hr:
                    reason = "0x"+hr[0][2:].upper()
            hr = re.search(r"0x887a000[567]\b", front)
            if hr and (not api or sep):
                api = "0x"+hr[0][2:].upper()
        if stopped is None:
            m = STOP.search(line)
            crumbs = re.search(r"breadcrumbs \(done/count, list\) \[(.*?)\]", line)
            pair = next(((int(a),int(b)) for a,b in re.findall(r'"(\d+)/(\d+) ', crumbs[1])
                         if int(a)<int(b)), None) if crumbs else None
            if m or pair:
                done,count = pair or (int(m[1]),int(m[2]))
                if m and (int(m[1]),int(m[2])) != (done,count):
                    m = None
                part = line[m.end():].split("a list stopped")[0] if m else ""
                marker = re.search(rf"; command {done} \(op \d+\): ([^;]+)", part)
                stopped = dict(line=i,done=done,count=count,op=int(m[3]) if m else None,
                               list_match=("unavailable" if "flight lookup unavailable" in part else
                                           "yes" if any(label in part for label in ("matched in-flight list",
                                               "matched supplied list","matched indexed list"))
                                           else "no" if "no matching in-flight list" in part else None),
                               notes_busy="notes unavailable" in part,
                               marker=("absent" if marker[1].strip()=="no marker" else "present") if marker else None)
                # Existing archived classifications are checked for exact equality.
                # Extend only records from the new DRED reporter.
                detail = dred_tasks(part, done, count)
                if detail:
                    stopped["dred"] = detail
    code_hr = (exit_code & 0xffffffff) if exit_code is not None else None
    fault = bool(hits or stopped or code_hr in (0x887A0005,0x887A0006,0x887A0007,0x887A0020))
    if fault:
        status = "gpu_failure"
    elif exit_code is None:
        status = "unknown_exit"
    elif exit_code == 74 or timeouts:
        status = "drain_timeout"
    elif exit_code == 73 and len(holds)==1 and not entered:
        status = "cold_drained"
    elif exit_code != 0 or holds:
        status = "abnormal_exit"
    else:
        status = "exited_zero"
    return dict(status=status, exit=exit_code, gpu_failure=fault, gpu_lines=hits,
                api=api, reason=reason, first_unfinished=stopped, entered=entered,
                drained_lines=holds, cold_driver_us=cold_driver_us, timeout_lines=timeouts, menu=menu, adapter=adapter, driver=driver)


def historical(lines):
    lines = clean(lines)
    tails = [(i,s) for i,s in enumerate(lines,1) if s.startswith("launcher session:")]
    end = re.search(r" exit=(-?\d+)$", tails[0][1]) if len(tails)==1 and tails[0][0]==len(lines) else None
    return dict(classify(lines, int(end[1]) if end else None), tail_lines=[i for i,_ in tails],
                complete_tail=bool(end), accepted=False)
