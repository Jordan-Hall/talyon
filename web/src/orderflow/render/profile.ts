// The volume profile: volume traded at each price over the chosen range,
// bought (solid) and sold (hatched) side by side, the value area as a shaded
// band with its edges labelled, and the point of control as a heavy line with
// its price in words.

import { withAlpha, type DirectionColours } from "../colour";
import type { MetaFrame } from "../frames";
import type { Profile } from "../../wasm/orderflow";
import { formatPrice, formatSize, unitName } from "../words";
import type { Ctx } from "./surface";

export interface ProfileView { meta: MetaFrame; profile: Profile; offset: number; decimals: number; colours: DirectionColours }

const AXIS = 72;

export function drawProfile(ctx: Ctx, width: number, height: number, v: ProfileView): number {
  ctx.clearRect(0, 0, width, height);
  const { profile: p, colours: c } = v;
  if (!p.rows.length) return 0;
  const lo = p.rows[0]![0], hi = p.rows.at(-1)![0];
  const rows = Math.round((hi - lo) / p.tick) + 1;
  const rowH = Math.max(2, Math.min(16, (height - 24) / rows));
  const yOf = (price: number) => 4 + ((hi - price) / p.tick) * rowH;
  const max = p.rows.reduce((m, r) => Math.max(m, r[1] + r[2]), 1);
  const barW = width - AXIS - 120;
  const pd = 10 ** v.meta.pd;
  const price = (x: number) => formatPrice(x / pd + v.offset, v.decimals);
  ctx.save();
  // Value area band.
  if (p.val !== null && p.vah !== null) {
    ctx.fillStyle = withAlpha(c.muted, 0.15);
    ctx.fillRect(AXIS, yOf(p.vah), width - AXIS, yOf(p.val) + rowH - yOf(p.vah));
  }
  for (const [pr, buy, sell] of p.rows) {
    const y = yOf(pr);
    const wb = (buy / max) * barW, ws = (sell / max) * barW;
    ctx.fillStyle = withAlpha(c.up, 0.75);
    ctx.fillRect(AXIS, y, wb, Math.max(1, rowH - 1));
    // Sold: outlined and hatched so it differs by more than colour.
    ctx.strokeStyle = c.down;
    ctx.lineWidth = 1;
    if (ws >= 1) {
      ctx.strokeRect(AXIS + wb + 0.5, y + 0.5, ws - 1, Math.max(1, rowH - 2));
      ctx.beginPath();
      for (let hx = AXIS + wb; hx < AXIS + wb + ws; hx += 4) { ctx.moveTo(hx, y + rowH - 1); ctx.lineTo(Math.min(hx + rowH, AXIS + wb + ws), y); }
      ctx.stroke();
    }
  }
  ctx.font = "11px system-ui, sans-serif";
  ctx.textBaseline = "middle";
  ctx.textAlign = "left";
  const labelX = width - 116;
  const label = (pr: number | null, words: string, heavy: boolean) => {
    if (pr === null) return;
    const y = yOf(pr) + rowH / 2;
    ctx.strokeStyle = c.text;
    ctx.lineWidth = heavy ? 2.5 : 1;
    ctx.setLineDash(heavy ? [] : [4, 3]);
    ctx.beginPath();
    ctx.moveTo(AXIS, y); ctx.lineTo(labelX - 4, y);
    ctx.stroke();
    ctx.fillStyle = c.text;
    ctx.fillText(`${words} ${price(pr)}`, labelX, y);
  };
  label(p.vah, "Value high", false);
  label(p.val, "Value low", false);
  label(p.poc, "POC", true);
  ctx.setLineDash([]);
  ctx.fillStyle = c.muted;
  ctx.textAlign = "right";
  for (let pr = hi; pr >= lo; pr -= p.tick * Math.max(1, Math.ceil(14 / rowH))) ctx.fillText(price(pr), AXIS - 6, yOf(pr) + rowH / 2);
  ctx.textAlign = "left";
  ctx.textBaseline = "bottom";
  ctx.fillText(`Total ${formatSize(p.total, v.meta)} ${unitName(v.meta.sym)} · ▮ bought · ▨ sold · shaded band is the value area`, AXIS, height - 2);
  ctx.restore();
  return p.rows.length;
}
