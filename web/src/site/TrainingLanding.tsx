// What a visitor sees at /training. A member goes straight to their lessons.

import { useState } from "react";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { ReplayDemo } from "./ReplayDemo";
import { SitePage } from "./SitePage";

/** The hub's nine tracks, in its own order. */
export const TRACKS = [
  ["risk-foundation", "Risk comes first", "Position size, losing streaks and how accounts die."],
  ["trade-management", "Managing a trade", "Taking part of it off, breakeven and trailing stops."],
  ["charting-structure", "Reading a chart", "Trend, structure and working down from the big picture."],
  ["broker-mechanics", "What your broker does with an order", "Spread, rollover and connecting an account safely."],
  ["gold-fundamentals", "Gold and its sessions", "Asia, London, New York, and what moves it."],
  ["orderflow-mastery", "Order flow", "Seeing the buyers and sellers inside a candle."],
  ["prop-survival", "Surviving a prop firm", "Daily limits, drawdown rules and where people trip."],
  ["pine-script-lab", "Writing Pine Script", "Build an indicator, then test it properly."],
  ["psychology-review", "You", "Psychology, and reviewing trades without flattering yourself."],
] as const;

const TOOLS = [
  ["/training/tools", "Position size calculator", "Tell it your stop and what you’ll risk. It gives you the lots, and says when the stop is too wide."],
  ["/training/tools", "Risk of ruin", "Plays your numbers out over many trades to show how often they’d end the account."],
  ["/training/tools", "Session clock", "Which markets are open right now, and when London and New York overlap."],
  ["/training/drills", "Mark the chart", "Find the level on a real gold chart. It draws the right one and tells you how close you were."],
  ["/training/drills", "Full replay", "A longer version of the chart at the top, with stops, targets and a score for discipline."],
  ["/training/pine", "Pine Script exercises", "Two small ones with starter code. Sign in to run them on the chart."],
] as const;

/** What a losing streak leaves of an account, and the gain needed to undo it, in whole percent. */
export function streak(riskPercent: number, losses: number): { left: number; need: number } {
  const left = (1 - riskPercent / 100) ** losses;
  return { left: Math.round(left * 100), need: Math.round((1 / left - 1) * 100) };
}

export function TrainingLanding() {
  const { brand } = useApp();
  const [risk, setRisk] = useState(2);
  const [losses, setLosses] = useState(6);
  const { left, need } = streak(risk, losses);
  return (
    <SitePage>
      <section className="st-wrap st-top st-stack-wide">
        <div className="st-intro">
          <h1 className="st-h1">Make your mistakes in here.</h1>
          <p className="st-lead">
            Free training that starts with risk and ends with your own habits. Read it or have it read to you. Then practise
            on charts with the ending covered up.
          </p>
        </div>
        <ReplayDemo />
      </section>

      <section className="st-wrap st-gap st-split">
        <h2 className="st-h2">First, should you be trading at all?</h2>
        <div className="st-stack">
          <p className="st-lead">
            Before your progress starts to count, we ask seven honest questions. Can you afford to lose it? Is it borrowed?
            Are you hoping it fixes a debt?
          </p>
          <p className="st-lead">
            If your answers worry us, we pause your progress and give you the names and numbers of free UK services who can
            help. Everything stays free to read.
          </p>
        </div>
      </section>

      <section className="st-wrap st-gap st-stack-wide">
        <div className="st-intro">
          <h2 className="st-h2">Nine tracks, in the order you need them</h2>
          <p className="st-p">
            Short lessons, then a quiz to see what stuck. Sign in and it remembers where you got to. Once you have closed
            trades, it reads your journal and suggests what to work on next.
          </p>
        </div>
        <ol className="st-list st-tracks">
          {TRACKS.map(([slug, track, text], i) => (
            <li key={slug}>
              <span className="st-num">{i + 1}</span>
              <div>
                <h3 className="st-h3">
                  <Link to={`/training/course/${slug}`}>{track}</Link>
                </h3>
                <p className="st-p">{text}</p>
              </div>
            </li>
          ))}
        </ol>
      </section>

      <section className="st-wrap st-gap st-split">
        <div className="st-stack">
          <h2 className="st-h2">The sum every trader should see once</h2>
          <p className="st-p">
            Losing streaks happen to everyone. What they cost you depends on how much you risk each time, and the way back is
            always longer than the way down.
          </p>
        </div>
        <div className="st-panel st-try">
          <div className="st-sliders">
            <label className="st-slide">
              <span>
                You risk on each trade <b>{risk}%</b>
              </span>
              <input type="range" min={0.5} max={10} step={0.5} value={risk} onChange={(e) => setRisk(+e.target.value)} />
            </label>
            <label className="st-slide">
              <span>
                Losses in a row <b>{losses}</b>
              </span>
              <input type="range" min={1} max={20} value={losses} onChange={(e) => setLosses(+e.target.value)} />
            </label>
          </div>
          <div>
            <p className="st-figure">
              <strong>{left}%</strong>
              <span>of your account left</span>
            </p>
            <div className="st-gauge" aria-hidden="true">
              <div style={{ width: `${left}%` }} />
            </div>
          </div>
          <p className="st-verdict" aria-live="polite">
            You’d need to make {need}% just to get back to where you started.
          </p>
        </div>
      </section>

      <section className="st-wrap st-gap st-end st-stack-wide">
        <h2 className="st-h2">Tools you can use without signing in</h2>
        <div className="st-thirds">
          {TOOLS.map(([to, tool, text]) => (
            <div key={tool}>
              <h3 className="st-h3">
                <Link to={to}>{tool}</Link>
              </h3>
              <p className="st-p">{text}</p>
            </div>
          ))}
        </div>
        <div className="st-row">
          <Link to={`/training/course/${TRACKS[0][0]}`} className="st-btn">
            Start with risk
          </Link>
          {brand.registration === "open" ? (
            <Link to="/create-account" className="st-btn2">
              Make an account to keep your progress
            </Link>
          ) : (
            <Link to="/sign-in" className="st-btn2">
              Sign in to keep your progress
            </Link>
          )}
        </div>
      </section>
    </SitePage>
  );
}
