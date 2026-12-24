// Draws the pictures shown when a page is shared: web/public/social/<name>-1.jpg.
//   node design/social/cards.mjs            (Windows, needs Edge; run from the repository root)
// Social sites keep a picture by its address, so a changed one needs a new
// number: here, in site.rs and in seo.test.ts.
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const EDGE = process.env.EDGE ?? "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
const file = (p) => pathToFileURL(resolve(p)).href;
const img = (n) => file(`web/src/site/img/${n}.webp`);
const WING = "M1 3L36 15.5V39C36 54 28.5 66 15 75C21.5 48 16.5 23 1 3ZM15 23C18 33 25 39 36 39V32Z";
const mark = `<svg viewBox="0 0 100 100"><path fill="#f3f5f8" fill-rule="evenodd" d="${WING}"/><path fill="#f3f5f8" fill-rule="evenodd" transform="matrix(-1 0 0 1 100 0)" d="${WING}"/><path fill="#d9a441" d="M41 17.5L50 22.5L59 17.5V56C59 73 55.5 87 50 98C44.5 87 41 73 41 56Z"/></svg>`;

const screen = (n, style = "") => `<img class="screen" style="${style}" src="${img(n)}">`;
const steel = `<img class="steel" src="${img("mark-dark")}">`;
const phones = `<img class="phone" style="left:668px;top:70px" src="${img("phone-chart")}"><img class="phone" style="left:928px;top:150px" src="${img("phone-trades")}">`;
const lots = `<div class="sum"><p><span>Account</span><b>$10,000</b></p><p><span>Risk</span><b>1%</b></p><p><span>Stop</span><b>$5.00 away</b></p><p class="out"><span>Gold</span><b>0.20 lots</b></p></div>`;
const names = `<div class="names"><p style="--c:#5aa9ff"><i>A</i>Your name</p><p style="--c:#43c98a"><i>B</i>Your logo</p><p style="--c:#e2795b"><i>C</i>Your colour</p></div>`;

const cards = {
  home: ["You set the limit.<br>Talyon holds you to it.", "", steel],
  app: ["Same rules,<br>whichever screen<br>you’re on.", "", phones],
  chart: ["Free live charts.<br>No sign-up.", "", screen("chart-four")],
  practice: ["Practise with pretend money.<br>Live prices.", "", screen("chart-trade")],
  training: ["Make your mistakes in here.", "Free trading course", screen("chart-replay", "object-position:60% 0")],
  tools: ["How big should this trade be?", "Free calculators", lots],
  partners: ["Put your name over ours.", "A trading platform for your community", names],
  affiliates: ["Introduce a community.<br>Earn commission.", "", steel],
};
for (const [slug, title, sub] of [
  ["risk-foundation", "Risk comes first", "Position size, losing streaks and how accounts die"],
  ["trade-management", "Managing a trade", "Partial closes, breakeven and trailing stops"],
  ["charting-structure", "Reading a chart", "Trend, structure and the big picture"],
  ["broker-mechanics", "What your broker does with an order", "Spread, rollover and connecting safely"],
  ["gold-fundamentals", "Gold and its sessions", "Asia, London, New York, and what moves it"],
  ["orderflow-mastery", "Order flow", "The buyers and sellers inside a candle"],
  ["prop-survival", "Surviving a prop firm", "Daily limits and drawdown rules"],
  ["pine-script-lab", "Writing Pine Script", "Build an indicator, then test it properly"],
  ["psychology-review", "Trading psychology", "Reviewing trades without flattering yourself"],
]) cards[`course-${slug}`] = [title, sub, `<img class="steel far" src="${img("mark-dark")}">`, "Free course"];

const page = ([title, sub, art, tag]) => `<!doctype html><meta charset="utf-8"><style>
@font-face{font-family:Archivo;src:url("${file("web/src/assets/fonts/archivo-latin.woff2")}");font-weight:400 700;font-stretch:100% 125%}
*{box-sizing:border-box;margin:0}body{width:1200px;height:630px;overflow:hidden;position:relative;background:#090b0f;color:#f3f5f8;font-family:Archivo}
.bg{position:absolute;inset:0;background:url("${img("mail")}") 0 0/2500px auto;opacity:.55}
.shade{position:absolute;inset:0;background:linear-gradient(90deg,#07090c 0,#07090cf0 38%,#07090c66 75%,#07090c99)}
.brand{position:absolute;left:64px;top:56px;display:flex;gap:16px;align-items:center;font-size:42px;font-weight:600;font-stretch:112%}.brand svg{width:58px}
.words{position:absolute;left:64px;bottom:60px;width:590px}
h1{font-size:${title.replace(/<br>/g, " ").length > 27 ? 62 : 76}px;line-height:1.04;font-weight:650;font-stretch:112%;letter-spacing:-.02em;text-wrap:balance}
.sub{font-size:31px;line-height:1.3;margin-top:22px;color:#c9d0da}.tag{color:#e6b557;font-size:31px;font-weight:600;margin-bottom:16px}
.steel{position:absolute;right:28px;top:52px;width:530px;filter:drop-shadow(0 26px 30px #000c)}.far{width:470px;top:88px;right:44px}
.screen{position:absolute;left:690px;top:84px;height:462px;width:760px;object-fit:cover;object-position:0 0;border-radius:14px;border:1px solid #3b4554;box-shadow:0 30px 60px #000c}
.phone{position:absolute;width:250px;border-radius:30px;border:7px solid #1c222b;box-shadow:0 30px 50px #000d}
.sum{position:absolute;right:64px;top:110px;width:440px;background:#10151d;border:1px solid #3b4554;border-radius:18px;padding:14px 34px;font-size:32px;box-shadow:0 30px 60px #000c}
.sum p{display:flex;justify-content:space-between;padding:22px 0;border-bottom:1px solid #2a323e}.sum span{color:#c9d0da}.sum b{font-weight:600}.sum .out{border:0;font-size:44px;color:#e6b557}.sum .out span{color:#f3f5f8}
.names{position:absolute;right:64px;top:112px;width:460px;display:grid;gap:22px}.names p{display:flex;align-items:center;gap:22px;background:#10151d;border:1px solid #3b4554;border-left:8px solid var(--c);border-radius:16px;padding:26px;font-size:32px;font-weight:600;box-shadow:0 20px 40px #000a}
.names i{font-style:normal;width:62px;height:62px;border-radius:14px;background:var(--c);color:#07090c;display:grid;place-items:center;font-size:36px}
</style><div class="bg"></div><div class="shade"></div>${art}<div class="brand">${mark}Talyon</div><div class="words">${tag ? `<p class="tag">${tag}</p>` : ""}<h1>${title}</h1>${sub ? `<p class="sub">${sub}</p>` : ""}</div>`;

const dir = mkdtempSync(join(tmpdir(), "cards-"));
const port = 9417;
const edge = spawn(EDGE, ["--headless=new", "--hide-scrollbars", "--allow-file-access-from-files", `--remote-debugging-port=${port}`, `--user-data-dir=${dir}`, "about:blank"], { stdio: "ignore" });
try {
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  let tab;
  for (let i = 0; i < 300 && !tab; i++) {
    await wait(150);
    tab = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json()).then((t) => t.find((x) => x.type === "page")).catch(() => undefined);
  }
  if (!tab) throw new Error("Edge did not start.");
  const ws = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  let id = 0;
  const waiting = new Map();
  ws.onmessage = (e) => { const m = JSON.parse(e.data); waiting.get(m.id)?.(m.result ?? m); waiting.delete(m.id); };
  const send = (method, params = {}) => new Promise((r) => { waiting.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
  await send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 630, deviceScaleFactor: 1, mobile: false });
  mkdirSync("web/public/social", { recursive: true });
  for (const [name, card] of Object.entries(cards)) {
    const html = join(dir, `${name}.html`);
    writeFileSync(html, page(card));
    await send("Page.navigate", { url: file(html) });
    await wait(150);
    const ready = await send("Runtime.evaluate", { awaitPromise: true, returnByValue: true, expression: `(async()=>{await new Promise(r=>document.readyState==="complete"?r():addEventListener("load",r));await document.fonts.ready;const all=[...document.images];await Promise.all(all.map(i=>i.decode()));const w=document.querySelector(".words").getBoundingClientRect();return document.fonts.check("20px Archivo")&&w.top>150&&all.every(i=>i.naturalWidth>0)})()` });
    if (ready.result?.value !== true) throw new Error(`${name} did not draw properly: ${JSON.stringify(ready)}`);
    const shot = await send("Page.captureScreenshot", { format: "jpeg", quality: 86 });
    const out = `web/public/social/${name}-1.jpg`;
    writeFileSync(out, Buffer.from(shot.data, "base64"));
    console.log(out, `${Math.round(readFileSync(out).length / 1024)} KB`);
  }
  ws.send(JSON.stringify({ id: 0, method: "Browser.close" }));
  await wait(500);
} finally {
  edge.kill();
}
