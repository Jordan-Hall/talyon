// Cross-platform ATM (Advanced Trade Management) Strategy Templates.
// Mirrors `crates/talyon-orders/src/atm.rs` and `android/.../AtmPresets.kt`
// so traders use the exact same reusable multi-target presets across Web, Android, and Desktop.

import { riskOverMost, sizeProblem } from "./chartOrder";

export type AtmSizingMode = "risk_pct" | "fixed_cash" | "fixed_lots";

export interface AtmTakeProfitLeg {
  label: string;
  sharePct: number;
  rrMultiple: number;
}

export interface AtmTemplate {
  id: string;
  name: string;
  sizingMode: AtmSizingMode;
  sizingValue: number;
  breakevenTriggerR: number | null;
  breakevenCushionPips: number;
  legs: AtmTakeProfitLeg[];
  trailingMode: "none" | "fixed_pips" | "atr" | "structure" | "step_ratchet";
  cancelIfTp1Hit: boolean;
  pendingExpiryMin: number;
}

export interface AtmBrokerTerms {
  digits: number;
  point: number;
  tickSize: number;
  tickValue: number;
  volumeMin: number;
  volumeStep: number;
  volumeMax: number;
}

export interface PlannedAtmLeg {
  label: string;
  sharePct: number;
  volume: number;
  tpPrice: number;
  rrMultiple: number;
  rewardCash: number;
}

export interface PlannedAtmOrder {
  templateId: string;
  side: "buy" | "sell";
  entry: number;
  sl: number;
  totalVolume: number;
  riskCash: number;
  riskPct: number;
  totalRewardCash: number;
  blendedRr: number;
  legs: PlannedAtmLeg[];
}

export const DEFAULT_ATM_TEMPLATES: AtmTemplate[] = [
  {
    id: "atm-scalp-05",
    name: "Scalp 0.5% · 1:2 + BE@1R",
    sizingMode: "risk_pct",
    sizingValue: 0.5,
    breakevenTriggerR: 1.0,
    breakevenCushionPips: 1.0,
    legs: [{ label: "TP1", sharePct: 100, rrMultiple: 2.0 }],
    trailingMode: "none",
    cancelIfTp1Hit: true,
    pendingExpiryMin: 120,
  },
  {
    id: "atm-intraday-10",
    name: "Intraday 1% · 50% TP1@1.5R + Trail TP2@3R",
    sizingMode: "risk_pct",
    sizingValue: 1.0,
    breakevenTriggerR: 1.5,
    breakevenCushionPips: 2.0,
    legs: [
      { label: "TP1", sharePct: 50, rrMultiple: 1.5 },
      { label: "TP2 Runner", sharePct: 50, rrMultiple: 3.0 },
    ],
    trailingMode: "atr",
    cancelIfTp1Hit: true,
    pendingExpiryMin: 240,
  },
  {
    id: "atm-prop-safe-025",
    name: "Prop Safe 0.25% · Auto-BE@0.8R",
    sizingMode: "risk_pct",
    sizingValue: 0.25,
    breakevenTriggerR: 0.8,
    breakevenCushionPips: 1.0,
    legs: [
      { label: "TP1", sharePct: 60, rrMultiple: 1.5 },
      { label: "TP2", sharePct: 40, rrMultiple: 2.5 },
    ],
    trailingMode: "step_ratchet",
    cancelIfTp1Hit: true,
    pendingExpiryMin: 180,
  },
];

function roundStep(raw: number, min: number, step: number, max: number): number {
  if (!Number.isFinite(raw) || raw <= 0) return min;
  const safeStep = step > 0 ? step : 0.01;
  const safeMin = min > 0 ? min : safeStep;
  const safeMax = max >= safeMin ? max : 100;
  const floored = Math.floor((raw + 1e-9) / safeStep) * safeStep;
  return Math.round(Math.max(safeMin, Math.min(safeMax, floored)) * 10_000) / 10_000;
}

function roundPrice(p: number, digits: number): number {
  const f = 10 ** Math.max(0, Math.min(8, digits));
  return Math.round(p * f) / f;
}

export function planAtmOrder(
  template: AtmTemplate,
  side: "buy" | "sell",
  entry: number,
  sl: number,
  equity: number,
  terms: AtmBrokerTerms,
  overrideTp?: number,
): PlannedAtmOrder | string | null {
  if (!(Number.isFinite(entry) && Number.isFinite(sl) && entry > 0 && sl > 0)) return null;
  const sign = side === "buy" ? 1 : -1;
  const stopDist = (entry - sl) * sign;
  if (stopDist <= terms.tickSize * 0.5) return null;

  const tickSize = terms.tickSize > 0 ? terms.tickSize : terms.point > 0 ? terms.point : 0.01;
  const tickValue = terms.tickValue > 0 ? terms.tickValue : 1.0;
  const cashPerLot = (stopDist / tickSize) * tickValue;

  let rawVol = template.sizingValue;
  if (template.sizingMode === "risk_pct") {
    rawVol = equity > 0 ? (equity * (template.sizingValue / 100)) / cashPerLot : 0;
  } else if (template.sizingMode === "fixed_cash") {
    rawVol = template.sizingValue / cashPerLot;
  }

  // Words for a size the broker does not take: it is never moved into the range.
  if (template.sizingMode === "fixed_lots") {
    const wrong = sizeProblem(rawVol, terms);
    if (wrong) return wrong;
  } else if (rawVol > terms.volumeMax + 1e-9) return riskOverMost(rawVol, terms.volumeMax);
  else if (rawVol < terms.volumeMin - 1e-9) return `That risk is too small for the smallest size, ${terms.volumeMin} lots.`;
  const totalVolume = roundStep(rawVol, terms.volumeMin, terms.volumeStep, terms.volumeMax);
  const srcLegs =
    template.legs.length > 0
      ? template.legs
      : [{ label: "TP1", sharePct: 100, rrMultiple: 2.0 }];
  const pctSum = Math.max(
    1,
    srcLegs.reduce((acc, l) => acc + l.sharePct, 0),
  );

  const legs: PlannedAtmLeg[] = [];
  let remaining = totalVolume;

  for (let i = 0; i < srcLegs.length; i++) {
    const leg = srcLegs[i]!;
    const isLast = i + 1 === srcLegs.length;
    let vol: number;
    if (isLast) {
      vol = roundStep(remaining, terms.volumeMin, terms.volumeStep, terms.volumeMax);
    } else {
      const wanted = totalVolume * (leg.sharePct / pctSum);
      const rounded = roundStep(wanted, terms.volumeMin, terms.volumeStep, terms.volumeMax);
      vol = remaining - rounded < terms.volumeMin ? remaining : rounded;
    }
    if (vol < terms.volumeMin - 1e-9) continue;
    remaining = Math.max(0, remaining - vol);

    const rr =
      isLast && srcLegs.length === 1 && overrideTp && (overrideTp - entry) * sign > tickSize
        ? ((overrideTp - entry) * sign) / stopDist
        : leg.rrMultiple;
    const tpPrice = roundPrice(entry + sign * stopDist * Math.max(0.1, rr), terms.digits);
    const tpDist = Math.max(0, (tpPrice - entry) * sign);
    const rewardCash = (tpDist / tickSize) * tickValue * vol;
    legs.push({
      label: leg.label,
      sharePct: leg.sharePct,
      volume: Math.round(vol * 10_000) / 10_000,
      tpPrice,
      rrMultiple: Math.round(rr * 100) / 100,
      rewardCash,
    });
    if (remaining < terms.volumeMin - 1e-9) break;
  }

  if (legs.length === 0) return null;
  const actualVol = Math.round(legs.reduce((s, l) => s + l.volume, 0) * 10_000) / 10_000;
  const riskCash = actualVol * cashPerLot;
  const riskPct = equity > 0 ? (riskCash / equity) * 100 : 0;
  const totalRewardCash = legs.reduce((s, l) => s + l.rewardCash, 0);
  const blendedRr = riskCash > 1e-9 ? totalRewardCash / riskCash : 0;

  return {
    templateId: template.id,
    side,
    entry: roundPrice(entry, terms.digits),
    sl: roundPrice(sl, terms.digits),
    totalVolume: actualVol,
    riskCash,
    riskPct,
    totalRewardCash,
    blendedRr,
    legs,
  };
}

export function parseAtmTemplates(raw: unknown): AtmTemplate[] {
  if (!Array.isArray(raw) || raw.length === 0) return DEFAULT_ATM_TEMPLATES;
  const parsed: AtmTemplate[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object" || Array.isArray(item)) continue;
    const o = item as Record<string, unknown>;
    const id = typeof o.id === "string" && o.id.trim() ? o.id.trim() : "";
    const name = typeof o.name === "string" && o.name.trim() ? o.name.trim() : "";
    if (!id || !name) continue;
    const sizingMode: AtmSizingMode =
      o.sizingMode === "fixed_cash" || o.sizingMode === "fixed_lots" ? o.sizingMode : "risk_pct";
    const sizingValue =
      typeof o.sizingValue === "number" && Number.isFinite(o.sizingValue) && o.sizingValue > 0
        ? o.sizingValue
        : 0.5;
    const legsRaw = Array.isArray(o.legs) ? o.legs : [];
    const legs: AtmTakeProfitLeg[] = legsRaw
      .filter((l): l is Record<string, unknown> => Boolean(l && typeof l === "object"))
      .map((l, idx) => ({
        label: typeof l.label === "string" && l.label.trim() ? l.label.trim() : `TP${idx + 1}`,
        sharePct:
          typeof l.sharePct === "number" && l.sharePct > 0 ? Math.min(100, Math.round(l.sharePct)) : 100,
        rrMultiple:
          typeof l.rrMultiple === "number" && l.rrMultiple > 0 ? l.rrMultiple : 2.0,
      }));
    parsed.push({
      id,
      name,
      sizingMode,
      sizingValue,
      breakevenTriggerR:
        typeof o.breakevenTriggerR === "number" && o.breakevenTriggerR > 0 ? o.breakevenTriggerR : null,
      breakevenCushionPips:
        typeof o.breakevenCushionPips === "number" && o.breakevenCushionPips >= 0
          ? o.breakevenCushionPips
          : 1.0,
      legs: legs.length > 0 ? legs : [{ label: "TP1", sharePct: 100, rrMultiple: 2.0 }],
      trailingMode:
        o.trailingMode === "fixed_pips" ||
        o.trailingMode === "atr" ||
        o.trailingMode === "structure" ||
        o.trailingMode === "step_ratchet"
          ? o.trailingMode
          : "none",
      cancelIfTp1Hit: typeof o.cancelIfTp1Hit === "boolean" ? o.cancelIfTp1Hit : true,
      pendingExpiryMin:
        typeof o.pendingExpiryMin === "number" && o.pendingExpiryMin >= 0
          ? Math.round(o.pendingExpiryMin)
          : 0,
    });
  }
  return parsed.length > 0 ? parsed : DEFAULT_ATM_TEMPLATES;
}
