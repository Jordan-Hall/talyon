import { useMemo, useState } from "react";
import type { Hub } from "../api/hub";
import { UnifiedChart, type PineVisualOverlay } from "../chart/UnifiedChart";
import { PineStudioDock } from "../pine/PineStudio";
import { useDark } from "../app/theme";
import { goldStructureBars } from "./drill-grader";

const PINE_EXERCISES = [
  {
    id: "pine:ema-overlay",
    title: "Exercise 1: EMA 9/21 Trend Overlay (overlay=true)",
    goal: "Run and apply a clean Pine v5/v6 EMA 9/21 overlay to XAU/USD H1 and verify crossover signals on the chart.",
    starter: `//@version=6
indicator("Training EMA 9/21", overlay=true)
fast = ta.ema(close, 9)
slow = ta.ema(close, 21)
plot(fast, "Fast EMA", color=color.blue, linewidth=2)
plot(slow, "Slow EMA", color=color.orange, linewidth=2)
`,
  },
  {
    id: "pine:rsi-oscillator",
    title: "Exercise 2: Lower Oscillator Pane (overlay=false)",
    goal: "Run an RSI(14) oscillator with overlay=false so our chart engine automatically mounts a separate lower pane with 70/30 hlines.",
    starter: `//@version=6
indicator("Training RSI 14", overlay=false)
r = ta.rsi(close, 14)
plot(r, "RSI 14", color=color.purple, linewidth=2)
hline(70, "Overbought", color=color.red)
hline(30, "Oversold", color=color.green)
`,
  },
] as const;

export function PineTrainingLab({
  hub,
  canSubmit,
  onCompleteLab,
}: {
  hub: Hub | null;
  canSubmit: boolean;
  onCompleteLab?: (drillId: string, summary: string) => Promise<void>;
}) {
  const dark = useDark();
  const bars = useMemo(() => goldStructureBars(), []);
  const [selected, setSelected] = useState(0);
  const [overlays, setOverlays] = useState<PineVisualOverlay[]>([]);
  const [note, setNote] = useState<string | null>(null);
  const ex = PINE_EXERCISES[selected] ?? PINE_EXERCISES[0]!;

  const handleOverlay = async (ov: PineVisualOverlay) => {
    setOverlays((prev) => [...prev.filter((p) => p.title !== ov.title), ov]);
    if (canSubmit && onCompleteLab) {
      try {
        await onCompleteLab("pine:strategy-lab", `Applied Pine script "${ov.title}" to training chart.`);
        setNote(`Overlay "${ov.title}" applied and Track 08 Pine Lab marked complete!`);
      } catch (e) {
        setNote(e instanceof Error ? e.message : "Applied to chart.");
      }
    } else {
      setNote(`Overlay "${ov.title}" applied to the training chart.`);
    }
  };

  return (
    <section className="tr-lab">
      <div className="tr-lab-tabs">
        {PINE_EXERCISES.map((item, idx) => (
          <button
            key={item.id}
            type="button"
            className={idx === selected ? "tr-pill tr-pill-active" : "tr-pill"}
            onClick={() => setSelected(idx)}
          >
            {item.title}
          </button>
        ))}
      </div>
      <div className="tr-lab-header">
        <div>
          <h3>{ex.title}</h3>
          <p className="tr-muted">{ex.goal}</p>
        </div>
        <span className="tr-badge">Pine Script v4/v5/v6</span>
      </div>

      <pre className="tr-code-box">
        <code>{ex.starter}</code>
      </pre>

      {hub ? (
        <div className="tr-chart-frame">
          <UnifiedChart
            bars={bars}
            symbol="XAUUSD"
            timeframe="H1"
            dark={dark}
            pineOverlays={overlays}
            liveLabel="Pine Training Lab"
            pinePanel={
              <PineStudioDock
                hub={hub}
                symbol="XAUUSD"
                timeframe="H1"
                bars={bars}
                defaultOpen={true}
                onOverlay={handleOverlay}
                onClearOverlays={() => setOverlays([])}
              />
            }
          />
        </div>
      ) : (
        <p className="tr-muted">
          Sign in to open the live Pine Studio compiler &amp; Strategy Tester directly inside this training chart.
        </p>
      )}
      {note && <p className="tr-note">{note}</p>}
    </section>
  );
}
