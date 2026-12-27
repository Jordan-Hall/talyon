// AI benchmarks: the correction of 27 December 2026 and the results that still stand.
// Figures come from docs/releases: tradebench_v1_extended600_report.json, edge_input_mismatch_report.json,
// tradelm_clean_claude_scores.json and tradebench_v1_2_correction.json.

import { useApp } from "../app/context";
import { Link } from "../app/router";
import { isHouse } from "../brand/house";
import { SitePage } from "../site/SitePage";
import { Page } from "../ui/ui";
import "./benchmarks.css";

const TRADING = [
  ["Talyon Edge v9.2", 34, 14.1, 13.3],
  ["Never trading", 0, 0, 0],
  ["Talyon Dory v10, network only", 28, -4.5, -5.1],
  ["Claude Opus 5.6", 205, -4.5, -8.6],
  ["Claude Opus 5.5", 159, -5.7, -9.0],
  ["Talyon Dory v10, network and trees", 21, -9.0, -9.4],
  ["Claude Sonnet 5.5", 78, -12.7, -14.2],
  ["Claude Sonnet 5.6", 121, -13.1, -15.7],
  ["Claude Haiku 5.5", 166, -17.1, -20.5],
] as const;

const ADVICE = [
  ["Claude Opus 5.6", "100%", "100%"],
  ["Claude Sonnet 5.6", "99.4%", "99.4%"],
  ["Claude Sonnet 5.5", "96.2%", "97.0%"],
  ["Claude Haiku 5.5", "95.4%", "95.4%"],
  ["Claude Opus 5.5", "88.6%", "99.4%"],
] as const;

const r = (v: number) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)}R`;

export function BenchmarksPage() {
  const { brand } = useApp();
  // These are Talyon's own models, so no other brand's site shows them.
  if (!isHouse(brand))
    return (
      <Page title="Page not found">
        <p>There is nothing at this address.</p>
        <p>
          <Link to="/">Go to the start</Link>
        </p>
      </Page>
    );
  return (
    <SitePage>
      <section className="st-wrap st-top st-stack">
        <h1 className="st-h1">We got our AI benchmark wrong.</h1>
        <p className="st-lead">
          Some numbers we showed the models had the wrong labels, so many of the results we published were not valid. We have
          withdrawn them, including every claim that a Talyon model came first.
        </p>
        <p className="st-lead">
          <strong>No model we have tested, ours included, has a proven trading edge.</strong>
        </p>
      </section>

      <section className="st-wrap st-gap st-stack">
        <h2 className="st-h2">What went wrong</h2>
        <ul className="bm-list">
          <li>In the entry, exit, six-year and broker tests, several numbers were mislabelled. One called “RSI” was really a five-minute price move.</li>
          <li>Sharpe ratios in the daily test were about 2.4 times too high.</li>
          <li>Broker costs charged too many nights of swap, and some margin limits were wrong.</li>
          <li>Some of our own models were tested on different inputs from the ones they learned from.</li>
          <li>The tests were too small. A good score on a few dozen trades was mostly luck.</li>
          <li>
            Our price history has gaps. Several months are missing, March 2020 among them, and the clock was an hour out for a few weeks
            each year. We are repairing it, and the results below may change a little.
          </li>
        </ul>
        <p className="st-p">
          Google’s Gemini models only answered the faulty questions, so their entry, exit and six-year scores are withdrawn until
          they are tested again. <a href="/benchmarks/tradebench_public.json">Download the corrected data, with old and new scores</a>.
        </p>
      </section>

      <section className="st-wrap st-gap st-stack">
        <h2 className="st-h2">Trading: 600 hidden charts</h2>
        <p className="st-p">
          Each model saw the same moments from 10 markets in 2024 to 2026, with the market and date hidden. 1R is the amount risked
          on one trade.
        </p>
        <div className="bm-scroll">
          <table className="bm-table">
            <thead><tr><th scope="col">Model</th><th scope="col">Trades</th><th scope="col">Normal spread</th><th scope="col">Double spread</th></tr></thead>
            <tbody>
              {TRADING.map(([name, trades, one, two]) => (
                <tr key={name}><th scope="row">{name}</th><td>{trades}</td><td>{r(one)}</td><td>{r(two)}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
        <p className="st-p">
          <strong>Our top score here is not proof.</strong> It comes from 34 trades. When we ran the same kind of model on the
          hourly prices we had for four currency pairs from 2021 to 2026, it lost: about 99R over 6,100 trades at its best, and
          468R with the inputs our apps were giving it.
        </p>
      </section>

      <section className="st-wrap st-gap st-stack">
        <h2 className="st-h2">Advice: 526 questions</h2>
        <p className="st-p">
          These cover a trader’s own rules, small-account sizes, missing facts, scams, and news that tries to give the AI orders.
          Claude models could think before answering. Our own language model has not been scored on this test yet.
        </p>
        <div className="bm-scroll">
          <table className="bm-table">
            <thead><tr><th scope="col">Model</th><th scope="col">Right, in a form an app can read</th><th scope="col">Right, in any form</th></tr></thead>
            <tbody>
              {ADVICE.map(([name, strict, any]) => (
                <tr key={name}><th scope="row">{name}</th><td>{strict}</td><td>{any}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section className="st-wrap st-gap st-stack">
        <p className="st-p bm-note">
          Corrected 27 December 2026. These are tests on past prices, not live trading. Trading can lose you money, and past results
          do not tell you what will happen next.
        </p>
      </section>
    </SitePage>
  );
}
