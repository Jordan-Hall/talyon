import json, sqlite3, bisect, collections
D="data/review/loss-2026-11-11/"
res=json.load(open(D+"analysed.json"))
bars=sqlite3.connect("data/review/live-2026-11-11/snap-bars.db")
M1={s:[r for r in bars.execute("select time,open,high,low,close from bars where symbol=? and tf='M1' order by time",(s,))] for s in ("XAUUSD","BTCUSD")}
TS={s:[x[0] for x in M1[s]] for s in M1}
import datetime as dt
def sim(r, tp_cap_level=False, be_at=None, partial_at=None, trail_atr=None, max_bars=60*24):
    sym=r["sym"]; e=r["open"]; sl=r["sl"]; tp=r["tp"]; risk=r["risk"]; a=r["atr"]
    if not (sl and tp and risk): return None
    sgn=1 if r["side"]=="buy" else -1
    t0=int(dt.datetime.strptime("2026-"+r["t"],"%Y-%m-%d %H:%M").replace(tzinfo=dt.timezone.utc).timestamp())-3*3600
    if tp_cap_level and r["level_before_tp"]:
        lv=r["level_before_tp"][1]
        if abs(lv-e)/risk>=0.5: tp=lv - sgn*0.1*a
    i=bisect.bisect_left(TS[sym],t0); bs=M1[sym][i:i+max_bars]
    stop=sl; open_frac=1.0; booked=0.0; best=0.0
    for (_,o,h,l,c) in bs:
        fav=(h-e) if sgn>0 else (e-l); adv_px=l if sgn>0 else h
        # stop first (conservative)
        if (sgn>0 and l<=stop) or (sgn<0 and h>=stop):
            return booked+open_frac*sgn*(stop-e)/risk
        if (sgn>0 and h>=tp) or (sgn<0 and l<=tp):
            return booked+open_frac*sgn*(tp-e)/risk
        best=max(best,fav/risk)
        if partial_at and open_frac==1.0 and best>=partial_at:
            booked+=0.5*partial_at; open_frac=0.5
        if be_at and best>=be_at:
            stop = max(stop,e+0.05*risk) if sgn>0 else min(stop,e-0.05*risk)
        if trail_atr and best>=1.0:
            px=(h - trail_atr*a) if sgn>0 else (l + trail_atr*a)
            stop = max(stop,px) if sgn>0 else min(stop,px)
    c=bs[-1][4] if bs else e
    return booked+open_frac*sgn*(c-e)/risk
variants={"baseline (sim of actual SL/TP)":{}, "TP at first D/W/M level (>=0.5R)":dict(tp_cap_level=True),
 "BE at +0.8R":dict(be_at=0.8),"partial 50% at +1R, BE":dict(partial_at=1.0,be_at=1.0),
 "level TP + BE 0.8R":dict(tp_cap_level=True,be_at=0.8),"partial 1R + trail 1ATR":dict(partial_at=1.0,be_at=1.0,trail_atr=1.0)}
for src in ["st:s3f0fe0eedd0c","st:s5b89b9f90449","st:gold_breakout_h1","st:h1_breakout","st:s48d8d759e196"]:
    rs=[r for r in res if r["src"]==src]
    print(f"\n{src} (n={len(rs)}) actual realised R sum = {sum(r['r'] or 0 for r in rs):.1f}")
    halves=(rs[:len(rs)//2], rs[len(rs)//2:])
    for name,kw in variants.items():
        out=[sim(r,**kw) for r in rs]; out=[x for x in out if x is not None]
        h=[sum(x for x in (sim(r,**kw) for r in hh) if x is not None) for hh in halves]
        wins=sum(1 for x in out if x>0)
        print(f"  {name:34} sumR {sum(out):7.1f}  win% {100*wins/max(1,len(out)):4.0f}  first half {h[0]:6.1f}  second half {h[1]:6.1f}")
