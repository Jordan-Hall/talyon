import json, sqlite3, collections, datetime as dt, statistics as stx
D="data/review/loss-2026-11-11/"
pos=json.load(open(D+"positions.json")); orders=json.load(open(D+"orders.json"))
bars=sqlite3.connect("data/review/live-2026-11-11/snap-bars.db")
def series(sym,tf):
    return [r for r in bars.execute("select time,open,high,low,close from bars where symbol=? and tf=? order by time",(sym,tf))]
M1={s:series(s,"M1") for s in ("XAUUSD","BTCUSD")}; M15={s:series(s,"M15") for s in ("XAUUSD","BTCUSD")}
D1={s:series(s,"D1") for s in ("XAUUSD","BTCUSD")}
import bisect
def atr(sym,t,n=14):
    b=M15[sym]; i=bisect.bisect_left([x[0] for x in b],t)
    w=b[max(0,i-n-1):i]
    trs=[max(w[k][2]-w[k][3],abs(w[k][2]-w[k-1][4]),abs(w[k][3]-w[k-1][4])) for k in range(1,len(w))]
    return sum(trs)/len(trs) if trs else None
ordby=collections.defaultdict(list)
for o in orders: ordby[o["position_id"]].append(o)
# D1 bars are broker-time days; prior day/week/month H/L/M
def levels(sym,t):
    d=[x for x in D1[sym] if x[0] + 86400 <= t]  # completed broker days
    if not d: return {}
    pdh,pdl=d[-1][2],d[-1][3]
    def agg(key):
        groups=collections.OrderedDict()
        for x in D1[sym]:
            k=key(dt.datetime.utcfromtimestamp(x[0]+3*3600))
            groups.setdefault(k,[]).append(x)
        cur=key(dt.datetime.utcfromtimestamp(t+3*3600)); ks=[k for k in groups if k<cur]
        if not ks: return None
        g=groups[ks[-1]]; return max(x[2] for x in g),min(x[3] for x in g)
    out={"PDH":pdh,"PDL":pdl,"PDM":(pdh+pdl)/2}
    w=agg(lambda d:d.isocalendar()[:2]); m=agg(lambda d:(d.year,d.month))
    if w: out.update(PWH=w[0],PWL=w[1],PWM=sum(w)/2)
    if m: out.update(PMH=m[0],PML=m[1],PMM=sum(m)/2)
    return out
res=[]
for p in pos:
    if p["reason"]=="open" or p["sym"] not in M1: continue
    os_=sorted(ordby.get(p["pos"],[]),key=lambda o:o["time_setup_msc"])
    if not os_: continue
    o=os_[0]; sl=o["sl"]; tp=o["tp"]
    t0=int(dt.datetime.strptime("2026-"+p["t"],"%Y-%m-%d %H:%M").replace(tzinfo=dt.timezone.utc).timestamp()) - 3*3600  # deal times are broker time (UTC+3)
    entry=p["open"]; sgn=1 if p["side"]=="buy" else -1
    risk=abs(entry-sl) if sl else None
    t1=t0+(p["mins"] or 0)*60
    b=M1[p["sym"]]; ts=[x[0] for x in b]
    i0=bisect.bisect_left(ts,t0); i1=bisect.bisect_right(ts,t1); i2=bisect.bisect_right(ts,t1+4*3600)
    if i0>=len(b) or b[i0][0]-t0>600: continue
    inn=b[i0:max(i1,i0+1)]; after=b[i1:i2]
    mfe=max((x[2]-entry)*sgn if sgn>0 else (entry-x[3]) for x in inn)
    mae=max((entry-x[3]) if sgn>0 else (x[2]-entry) for x in inn)
    post=max(((x[2]-entry) if sgn>0 else (entry-x[3])) for x in after) if after else None
    a=atr(p["sym"],t0)
    lv=levels(p["sym"],t0); block=None
    if tp and lv:
        between=[(k,v) for k,v in lv.items() if min(entry,tp)<v<max(entry,tp)]
        if between: block=min(between,key=lambda kv:abs(kv[1]-entry))
    near_stop=None
    if sl and lv:
        bb=[(k,v) for k,v in lv.items() if min(entry,sl)<v<max(entry,sl)]
        if bb: near_stop=bb
    res.append(dict(p, sl=sl, tp=tp, risk=risk, atr=a, stop_atr=(risk/a if risk and a else None), tp_r=(abs(tp-entry)/risk if tp and risk else None),
        mfe=mfe, mae=mae, mfe_r=(mfe/risk if risk else None), post4h_r=(post/risk if post is not None and risk else None),
        r=(sgn*((p["close"] or entry)-entry)/risk if risk else None), level_before_tp=block, level_inside_stop=near_stop))
json.dump(res,open(D+"analysed.json","w"),indent=0,default=str)
def show(src):
    rs=[r for r in res if r["src"]==src]
    if not rs: return
    print(f"\n### {src}  n={len(rs)}  net={sum(r['net'] for r in rs):.0f}")
    f=lambda k:[r[k] for r in rs if r[k] is not None]
    print(" stop/ATR median %.2f  tpR median %.2f" % (stx.median(f("stop_atr") or [0]), stx.median(f("tp_r") or [0])))
    print(" exits:",collections.Counter(r["reason"] for r in rs))
    losers=[r for r in rs if (r["r"] or 0)<0]; winners=[r for r in rs if (r["r"] or 0)>0]
    if losers: print(" losers: n=%d  median MFE before stop = %.2fR, share that reached +1R first = %.0f%%, median post-exit 4h best = %.2fR" % (len(losers), stx.median([r["mfe_r"] or 0 for r in losers]), 100*sum((r["mfe_r"] or 0)>=1 for r in losers)/len(losers), stx.median([r["post4h_r"] or 0 for r in losers])))
    if winners: print(" winners: n=%d  median R %.2f  median MFE %.2fR (left on table %.2fR)" % (len(winners), stx.median([r['r'] for r in winners]), stx.median([r['mfe_r'] or 0 for r in winners]), stx.median([(r['mfe_r'] or 0)-(r['r'] or 0) for r in winners])))
    print(" trades with a D/W/M level between entry and TP: %d/%d" % (sum(1 for r in rs if r["level_before_tp"]), len(rs)))
for s in ["st:s3f0fe0eedd0c","st:s5b89b9f90449","st:gold_breakout_h1","st:h1_breakout","st:s48d8d759e196"]: show(s)
print("\nTOP STRATEGY LOSERS DETAIL")
for r in sorted([r for r in res if r["src"].startswith("st:")],key=lambda r:r["net"])[:10]:
    print(r["t"],r["src"][3:9],r["side"],r["vol"],"entry",r["open"],"sl",r["sl"],"tp",r["tp"],"stopATR %.2f tpR %.2f MFE %.2fR MAE %.2fR post4h %.2fR"%(r["stop_atr"] or 0,r["tp_r"] or 0,r["mfe_r"] or 0,(r["mae"]/r["risk"]) if r["risk"] else 0,r["post4h_r"] or 0),"lvl->tp",r["level_before_tp"],"net",r["net"])
