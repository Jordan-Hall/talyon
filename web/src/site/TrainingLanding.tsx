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
      <section className="st-wrap st-top st-stack-wide st-end">
        <div className="st-intro">
          <h1 className="st-h1">Make your mistakes in here.</h1>
          <p className="st-lead">
            Free training that starts with risk and ends with your own habits. Read it or have it read to you. Then practise
            on real charts with the ending covered up.
          </p>
        </div>
        <ReplayDemo />
      </section>

      <section className="st-yellow">
        <div className="st-wrap st-pad st-split">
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
        </div>
      </section>

      <section className="st-wrap st-pad st-split">
        <div className="st-stack">
          <h2 className="st-h2">Nine tracks, in the order you need them.</h2>
          <p className="st-p st-w44">
            Short lessons, then a quiz to see what stuck. Some finish on a chart, because reading about a stop isn’t the same
            as placing one.
          </p>
          <p className="st-p st-w44">
            Sign in and it remembers where you got to. Once you have closed trades, it looks at your journal and suggests what
            to work on next.
          </p>
        </div>
        <ol className="st-list">
          {TRACKS.map(([slug, track, text], i) => (
            <li key={slug}>
              <span className="st-num">{i + 1}</span>
              <div>
                <h3 className="st-h3">
                  <Link to={`/training/course/${slug}`}>{track}</Link>
                </h3>
                <p className="st-p st-soft">{text}</p>
              </div>
            </li>
          ))}
        </ol>
      </section>

      <section className="st-wall">
        <div className="st-wrap st-pad st-split st-middle">
          <div className="st-stack">
            <h2 className="st-h2">The sum every trader should see once.</h2>
            <label className="st-slide">
              <span>You risk {risk}% of the account on each trade</span>
              <input type="range" min={0.5} max={10} step={0.5} value={risk} onChange={(e) => setRisk(+e.target.value)} />
            </label>
            <label className="st-slide">
              <span>
                You lose {losses} {losses === 1 ? "time" : "in a row"}
              </span>
              <input type="range" min={1} max={20} value={losses} onChange={(e) => setLosses(+e.target.value)} />
            </label>
          </div>
          <div className="st-stack-wide" aria-live="polite">
            <div className="st-tank" aria-hidden="true">
              <div style={{ width: `${left}%` }} />
            </div>
            <p className="st-sum">
              You have {left}% of your account left. You’d need to make {need}% just to get back to where you started.
            </p>
          </div>
        </div>
      </section>

      <section className="st-wrap st-pad st-stack-wide">
        <h2 className="st-h2 st-narrow">Tools you can use without signing in.</h2>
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
