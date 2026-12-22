// The public home page: what the app does, shown by a demo that refuses you.

import type { ReactNode } from "react";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { OrderDemo } from "../site/OrderDemo";
import { RuleDemo } from "../site/RuleDemo";
import { CODE_URL, SitePage } from "../site/SitePage";

const SAYINGS = [
  ["down 3% on the day and I am done", "Stop all trading for the day once the day is down 3%"],
  ["stop after two losses in a row for two hours", "Pause trading for 120 min after 2 losses in a row"],
  ["no more than 2 trades a day on gold", "On gold: at most 2 trades a day"],
  ["no trading 15 min around any news", "No entries within 15 min of any scheduled news"],
] as const;

const PARTS = [
  ["Signals", "Follow signal channels and set each one to off, ask me first, or automatic. Your rules still apply."],
  ["Scripts", "Write Pine Script, test it on past prices, and put it on your chart. Or install one somebody shared."],
  ["Strategies", "Build one without code and see how it would have done, costs included, before you let it trade."],
  ["Order flow", "See who was buying and who was selling inside each candle, with footprint and volume tools."],
  ["Price alerts", "Set one at a price, on a line you drew, or when an indicator crosses."],
  ["History and journal", "Every trade with your notes beside it, so you can see which habits cost you money."],
] as const;

export function LandingPage() {
  const { brand } = useApp();
  const site = siteOf(brand);
  const name = site.name;
  const open = brand.registration === "open";

  const start: [string, ReactNode][] = [
    ["Practise", "Trade pretend money on gold, currencies, indices and crypto."],
    ...(site.training
      ? [["Learn what you’re missing", <>Nine free training tracks, starting with risk. <Link to="/training">See the training</Link></>] as [string, ReactNode]]
      : []),
    ["Write your notes", "Two or three rules is plenty. You already know which ones."],
    ["Connect your MT5 account", "When you’re ready, and only if you want to. Find your broker, then enter your account number and password."],
  ];
  const questions: [string, ReactNode][] = [
    [
      "Do I need an account to try it?",
      `No. The charts and the practice account open without an email. ${open ? "Sign up" : `Ask ${name} for a login`} when you want your work on more than one device, or to connect a broker.`,
    ],
    ...(site.partners
      ? [[
          "What does it cost?",
          <>
            The software is free and the code is <a href={CODE_URL}>public</a>. Hosting is the part that costs money, so if
            you want us to run a branded version for your community, <Link to="/partners">that has a monthly price</Link>.
          </>,
        ] as [string, ReactNode]]
      : []),
    [
      `Can ${name} see my broker password?`,
      "No. The Android app connects straight to your broker. A web browser can’t, so on the web your encrypted connection passes through our server, which can’t read your password or your orders.",
    ],
    [
      "Do my rules cover trades I place in another app?",
      `No. They check orders placed through ${name}. If you open MT5 and place a trade there, ${name} can’t refuse it.`,
    ],
    ...(site.signal_free
      ? [["Do you sell signals?", `No. ${name} comes with no signal channels in it. You choose any you follow.`] as [string, ReactNode]]
      : []),
    [
      "Will it make me profitable?",
      `Nobody can promise that. ${name} holds you to the plan you wrote. Whether the plan is any good is still down to you, which is why practice comes first.`,
    ],
  ];

  return (
    <SitePage>
      <section className="st-hero">
        <div className="st-wrap st-top">
          <h1 className="st-h1">The note on your monitor, except it works.</h1>
          <div className="st-intro">
            <p className="st-lead">
              {name} is a charting and trading app for your own MT5 account. You write your trading rules in plain words, and
              it checks every order you place through it against them. Even the ones you place when you’re annoyed.
            </p>
            <div className="st-stack st-cta">
              <div className="st-row">
                <Link to="/chart" className="st-btn">
                  Open a free chart
                </Link>
                <Link to="/app" className="st-btn2">
                  Get the app
                </Link>
              </div>
              <p className="st-s st-soft">
                Live prices, no sign-up. Or <Link to="/paper">practise with pretend money</Link>.
              </p>
            </div>
          </div>
          <RuleDemo />
        </div>
      </section>

      <section className="st-wrap st-pad st-stack-wide">
        <h2 className="st-h2 st-w-title">Your broker keeps the money. {name} keeps your word.</h2>
        <ol className="st-thirds st-plainlist">
          <li>
            <div className="st-scene" aria-hidden="true">
              <span className="st-scene-buy">▲ Buy</span>
            </div>
            <h3 className="st-h3">You press the button</h3>
            <p className="st-p">
              On the chart, on your phone, or from a signal or strategy you switched on. It all goes the same way.
            </p>
          </li>
          <li>
            <div className="st-scene st-wall" aria-hidden="true">
              <span className="st-note st-hand st-scene-note">max 3 trades a day!</span>
            </div>
            <h3 className="st-h3">{name} reads your notes</h3>
            <p className="st-p">
              If the order breaks one, it stops there and you see which rule and why. No rules yet? Then nothing gets in your
              way. It never adds a stop or a target you didn’t ask for.
            </p>
          </li>
          <li>
            <div className="st-scene st-raised" aria-hidden="true">
              <span className="st-scene-fill">
                <strong>MT5 account</strong>
                <br />
                Buy 0.10 gold, filled
              </span>
            </div>
            <h3 className="st-h3">Your broker gets the order</h3>
            <p className="st-p">
              It goes to the MT5 account you already have. {name} never holds your money, and a new account can’t trade until
              you switch trading on.
            </p>
          </li>
        </ol>
      </section>

      <section className="st-yellow">
        <div className="st-wrap st-pad st-split st-middle">
          <div className="st-stack">
            <h2 className="st-hand st-shout">You can change your mind. Tomorrow.</h2>
            <p className="st-lead st-w50">
              You write rules when you’re calm. You want to delete them when you’re losing. So once a rule has settled in, any
              change to it waits a day. Making it stricter waits too.
            </p>
          </div>
          <div className="st-stack">
            <div className="st-day">
              <strong>The first 24 hours</strong>
              <div className="st-day-bar">
                <div className="free">Edit it or bin it as often as you like.</div>
              </div>
            </div>
            <div className="st-day">
              <strong>After that</strong>
              <div className="st-day-bar">
                <div>You ask</div>
                <div className="wait">24 hours. The old rule still counts.</div>
                <div className="open">It changes</div>
              </div>
              <p className="st-p">Cooled off by then? Press “Keep it as it is” and nothing changes.</p>
            </div>
          </div>
        </div>
      </section>

      <section className="st-wrap st-pad st-stack-wide">
        <div className="st-intro">
          <h2 className="st-h2 st-narrow">Say it how you’d say it.</h2>
          <p className="st-p">
            {name} turns your sentence into a rule it can check, and shows you what it understood before you add it. If it
            can’t read something, it tells you and helps you set it up.
          </p>
        </div>
        <dl className="st-says">
          {SAYINGS.map(([said, understood]) => (
            <div key={said}>
              <dt className="st-hand">{said}</dt>
              <dd>{understood}</dd>
            </div>
          ))}
        </dl>
      </section>

      <section className="st-night">
        <OrderDemo />
      </section>

      <section className="st-wrap st-pad st-stack-wide">
        <h2 className="st-h2">What else is in there.</h2>
        <dl className="st-thirds">
          {PARTS.map(([part, text]) => (
            <div key={part}>
              <dt className="st-h3">{part}</dt>
              <dd className="st-p">{text}</dd>
            </div>
          ))}
        </dl>
      </section>

      <section className="st-raised">
        <div className="st-wrap st-pad st-split">
          <div className="st-stack">
            <h2 className="st-h2">Start with money that isn’t real.</h2>
            <p className="st-lead st-w50">
              The practice account uses live prices, needs no email and never expires. Stay on it as long as you want.
            </p>
            <Link to="/paper" className="st-btn">
              Open the practice account
            </Link>
          </div>
          <ol className="st-list">
            {start.map(([step, text], i) => (
              <li key={step}>
                <span className="st-num">{i + 1}</span>
                <div>
                  <h3 className="st-h3">{step}</h3>
                  <p className="st-p">{text}</p>
                </div>
              </li>
            ))}
          </ol>
        </div>
      </section>

      <section className="st-wrap st-pad st-split">
        <div className="st-stack">
          <h2 className="st-h2">Good questions.</h2>
          <p className="st-p">
            On a phone or a computer? <Link to="/app">See which apps are ready</Link>.
          </p>
          {site.partners && (
            <p className="st-p">
              Run a trading community? <Link to="/partners">Put your own name on {name}</Link>.
            </p>
          )}
        </div>
        <div className="st-faq">
          {questions.map(([question, answer], i) => (
            <details key={question} open={i === 0}>
              <summary>{question}</summary>
              <p className="st-p">{answer}</p>
            </details>
          ))}
        </div>
      </section>
    </SitePage>
  );
}
