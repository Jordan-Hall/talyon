"""Offline, dependency-free research reports. Never connects to a broker."""
from __future__ import annotations

import html
import math
import random
import statistics
from datetime import datetime, timezone
from pathlib import Path


def quality(ticks):
    """Gaps are observations, not automatically missing data (sessions can close)."""
    gaps = [b.time_ms - a.time_ms for a, b in zip(ticks, ticks[1:])]
    spreads = sorted(t.ask - t.bid for t in ticks)
    return dict(ticks=len(ticks), first_ms=ticks[0].time_ms, last_ms=ticks[-1].time_ms,
                duplicate_timestamps=sum(g == 0 for g in gaps),
                gaps_over_60s=sum(g > 60_000 for g in gaps), largest_gap_ms=max(gaps, default=0),
                median_spread=statistics.median(spreads), p95_spread=spreads[int((len(spreads)-1)*.95)],
                note="Gaps may include closed sessions. Tick coverage requires an independent broker calendar; it is not inferred here.")


def expectancy_interval(fills, seed=1729, samples=1000):
    """Circular block bootstrap of realised net cash; no profitability probability."""
    values = [float(fill["net"]) for fill in fills]
    if len(values) < 20:
        return None
    rng = random.Random(seed)
    block = max(2, round(math.sqrt(len(values))))
    means = []
    for _ in range(samples):
        sample = []
        while len(sample) < len(values):
            start = rng.randrange(len(values))
            sample.extend(values[(start+i) % len(values)] for i in range(block))
        means.append(statistics.mean(sample[:len(values)]))
    means.sort()
    return dict(low=means[int(samples*.025)], high=means[min(samples-1, int(samples*.975))],
                block=block, samples=samples, seed=seed)


def runs(report):
    for costs, capitals in report["results"].items():
        for capital, data in capitals.items():
            if isinstance(data, list):
                for i, result in enumerate(data):
                    yield f"Research · candidate {i+1} · {capital} · costs ×{costs}", result
            else:
                for i, fold in enumerate(data["development"]["folds"]):
                    if fold.get("test") is not None:
                        yield f"Forward fold {i+1} · {capital} · costs ×{costs}", fold["test"]
                holdout = data["holdout"]
                if holdout.get("test") is not None:
                    yield f"Holdout · {capital} · costs ×{costs}", holdout["test"]


def balance_chart(result):
    values = [result["initial_equity"]]
    for fill in result["fills"]:
        values.append(values[-1]+fill["net"])
    lo, hi = min(values), max(values)
    span = hi-lo or max(abs(hi)*.01, 1)
    points = " ".join(f"{20+i/max(len(values)-1,1)*960:.2f},{190-(v-lo)/span*160:.2f}" for i, v in enumerate(values))
    return (f'<svg viewBox="0 0 1000 220" role="img" aria-label="Realised balance by closed trade; floating drawdown is reported separately">'
            '<path d="M20 30H980 M20 110H980 M20 190H980" stroke="#293441" fill="none"/>'
            f'<polyline points="{points}" fill="none" stroke="#dec078" stroke-width="3" vector-effect="non-scaling-stroke"/>'
            f'<text x="20" y="216" fill="#aeb9c6" font-size="13">0 → {len(values)-1} closed trades · realised balance</text></svg>')


def render(report, output: Path):
    esc = lambda value: html.escape(str(value), quote=True)
    sections, options, rows = [], [], []
    for i, (label, result) in enumerate(runs(report)):
        options.append(f'<option value="run-{i}">{esc(label)}</option>')
        pf = result["profit_factor"]
        pf_label = f'{pf:.2f}' if pf is not None else "No realised losses" if result["wins"] else "—"
        net, count = result["net_profit"], result["trades"]
        rows.append(f'<tr><td>{esc(label)}</td><td>{net:,.2f}</td><td>{result["max_drawdown_pct"]:.2f}%</td><td>{count}</td><td>{esc(pf_label)}</td></tr>')
        interval = expectancy_interval(result["fills"])
        uncertainty = (f'95% block-bootstrap interval for mean realised net cash per trade: {interval["low"]:.2f} to {interval["high"]:.2f}. '
                       f'Block length {interval["block"]}; 1,000 resamples; seed 1729. Fixed observed sizes; excludes model-selection uncertainty.'
                       if interval else "Fewer than 20 trades: insufficient evidence for an expectancy interval.")
        fills = "".join(f'<tr><td>{esc(datetime.fromtimestamp(f["exit_ms"]/1000, timezone.utc).isoformat())}</td>'
                        f'<td>{"Buy" if f["side"] == 1 else "Sell"}</td><td>{f["volume"]:g}</td>'
                        f'<td>{f["entry"]:.5f}</td><td>{f["exit"]:.5f}</td><td>{f["net"]:.2f}</td><td>{esc(f["outcome"])}</td></tr>'
                        for f in result["fills"])
        reasons = " · ".join(f'{esc(k.replace("_", " "))}: {v}' for k, v in result["reasons"].items())
        sections.append(f'''<section id="run-{i}" class="run" {'hidden' if i else ''}>
          <div class="section-heading"><h2>{esc(result['symbol'])} <span>{esc(result['currency'])}</span></h2><span>{esc(label)}</span></div>
          <div class="metrics"><div><small>Net return</small><strong class="{'positive' if net >= 0 else 'negative'}">{net:,.2f}</strong></div>
          <div><small>Floating max drawdown</small><strong>{result['max_drawdown_pct']:.2f}%</strong></div>
          <div><small>Final equity</small><strong>{result['final_equity']:,.2f}</strong></div>
          <div><small>Trades / profit factor</small><strong>{count} / {esc(pf_label)}</strong></div></div>
          <div class="chart">{balance_chart(result)}</div>
          <p>{esc(uncertainty)}</p><p>Minimum-lot exceptions: {result['minimum_lot_exceptions']} · Account depleted: {'Yes' if result['ruined'] else 'No'}</p>
          <details><summary>Why entries were taken or skipped</summary><p>{reasons}</p></details>
          <details><summary>Trade ledger ({count})</summary><div class="table-scroll"><table><thead><tr><th>Exit UTC</th><th>Side</th><th>Lots</th><th>Entry</th><th>Exit</th><th>Net cash</th><th>Exit reason</th></tr></thead><tbody>{fills}</tbody></table></div></details>
          <details><summary>Execution assumptions</summary><p>{esc(result['assumptions'])}</p><p>{esc(result['broker_spec'])}</p></details></section>''')
    import json
    output.parent.mkdir(parents=True, exist_ok=True)
    provenance = '<p><strong>Synthetic preview data — not trading performance.</strong></p>' if report.get('synthetic') else ''
    output.write_text('''<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Gold Desk · Research lab</title><style>
:root{color-scheme:dark;font-family:system-ui,sans-serif;background:#0b1016;color:#edf2f7}*{box-sizing:border-box}
body{margin:0}main{max-width:1180px;margin:auto;padding:40px 24px}header{border-bottom:1px solid #293441;padding-bottom:28px}
.eyebrow{color:#dec078;letter-spacing:.18em;font-size:12px;font-weight:700}h1{font-size:clamp(30px,5vw,48px);letter-spacing:-.045em;margin:12px 0}
p,small,.section-heading>span{color:#aeb9c6;line-height:1.65}h2{font-size:22px}h2 span{font-size:13px;color:#aeb9c6}
label{display:block;margin:26px 0 8px;font-weight:600}select{width:100%;padding:16px;background:#18222d;color:#edf2f7;border:1px solid #445467;border-radius:12px;font-size:16px}
select:focus-visible,summary:focus-visible{outline:2px solid #dec078;outline-offset:4px}.run{margin-top:24px;background:#121b25;border:1px solid #293441;padding:24px;border-radius:20px}
.section-heading{display:flex;justify-content:space-between;align-items:center;gap:16px;flex-wrap:wrap}.metrics{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:16px}
small{display:block;font-size:12px}strong{display:block;font-size:clamp(19px,3vw,28px);font-variant-numeric:tabular-nums;margin-top:8px}.positive{color:#74d7ae}.negative{color:#ff9398}
.chart{margin:24px 0}svg{display:block;width:100%}details{border-top:1px solid #293441;padding:16px 0}summary{cursor:pointer;min-height:32px}
.table-scroll{overflow-x:auto}table{border-collapse:collapse;width:100%;font-size:13px;white-space:nowrap}th,td{text-align:left;padding:14px 16px;border-bottom:1px solid #293441;font-variant-numeric:tabular-nums}th{color:#aeb9c6}
pre{white-space:pre-wrap;overflow-wrap:anywhere;color:#aeb9c6;font-size:12px}footer{margin-top:30px;color:#aeb9c6;font-size:13px}
@media(max-width:600px){main{padding:24px 14px}.run{padding:16px}.metrics{grid-template-columns:1fr 1fr}th,td{padding:12px 8px}}
</style><main><header><div class="eyebrow">GOLD DESK / RESEARCH LAB</div><h1>Evidence before execution.</h1>
<p>Compare small accounts, strategy candidates and execution costs. Replay is exploratory. Forward and holdout windows evaluate chronological selection; they do not guarantee future returns.</p></header>''' + provenance + '''
<label for="run">Account &amp; experiment</label><select id="run">''' + ''.join(options) + '</select>' + ''.join(sections) +
        ('' if sections else '<p>No candidate qualified in these windows. No trade was forced.</p>') +
        '<h2>Compare experiments</h2><div class="table-scroll"><table><thead><tr><th>Experiment</th><th>Net cash</th><th>Max drawdown</th><th>Trades</th><th>Profit factor</th></tr></thead><tbody>' + ''.join(rows) +
        '</tbody></table></div><details><summary>Data quality &amp; reproducibility</summary><pre>' + esc(json.dumps({k:v for k,v in report.items() if k != 'results'}, indent=2)) +
        '</pre></details><footer>Single-instrument experiments with independent capital. These results must not be summed as a shared XAU/BTC portfolio. Margin and tick values are explicit static inputs; calibrate them to the broker and period tested.</footer></main>' +
        '<script>document.getElementById("run").addEventListener("change",function(){document.querySelectorAll(".run").forEach(s=>s.hidden=s.id!==this.value)});</script></html>', encoding='utf-8')
