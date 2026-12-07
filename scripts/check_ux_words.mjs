#!/usr/bin/env node
// Counts user-facing strings that break docs/UX_GUIDE.md and the DESIGN.md
// glossary in the three apps: SL/TP in labels, "Stop loss"/"Take profit",
// OK/Submit/Retry/Login buttons, and all-caps labels.
//
//   node scripts/check_ux_words.mjs            # summary per rule and app
//   node scripts/check_ux_words.mjs --list     # every hit with file:line
//
// It reads string literals only, so code names are not counted. The chart
// screens are skipped: another workstream owns them.
import {readFileSync, readdirSync, statSync} from 'node:fs';
import {join, relative} from 'node:path';

const root = new URL('..', import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1');
const apps = {
  native: ['android/shared/src/main/java/com/golddesk/mobile/ui'],
  web: ['web/src/pages', 'web/src/trading', 'web/src/signals', 'web/src/ui', 'web/src/app', 'web/src/community'],
};
const skip = /Chart(Screen|Controls|Layers|Panes|Sharing)|[\\/]chart|\.test\.|tokens\.generated|CandleChart|StudyPane|useChart/;
const rules = [
  ['SL/TP as a label', /(^|[^A-Za-z])(SL|TP)( |:|$)(?!\d)/],
  ['"Stop loss" / "Take profit"', /\b(Stop loss|Take profit|stop loss|take profit)\b/],
  ['OK / Submit / Retry / Login / Log in', /^(OK|Ok|Submit|Retry|Login|Log in)$|\b(Log in|Login)\b/],
  ['all-caps label', /^(?!(?:[A-Z]{3}(?:USD|JPY|CHF|CAD)|USDX|USOIL|DXY|GOLD|MACD|API ID|POST|PATCH|DELETE|GET|PUT|NATIVE|WEBTERM|REMOTE|BRIDGE|GLOBAL|DEPRECATION)$)[A-Z][A-Z &/]{3,}$/],
  ['"Approve" / "Reject" / "No thanks" for a signal', /^(Approve|Reject|No thanks|Place it|Skip)$/],
  ['"Working order"', /\b[Ww]orking orders?\b/],
];
const literal = /"((?:[^"\\\n]|\\.)*)"|'((?:[^'\\\n]|\\.)*)'|>([^<>{}\n]+)</g;

function files(path) {
  const full = join(root, path);
  if (statSync(full).isFile()) return [full];
  return readdirSync(full, {recursive: true}).map(f => join(full, f)).filter(f => /\.(kt|tsx?)$/.test(f));
}

const list = process.argv.includes('--list');
const totals = {};
for (const [app, paths] of Object.entries(apps)) {
  for (const file of paths.flatMap(files)) {
    if (skip.test(file)) continue;
    readFileSync(file, 'utf8').split('\n').forEach((line, i) => {
      if (/^\s*(\/\/|\*|\/\*|import )/.test(line)) return;
      for (const m of line.matchAll(literal)) {
        const text = (m[1] ?? m[2] ?? m[3] ?? '').trim();
        if (!text || /^[a-z_.:/-]+$/.test(text)) continue;
        for (const [name, re] of rules) {
          if (!re.test(text)) continue;
          totals[`${app} · ${name}`] = (totals[`${app} · ${name}`] ?? 0) + 1;
          if (list) console.log(`${relative(root, file)}:${i + 1}  [${name}]  ${text}`);
        }
      }
    });
  }
}
const keys = Object.keys(totals).sort();
if (!keys.length) console.log('No wording issues found.');
for (const k of keys) console.log(`${String(totals[k]).padStart(4)}  ${k}`);
