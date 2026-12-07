// The one place the web chart gets its colours. The values are the shared
// design tokens (design/tokens.json, checked by chartColours.test.ts) plus the
// few chart-only colours Android keeps in ui/Theme.kt (Palette.axisText,
// Palette.grid) and chart/ChartCanvas.kt (LastPrice) and chart/PeriodLevels.kt.
//
// Profit is green and loss is red unless the member picks the colour-blind
// friendly pair (blue and orange). Direction is never colour alone: signs,
// arrows and words stay whichever pair is showing.

export type ChartPalette = "standard" | "colourBlind";

/** Lines that are not a direction: the same in every theme and palette. */
export interface ChartSeriesColours {
  ema20: string;
  ema50: string;
  ema200: string;
  sma20: string;
  bollinger: string;
  vwap: string;
  rsi: string;
  macdLine: string;
  macdSignal: string;
  atr: string;
  valueArea: string;
  neutral: string;
  pineLine: string;
  pinePlot: string;
  pineSubPlot: string;
}

export interface ChartColours {
  /** The plot's ground and the strips the axis labels sit on. */
  background: string;
  axisBackground: string;
  surface: string;
  surfaceRaised: string;
  outline: string;
  text: string;
  textMuted: string;
  /** Axis labels: quieter than the candles, readable on either ground. */
  axisText: string;
  /** Grid lines and the axis rules. */
  grid: string;
  /** Up = buy / profit / long; down = sell / loss / short. */
  up: string;
  down: string;
  /** A warning that is not a loss (WarnAmber on Android). */
  caution: string;
  /** Text on a solid up or down tag. */
  onDirection: string;
  /** The current-price line and its tag, and things the chart marks itself. */
  lastPrice: string;
  onLastPrice: string;
  /** The crosshair's lines and its tags. */
  crosshair: string;
  onCrosshair: string;
  /** Previous day, week and month levels. */
  levelDay: string;
  levelWeek: string;
  levelMonth: string;
  /** The tag a level's name and price sit in. */
  levelPill: string;
  levelPillText: string;
  series: ChartSeriesColours;
}

// design/tokens.json base.color.dark / light.
const DARK = {
  background: "#0B0F14",
  surface: "#121820",
  surfaceRaised: "#1A222C",
  outline: "#22303D",
  text: "#E8ECF1",
  textMuted: "#8A97A8",
};
const LIGHT = {
  background: "#FAFBFC",
  surface: "#FFFFFF",
  surfaceRaised: "#F1F4F7",
  outline: "#D5DAE1",
  text: "#10151B",
  textMuted: "#5C6673",
};

// design/tokens.json base.color.direction.
const DIRECTION: Record<ChartPalette, { dark: { up: string; down: string }; light: { up: string; down: string } }> = {
  standard: {
    dark: { up: "#3FBF7F", down: "#E0524F" },
    light: { up: "#087C59", down: "#B93838" },
  },
  colourBlind: {
    dark: { up: "#4C92F2", down: "#F0902F" },
    light: { up: "#1D5FC1", down: "#A84B00" },
  },
};

// design/tokens.json base.color.status.caution (the tag's ground).
const CAUTION: Record<ChartPalette, { dark: string; light: string }> = {
  standard: { dark: "#E0A106", light: "#8A5A00" },
  colourBlind: { dark: "#F4DC5A", light: "#7A6400" },
};

const SERIES: ChartSeriesColours = {
  ema20: "#38BDF8",
  ema50: "#F59E0B",
  ema200: "#C084FC",
  sma20: "#94A3B8",
  bollinger: "#60A5FA",
  vwap: "#E0B25C",
  rsi: "#C084FC",
  macdLine: "#38BDF8",
  macdSignal: "#F59E0B",
  atr: "#F59E0B",
  valueArea: "#38BDF8",
  neutral: "#94A3B8",
  pineLine: "#E0B25C",
  pinePlot: "#4DA3FF",
  pineSubPlot: "#A78BFA",
};

/** `#RRGGBB` at an opacity, for canvas and CSS. Anything else is returned as it came. */
export function withAlpha(colour: string, alpha: number): string {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(colour);
  if (!m) return colour;
  const a = Math.round(Math.max(0, Math.min(1, alpha)) * 1000) / 1000;
  return `rgba(${parseInt(m[1]!, 16)}, ${parseInt(m[2]!, 16)}, ${parseInt(m[3]!, 16)}, ${a})`;
}

/** Every colour the chart draws with, for this theme and palette. */
export function chartColours(dark: boolean, palette: ChartPalette): ChartColours {
  const tones = dark ? DARK : LIGHT;
  const direction = DIRECTION[palette][dark ? "dark" : "light"];
  // Android Palette.axisText and Palette.grid (0x2239424F dark, 0x1F39424F light).
  const axisText = dark ? "#A8B2C1" : "#55606F";
  return {
    background: tones.background,
    axisBackground: tones.background,
    surface: tones.surface,
    surfaceRaised: tones.surfaceRaised,
    outline: tones.outline,
    text: tones.text,
    textMuted: tones.textMuted,
    axisText,
    grid: withAlpha("#39424F", (dark ? 0x22 : 0x1f) / 255),
    up: direction.up,
    down: direction.down,
    caution: CAUTION[palette][dark ? "dark" : "light"],
    // The dark theme's pair is bright and takes dark text; the light theme's is deep.
    onDirection: dark ? DARK.background : "#FFFFFF",
    lastPrice: "#E0B25C",
    onLastPrice: "#000000",
    crosshair: axisText,
    onCrosshair: tones.background,
    levelDay: "#3B82F6",
    levelWeek: "#F59E0B",
    levelMonth: "#A855F7",
    levelPill: withAlpha("#10141C", 0.85),
    levelPillText: withAlpha("#F0F4FA", 0.96),
    series: SERIES,
  };
}

/** The same colours as CSS variables, for chart-terminal.css. */
export function chartCssVars(c: ChartColours): Record<string, string> {
  return {
    "--chart-bg": c.background,
    "--chart-surface": c.surface,
    "--chart-raised": c.surfaceRaised,
    "--chart-border": c.outline,
    "--chart-text": c.text,
    "--chart-muted": c.textMuted,
    "--chart-axis-text": c.axisText,
    "--chart-veil": withAlpha(c.background, 0.78),
    "--chart-panel": withAlpha(c.surface, 0.96),
    "--chart-up": c.up,
    "--chart-down": c.down,
    "--chart-up-soft": withAlpha(c.up, 0.16),
    "--chart-down-soft": withAlpha(c.down, 0.16),
    "--chart-up-line": withAlpha(c.up, 0.45),
    "--chart-down-line": withAlpha(c.down, 0.45),
    "--chart-caution": c.caution,
    "--chart-caution-soft": withAlpha(c.caution, 0.16),
    "--chart-on-direction": c.onDirection,
    "--chart-accent": c.lastPrice,
    "--chart-on-accent": c.onLastPrice,
    "--chart-accent-soft": withAlpha(c.lastPrice, 0.14),
    "--chart-accent-line": withAlpha(c.lastPrice, 0.4),
    "--chart-neutral-soft": withAlpha(c.series.neutral, 0.16),
    "--chart-info-soft": withAlpha(c.series.valueArea, 0.12),
    "--chart-info-line": withAlpha(c.series.valueArea, 0.32),
    "--chart-level": c.levelDay,
    "--chart-ema20": c.series.ema20,
    "--chart-ema50": c.series.ema50,
    "--chart-ema200": c.series.ema200,
    "--chart-sma20": c.series.sma20,
    "--chart-bollinger": c.series.bollinger,
    "--chart-vwap": c.series.vwap,
  };
}
