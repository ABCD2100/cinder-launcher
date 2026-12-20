"""P02 observation decoder and offline-only bounded scheduler. Never writes the cache."""
from collections import Counter, defaultdict
import heapq
import re
from slot import require

MIB = 1 << 20
GIB = 1 << 30
EVENTS = {"register","ask","queue","build","finish","wait","drop","list","pressure","checkpoint"}
OUTCOMES = {"publish","failed","release","retry","bad","left_out","already","crash","conflict"}
HEADER = "NEXT_PSO v=1 "
KEY = re.compile("[0-9a-f]{32}")
NUM = re.compile(r"[0-9]{1,20}")


def uint(v):
    require(isinstance(v,str) and NUM.fullmatch(v) and int(v)<2**64,"PSO 计数非法")
    return int(v)


def union(spans):
    total = right = 0
    for a,b in sorted(spans):
        require(0<=a<=b,"等待区间逆序")
        total += max(0,b-max(a,right))
        right = max(b,right)
    return total


def parse(lines,pid):
    seq = 0
    for i,line in enumerate(lines,1):
        if "NEXT_PSO " not in line:
            continue
        require(line.count(HEADER)==1,f"PSO 版本或换行错误 L{i}")
        pairs = line.split(HEADER)[1].split()
        require(all(x.count("=")==1 for x in pairs),f"PSO 字段截断 L{i}")
        r = dict(x.split("=",1) for x in pairs)
        seq += 1
        require(len(r)==len(pairs) and uint(r.get("pid"))==pid and uint(r.get("seq"))==seq,f"PSO PID 或序号错误 L{i}")
        e = r["event"]
        require(e in EVENTS,"未知 PSO 事件")
        ints = {"us","tid","frame"}
        if e not in ("list","pressure","checkpoint"):
            require(KEY.fullmatch(r["pso"]),f"PSO 键非法 L{i}")
            ints.add("gen")
        if e in ("register","ask"):
            for k in "quad compute described listed warmed world_load low asked in_world holding".split():
                require(r.get(k) in ("0","1"),f"缺失状态 {k} L{i}")
            require(r["drawn"] in ("0","1","na") and r["ready"] in ("live","pending","failed"),"历史或就绪状态非法")
            require((r["quad"]=="0" and r["base"]=="na") or (r["quad"]=="1" and KEY.fullmatch(r["base"])),"变体来源不明")
            if e=="register":
                require(r["source"] in ("title","quad_title","listed","quad_listed","quad_guess","quad_draw"),"登记来源未知")
            ints.add("queue_state")
        elif e=="queue":
            require(r["priority"] in ("warm","request","inline"),"无效队列")
            ints.add("depth")
        elif e=="build":
            ints.add("worker")
        elif e=="finish":
            require(r["result"] in OUTCOMES and r["skip"] in ("na","disk","none","manifest"),"未知构建或跳过原因")
            if r["host_calls"]!="na":
                ints.update(("host_calls","host_us"))
        elif e=="wait":
            require(r["mode"] in ("quad","full","frame","budget") and r["budget_miss"] in ("0","1"),"未知等待路径")
            ints.update(("start_us","issued_us","returned_us","part","parts"))
        elif e=="drop":
            require(r["kind"] in ("direct","indirect"),"未知丢弃路径")
        elif e=="checkpoint":
            ints.update("registers asks lost events attempts backlog host_ms writer_us payload_b history_keys".split())
        elif e=="pressure":
            for k in "used_b limit_b peak_b private_b private_peak_b avail_b".split():
                if r[k]!="na":
                    ints.add(k)
        elif e=="list":
            ints.update(("bases","quads"))
            if r["status"]=="ok":
                ints.add("without_shader")
        for k in ints:
            r[k]=uint(r.get(k))
        r["line"]=i
        yield r


def compact(r,fields):
    return {k:r[k] for k in fields.split()}


def analyze(lines,pid,slow=None):
    # Bound long-log memory by storing key summaries and generation tuples,
    # not the entire text again for each record. Honor producer stamps even
    # when the queue event was emitted after a worker started.
    seen=Counter()
    registered=Counter()
    keys={}
    visits={}
    waits=[]
    parts={}
    drops=[]
    pressure=[]
    checks=[]
    catalog=None
    for r in parse(lines,pid):
        e=r["event"]
        if e=="checkpoint":
            require((r["registers"],r["asks"],r["events"])==(seen["register"],seen["ask"],sum(seen.values())),
                    f"PSO 检查点不守恒 L{r['line']}")
            require(r["status"]=="running" and not r["lost"],"观测丢失、超限或写线程失败")
            require(r["attempts"]>=r["events"] and r["backlog"]==r["attempts"]-r["events"],"PSO 积压不符")
            checks.append(r)
            continue
        if e=="pressure":
            pressure.append(r)
            continue
        seen[e]+=1
        if e=="list":
            require(catalog is None and r["status"]=="ok","清单缺失、不完整或重复")
            catalog=r
            continue
        k,g=r["pso"],r["gen"]
        if k not in keys:
            keys[k]=dict(source=None,registered=0,first_us=None,ask=None,title=None,drawn="na",
                         listed=False,quad=False,base=None,compute=False,described=False,
                         waited_us=0,drops=0,builds=0,host_us=0,skip=None,ready=None)
        item=keys[k]
        if e in ("register","ask"):
            item.update(quad=r["quad"]=="1",base=None if r["base"]=="na" else r["base"],
                        compute=r["compute"]=="1",described=r["described"]=="1",drawn=r["drawn"])
            if e=="register":
                src=r["source"]
                registered[src]+=1
                item["registered"]+=1
                if src in ("listed","quad_listed"):
                    item["listed"]=True
                if item["first_us"] is None or r["us"]<item["first_us"]:
                    item.update(first_us=r["us"],source=src,ready=r["ready"])
                if src in ("title","quad_title","quad_draw") and (item["title"] is None or r["us"]<item["title"]["us"]):
                    item["title"]=compact(r,"line us frame ready asked listed warmed world_load low holding in_world queue_state")
            else:
                require(item["ask"] is None,"重复首问")
                item["ask"]=compact(r,"line us frame tid gen ready listed warmed world_load")
        elif e in ("queue","build","finish"):
            require(g>0,"无代次的构建事件")
            rec = visits.setdefault((k,g),{})
            require(e not in rec,"同一代次有重复构建步骤")
            if e=="queue":
                rec[e]=compact(r,"line us tid priority depth")
            if e=="build":
                rec[e]=compact(r,"line us tid worker")
                item["builds"]+=1
            if e=="finish":
                rec[e]=compact(r,"line us tid result skip host_calls host_us keep_drawn low keep")
                if r["host_us"]!="na":
                    item["host_us"]+=r["host_us"]
                if r["skip"] in ("disk","manifest"):
                    item["skip"]=r["skip"]
        elif e=="wait":
            require(r["issued_us"]<=r["start_us"]<=r["us"]<=r["returned_us"] and
                    1<=r["part"]<=r["parts"]<=2,"等待分段错误")
            if r["parts"]==2:
                ident=(k,g,r["tid"],r["issued_us"],r["returned_us"])
                if r["part"]==1:
                    require(ident not in parts,"等待段重复")
                    parts[ident]=r["us"]
                else:
                    require(parts.pop(ident,None) is not None,"等待段丢失")
            waits.append(compact(r,"pso gen tid frame start_us us line mode ready budget_miss here"))
        elif e=="drop":
            item["drops"]+=1
            drops.append(compact(r,"pso gen tid frame line us kind ready"))
    require(catalog and checks and pressure and seen["register"],"没有可复核的登记分母或压力记录")
    require(not parts,"等待分段缺尾")
    require((registered["listed"],registered["quad_listed"]+registered["quad_guess"])==
            (catalog["bases"],catalog["quads"]),"清单与登记数不符")
    final=checks[-1]
    gaps=[]
    if final["history"]!="ok":
        gaps.append("自然历史不完整")
    if final["backlog"] or final["events"]!=sum(seen.values()):
        gaps.append("末尾事件未被检查点覆盖")
    incomplete=[]
    details=[]
    outcomes=Counter()
    sources=Counter()
    first_queue_by_priority=Counter()
    lifecycle=Counter()
    by_key_visits=defaultdict(dict)
    # Keep the generation details that have actual gameplay relevance.
    for (k,g),v in visits.items():
        if v.keys()!={"queue","build","finish"}:
            incomplete.append([k,g])
            continue
        q,b,f=v["queue"],v["build"],v["finish"]
        require(q["us"]<=b["us"]<=f["us"],"PSO 构建代次逆序")
        outcomes[f["result"]]+=1
        sources[f["skip"]]+=1
        if f["skip"]=="disk":
            lifecycle["disk_skip"]+=1
        elif f["skip"]=="manifest":
            lifecycle["manifest_skip"]+=1
        if g==1:
            lifecycle["first_queue"]+=1
            first_queue_by_priority[q["priority"]]+=1
        else:
            lifecycle["requeued_generations"]+=1
        hc=f["host_calls"]
        if hc!="na" and hc>0:
            lifecycle["driver_call_generations"]+=1
            lifecycle["driver_calls_total"]+=hc
            lifecycle["driver_us_total"]+=f["host_us"]
        res=f["result"]
        if res=="release":
            lifecycle["released"]+=1
            if hc==0:
                lifecycle["released_without_driver"]+=1
            elif hc!="na" and hc>0:
                lifecycle["released_after_driver"]+=1
        elif res=="publish":
            lifecycle["published"]+=1
        elif res=="retry":
            lifecycle["retried"]+=1
        elif res in ("failed","bad","crash","conflict"):
            lifecycle["failed"]+=1
        else:
            lifecycle["other_outcomes"]+=1
        rec=dict(pso=k,generation=g,queue_us=b["us"]-q["us"],build_us=f["us"]-b["us"],**v)
        by_key_visits[k][g]=rec
        if keys[k]["title"] or keys[k]["ask"] or keys[k]["drops"] or res not in ("release","publish"):
            details.append(rec)
    if incomplete:
        gaps.append("部分代次未闭合")
    all_gens_by_key=defaultdict(list)
    for k,g in visits:
        all_gens_by_key[k].append(g)
    cross_gen_reused=0
    for k,gens in all_gens_by_key.items():
        closed=by_key_visits.get(k,{})
        max_g=max(gens)
        if any(closed[g]["finish"]["result"] in ("release","retry") and g<max_g for g in closed):
            cross_gen_reused+=1
    lifecycle["cross_gen_reused"]=cross_gen_reused
    lifecycle_out={
        "disk_skip":lifecycle["disk_skip"],
        "manifest_skip":lifecycle["manifest_skip"],
        "released":lifecycle["released"],
        "released_without_driver":lifecycle["released_without_driver"],
        "released_after_driver":lifecycle["released_after_driver"],
        "first_queue":lifecycle["first_queue"],
        "first_queue_by_priority":dict(first_queue_by_priority),
        "requeued_generations":lifecycle["requeued_generations"],
        "driver_call_generations":lifecycle["driver_call_generations"],
        "driver_calls_total":lifecycle["driver_calls_total"],
        "driver_us_total":lifecycle["driver_us_total"],
        "published":lifecycle["published"],
        "failed":lifecycle["failed"],
        "retried":lifecycle["retried"],
        "other_outcomes":lifecycle["other_outcomes"],
        "cross_gen_reused":cross_gen_reused,
    }
    by_key=defaultdict(list)
    for w in waits:
        if w["mode"]!="quad":
            by_key[w["pso"]].append((w["start_us"],w["us"]))
    counts=Counter()
    candidates=[]
    retained={}
    for k,item in keys.items():
        t,a=item["title"],item["ask"]
        item["waited_us"]=union(by_key.get(k,[]))
        item["lead_us"]=(a["us"]-t["us"]) if a and t and a["us"]>=t["us"] else None
        kind=("quad" if item["quad"] else "compute" if item["compute"] else
              "no_description" if not item["described"] else "history" if item["drawn"]=="1" else
              "new" if not item["listed"] else "listed")
        counts[kind]+=1
        if t:
            counts["title"]+=1
            counts["title_"+t["ready"]]+=1
        if a:
            counts["ask_"+a["ready"]]+=1
        if t and kind=="listed" and t["listed"]=="1" and t["warmed"]=="1" and t["ready"]=="pending" and (
                t["world_load"]==t["asked"]=="0" and t["queue_state"]==0 and item["drawn"]=="0"):
            candidates.append(k)
            counts["eligible_used" if a else "eligible_unseen"]+=1
            if a and a["ready"]=="live":
                counts["eligible_naturally_live"]+=1
        if t or a or item["drops"]:
            retained[k]=item
    cached_slow_from_events=set()
    if slow:
        for e in slow["events"]:
            key=e["pso"]
            if key and e.get("cached_driver_ms") and e["cached_driver_ms"]>0:
                cached_slow_from_events.add(key)
            if not key or e.get("tid") is None or not e.get("build_line"):
                continue
            # Use only an unambiguous key, maker and elapsed-time match.
            matches=[v for v in details if v["pso"]==key and v["build"]["tid"]==e["tid"] and
                     e.get("build_ms") is not None and v["finish"]["host_us"]!="na" and
                     abs(v["finish"]["host_us"]-e["build_ms"]*1000)<2000]
            if len(matches)==1:
                v=matches[0]
                e["observed_gen"]=v["generation"]
                e["published"]=v["finish"]["result"]=="publish"
                e["rebuilt"]=v["generation"]>1 and any(old.get("finish",{}).get("result")=="release" and
                              old.get("finish",{}).get("host_calls") not in (None,"na",0)
                              for (k,g),old in visits.items() if k==key and g<v["generation"])
                e["drop_lines"]=[d["line"] for d in drops if d["pso"]==key and d["gen"]==v["generation"]]
    incomplete_keys={k for k,_ in incomplete}
    drawn_history_keys=[k for k,item in keys.items()
                        if not item["quad"] and not item["compute"] and item["described"] and item["drawn"]=="1"]
    drawn_history_waited_keys=sorted(k for k in drawn_history_keys if keys[k]["waited_us"]>0)
    cached_but_slow_keys=set(cached_slow_from_events)
    for k,item in keys.items():
        has_backing=(item["skip"] in ("disk","manifest") or item["drawn"]=="1")
        if has_backing and any(v["finish"]["host_us"]!="na" and v["finish"]["host_us"]>=50_000
                               for v in by_key_visits.get(k,{}).values()):
            cached_but_slow_keys.add(k)
    insufficient_lead_keys=[]
    for k,item in keys.items():
        a=item["ask"]
        if not a or item["lead_us"] is None or a["ready"]!="pending":
            continue
        closed=by_key_visits.get(k,{})
        rec=closed.get(a["gen"]) or (closed[max(closed)] if closed else None)
        required_us=(rec["queue_us"]+rec["build_us"]) if rec else item["waited_us"]
        if required_us>0 and item["lead_us"]<required_us:
            insufficient_lead_keys.append(k)
    insufficient_lead_keys.sort()
    unknown_drawn=sum(1 for item in keys.values() if item["drawn"]=="na")
    unknown_lead=sum(1 for item in keys.values() if item["ask"] and item["lead_us"] is None)
    unknown_keys={k for k,item in keys.items()
                  if item["drawn"]=="na" or not item["described"] or (item["ask"] and item["lead_us"] is None) or k in incomplete_keys}
    breakdown={
        "total_registered":len(keys),
        "register_events":sum(registered.values()),
        "drawn_history":len(drawn_history_keys),
        "drawn_history_waited":len(drawn_history_waited_keys),
        "drawn_history_wait_union_us":union(x for k in drawn_history_waited_keys for x in by_key[k]),
        "drawn_history_waited_keys":drawn_history_waited_keys,
        "naturally_ready":sum(1 for item in keys.values() if item["ask"] and item["ask"]["ready"]=="live"),
        "naturally_ready_eligible":counts.get("eligible_naturally_live",0),
        "cached_but_slow":len(cached_but_slow_keys),
        "cached_but_slow_keys":sorted(cached_but_slow_keys),
        "new_keys":counts.get("new",0),
        "eligible_unused":counts.get("eligible_unseen",0),
        "insufficient_lead":len(insufficient_lead_keys),
        "insufficient_lead_keys":insufficient_lead_keys,
        "unknown":len(unknown_keys),
        "unknown_drawn":unknown_drawn,
        "unknown_lead":unknown_lead,
        "no_description":counts.get("no_description",0),
        "incomplete_generations":len(incomplete),
    }
    return dict(live_preparation=False,keys=len(keys),counts=dict(counts),catalog=catalog,
                register_sources=dict(registered),events=dict(seen),pressure=pressure,
                peak_commit_b=max((p["peak_b"] for p in pressure if p["peak_b"]!="na"),default=None),
                peak_private_b=max((p["private_peak_b"] for p in pressure if p["private_peak_b"]!="na"),default=None),
                outcomes=dict(outcomes),skip_paths=dict(sources),lifecycle=lifecycle_out,breakdown=breakdown,
                eligible=candidates,selected_keys=retained,
                builds=details,incomplete=incomplete,waits=waits,drops=drops,checkpoint=final,
                limitations=gaps,wait_union_us=union(x for s in by_key.values() for x in s))


class Replay:
    """Discrete event experiment only. Durations and allocations are explicit scenario inputs."""
    MAX_JOBS = 16
    MAX_RESIDENT = 8
    MAX_BYTES = 64*MIB
    MAX_WORK = 1_000_000
    LIFETIME = 90_000_000
    PHASE = 120_000_000
    MAX_TRIES = 2

    def __init__(self, start):
        self.start = start
        self.now = start
        self.pending = {}
        self.active = None
        self.resident = {}
        self.total = self.spent = self.peak = 0
        self.paused = True
        self.stopped = False
        self.front = set()
        self.retries = Counter()
        self.history = []
        self.used = set()
        self.rejected_over_budget = []

    def memory(self,used,limit,avail,low=False):
        if low or any(type(x) is not int or x<0 for x in (used,limit,avail)):
            self.paused=True
        elif limit-used<4*GIB or avail<2*GIB:
            self.paused=True
        elif limit-used>=6*GIB and avail>=3*GIB:
            self.paused=False
        if self.paused:
            self.resident.clear()
            if self.active:
                self.active["discard"]=True

    def register(self,key,estimate_us,estimate_b,*,risk,described=True,eligible=True,fail=False):
        if not (risk and described and eligible and not self.stopped and key not in self.used):
            return False
        if (self.retries[key]>=self.MAX_TRIES or key in self.pending or key in self.resident
                or key== (self.active or {}).get("key") or len(self.pending)>=self.MAX_JOBS
                or self.total>=self.MAX_JOBS or estimate_us<=0 or estimate_b<=0):
            return False
        over_work=estimate_us>self.MAX_WORK
        over_bytes=estimate_b>self.MAX_BYTES
        if over_work or over_bytes:
            reason=("both_over_budget" if over_work and over_bytes else
                    "work_over_budget" if over_work else "bytes_over_budget")
            self.rejected_over_budget.append(dict(key=key,estimate_us=estimate_us,estimate_b=estimate_b,reason=reason))
            return False
        self.pending[key]=dict(key=key,us=estimate_us,b=estimate_b,fail=fail)
        return True

    def advance(self,at):
        require(at>=self.now,"实验时钟倒退")
        self.now=at
        if at-self.start>=self.PHASE:
            self.stop()
        if self.active and self.active["end"]<=at:
            job,self.active=self.active,None
            key=job["key"]
            if job["fail"]:
                outcome="failure"
            elif self.stopped or job.get("discard") or key in self.used or job["end"]+self.LIFETIME<=at:
                outcome="cancelled"
            else:
                outcome="resident"
                self.resident[key]=job
            self.history.append(dict(job,outcome=outcome))
        self.resident={k:v for k,v in self.resident.items() if v["end"]+self.LIFETIME>at}

    def dispatch(self):
        if (self.stopped or self.active or self.paused or self.front or
                len(self.resident)>=self.MAX_RESIDENT or self.total>=self.MAX_JOBS):
            return False
        held=sum(v["b"] for v in self.resident.values())
        for key,task in self.pending.items():
            if (self.spent+task["us"]<=self.MAX_WORK and held+task["b"]<=self.MAX_BYTES
                    and self.now+task["us"]<=self.start+self.PHASE):
                self.active=dict(task,start=self.now,end=self.now+task["us"])
                self.spent+=task["us"]
                self.total+=1
                self.retries[key]+=1
                self.peak=max(self.peak,held+task["b"])
                del self.pending[key]
                return True
        return False

    def ask(self,key):
        self.used.add(key)
        self.pending.pop(key,None)
        if self.resident.pop(key,None) is not None:
            return "hypothetical_hit"
        self.front.add(key)
        if self.active and self.active["key"]==key:
            self.active["discard"]=True
            return "racing"
        return "foreground"

    def finish_request(self,key):
        self.front.discard(key)

    def cancel(self,key):
        self.pending.pop(key,None)
        self.resident.pop(key,None)
        if self.active and self.active["key"]==key:
            self.active["discard"]=True

    def stop(self):
        self.stopped=True
        self.pending.clear()
        self.resident.clear()
        if self.active:
            self.active["discard"]=True


def scenario(observed,prior):
    """Never select from future first-uses. Prior maps keys to pre-existing cost assumptions."""
    if observed["limitations"]:
        return dict(status="insufficient",limitations=observed["limitations"])
    eligible=set(observed["eligible"])
    requests=observed["selected_keys"]
    # Wait until the phase is positively observed. No speculative work during the hold.
    start=min((t["us"] for i in requests.values() if (t:=i["title"]) and t["in_world"]=="1" and t["holding"]=="0"),default=None)
    if start is None:
        return dict(status="no_confirmed_play_phase")
    sim=Replay(start)
    events=[]
    def put(t,order,kind,key):
        if t>=start:
            heapq.heappush(events,(t,order,kind,key))
    for i,p in enumerate(observed["pressure"]):
        put(p["us"],0,"memory",i)
    matched=sorted(eligible.intersection(prior))
    insufficient_lead_keys=[]
    for key in matched:
        i=requests[key]
        if i["ask"] and i["ask"]["us"]<start:
            continue
        put(max(i["title"]["us"],start),3,"candidate",key)
        if i["ask"]:
            available=i["ask"]["us"]-max(i["title"]["us"],start)
            if available<prior[key][0]:
                insufficient_lead_keys.append(key)
    for key,i in requests.items():
        a=i["ask"]
        if a and a["us"]>=start:
            put(a["us"],1,"ask",key)
            if a["ready"]!="pending":
                put(a["us"],2,"resume",key)
    for b in observed["builds"]:
        if b["finish"]["result"] in ("publish","failed","bad","left_out","crash"):
            put(b["finish"]["us"],2,"resume",b["pso"])
            put(b["finish"]["us"],2,"cancel",b["pso"])
    end=min(start+sim.PHASE,observed["checkpoint"]["us"])
    totals=Counter()
    last_memory=None
    while events and events[0][0]<=end:
        now=events[0][0]
        sim.advance(now)
        while events and events[0][0]==now:
            at,_,kind,key=heapq.heappop(events)
            if kind=="memory":
                p=observed["pressure"][key]
                sim.memory(p["used_b"],p["limit_b"],p["avail_b"],p["low"]!="0")
                last_memory=at
            elif kind=="candidate":
                us,byte=prior[key]
                sim.register(key,us,byte,risk=True)
            elif kind=="ask":
                outcome=sim.ask(key)
                if key in eligible:
                    totals[outcome]+=1
            elif kind=="resume":
                sim.finish_request(key)
            elif kind=="cancel":
                sim.cancel(key)
        if last_memory is None or now-last_memory>1_000_000:
            sim.memory(None,None,None)
        if sim.dispatch():
            put(sim.active["end"],4,"tick","")
    sim.advance(max(start,end))
    sim.stop()
    return dict(status="model_only",start_us=start,stop_us=end,prior_keys=len(prior),
                prior_intersection=len(matched),
                eligible=len(eligible),admitted=sim.total,estimated_work_us=sim.spent,
                peak_estimated_b=sim.peak,asks=dict(totals),history=sim.history,
                rejected_over_budget=sim.rejected_over_budget,
                insufficient_lead=len(insufficient_lead_keys),
                insufficient_lead_keys=insufficient_lead_keys,
                drawn_history_waited=observed.get("breakdown",{}).get("drawn_history_waited",0),
                memory_assumption_note="4 MiB/key is a sensitivity assumption, not measured driver allocation",
                unfinished=sim.active is not None)

