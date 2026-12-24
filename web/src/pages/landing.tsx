// The public home page: what the app does, with a limit you can try to break.
// Talyon's own page has its mark and pictures of the app; another brand's has
// the same words with drawn charts in their place.

import { useState, type ReactNode } from "react";
import { request } from "../api/http";
import { siteOf } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { useDark } from "../app/theme";
import { isHouse } from "../brand/house";
import { LimitDemo } from "../site/LimitDemo";
import { OrderDemo } from "../site/OrderDemo";
import { PlanTable } from "../site/PlanTable";
import { useDesktop } from "../site/downloads";
import { CODE_URL, Handset, Shot, SitePage } from "../site/SitePage";
import chartDraw from "../site/img/chart-draw.webp";
import chartFour from "../site/img/chart-four.webp";
import chartReplay from "../site/img/chart-replay.webp";
import chartTrade from "../site/img/chart-trade.webp";
import desk from "../site/img/desk.webp";
import mail from "../site/img/mail.webp";
import markDark from "../site/img/mark-dark.webp";
import markLight from "../site/img/mark-light.webp";
import phoneChart from "../site/img/phone-chart.webp";
import phoneSignals from "../site/img/phone-signals.webp";
import phoneTrades from "../site/img/phone-trades.webp";
import rulesRead from "../site/img/rules-read.webp";
import signals from "../site/img/signals.webp";
import { useLoad } from "../ui/ui";
import { offerDecoder } from "./partners";

const HABITS = [
  ["I jump straight back in after a loss", "No trading for 20 minutes after a stop out", "A loss makes the next trade feel urgent. Take 20 minutes first."],
  ["I keep going on a bad day", "Stop all trading for the day after 2 losses in a row", "Two losses in a row and you are done until tomorrow."],
  ["My trades creep up in size", "No trade risks more than 1% of the account", "The loss is worked out from your stop and your size, every time."],
  ["I take too many trades", "At most 2 trades a day", "You get two, so you wait for the good ones."],
  ["I get caught by the news", "No trading 15 min around any news", "New orders are refused until the announcement has passed."],
  ["I trade when I should be asleep", "Only trade between 8am and 5pm London", "Pick your hours. Outside them, new orders are refused."],
] as const;

const CHARTS = [
  ["Trade on the chart", "Your stop, your target and what each one is worth, drawn where they sit. Drag a line and the money changes with it.", chartTrade, 1125, "A close view of a Bitcoin trade on the chart: target plus 121 dollars, trade open, stop minus 41 dollars"],
  ["Mark it up", "Trend lines, zones, arrows, Fibonacci and notes. Your drawings are saved to your account.", chartDraw, 1125, "A gold chart marked up with a trend line, a zone, an arrow and a note"],
  ["Watch four at once", "Four markets in one window, each on its own timeframe.", chartFour, 1064, "Bitcoin, gold, euro and Ethereum charts in one window"],
  ["Play it back", "Go back in time and step through it one candle at a time, with practice buys and sells.", chartReplay, 1125, "An Ethereum chart in replay, with play, step, buy and sell buttons"],
] as const;

function Habits({ picture }: { picture: boolean }) {
  const [at, setAt] = useState(0);
  const [, rule, why] = HABITS[at]!;
  return (
    <section className={picture ? "st-dark st-mail" : "st-dark"}>
      {picture && <img src={mail} alt="" width={1700} height={1039} loading="lazy" decoding="async" />}
      <div className="st-wrap st-pad">
        <div className="st-habits">
          <h2 className="st-h2 st-h2-big">What usually catches you out?</h2>
          <div className="st-chips" role="group" aria-label="Pick a habit">
            {HABITS.map(([habit], i) => (
              <button key={habit} type="button" aria-pressed={i === at} onClick={() => setAt(i)}>
                {habit}
              </button>
            ))}
          </div>
          <div className="st-advice" aria-live="polite">
            <p className="st-p">Add this rule</p>
            <p className="st-quote">{rule}</p>
            <p className="st-p">{why}</p>
          </div>
        </div>
      </div>
    </section>
  );
}

function ChartTour() {
  const [at, setAt] = useState(0);
  const [, , src, height, alt] = CHARTS[at]!;
  return (
    <div className="st-wrap st-split is-picture">
      <div className="st-stack">
        <h2 className="st-h2">Charts built for placing trades</h2>
        <div className="st-tabs" role="group" aria-label="What the chart can do">
          {CHARTS.map(([name, text], i) => (
            <button key={name} type="button" aria-pressed={i === at} onClick={() => setAt(i)}>
              {name}
              {i === at && <span>{text}</span>}
            </button>
          ))}
        </div>
      </div>
      <Shot src={src} alt={alt} size={[1800, height]} />
    </div>
  );
}

function Plans() {
  const [offer] = useLoad(() => request("/v1/partners/plans", offerDecoder), []);
  const plans = offer.state === "ready" ? offer.value : null;
  return (
    <section className="st-wrap st-gap st-stack-wide" id="plans">
      <div className="st-intro">
        <div className="st-stack">
          <h2 className="st-h1">Traders pay nothing</h2>
          <p className="st-p">
            Every chart, every rule, the practice account and the training. Run a trading community? We can host it for you
            under your own name.
          </p>
        </div>
        <Link to="/chart" className="st-btn">
          Open a free chart
        </Link>
      </div>
      {plans && <PlanTable plans={plans.plans} billing="monthly" annualMonths={plans.annual_months} />}
      <div className="st-intro">
        <p className="st-p">
          {plans?.tax_note}
          {plans && plans.annual_months > 0 && plans.annual_months < 12 && ` Pay yearly and get 12 months for the price of ${plans.annual_months}.`}
        </p>
        <Link to="/partners" className="st-btn2">
          See what each plan includes
        </Link>
      </div>
    </section>
  );
}

export function LandingPage() {
  const { brand } = useApp();
  const dark = useDark();
  const site = siteOf(brand);
  const name = site.name;
  const house = isHouse(brand);
  const open = brand.registration === "open";
  const windows = useDesktop(house && site.package ? "windows" : null, site.app);

  const questions: [string, ReactNode][] = [
    ...(house
      ? [["Who else is using it?", `You’d be one of the first. ${name} is new, so we have no reviews to show you yet. Try it on the practice account and judge it for yourself.`] as [string, ReactNode]]
      : []),
    [
      "Do I need an account to try it?",
      `No. The charts and the practice account open without an email. ${open ? "Sign up" : `Ask ${name} for a login`} when you want your work on more than one device, or to connect a broker.`,
    ],
    [
      "Can you see my broker password?",
      <>
        No, and you can verify it yourself. Server-side broker login is disabled. In a normal browser tab, your password stays
        inside browser WebAssembly, is cleared immediately after login, and is never sent in an HTTP request — open your browser’s
        Network tab and you’ll only see the broker host/port and encrypted binary frames. Want zero relay at all? Use the{" "}
        <Link to="/app">desktop, Android, or Chrome installed app</Link> (direct TCP straight to your broker), run the local relay
        script on your own PC, or test first with a read-only investor password.
        {site.partners && (
          <>
            {" "}
            <a href={CODE_URL}>The wire protocol code is public</a>.
          </>
        )}
      </>,
    ],
    ["Will it place trades by itself?", "Only if you tell it to. For each signal channel you pick one: just show me, ask me first, or trade it for me. A strategy only trades once you switch it on."],
    [
      "Can a rule fail?",
      `Any software can. Rules check orders you place through ${name}, so they can’t stop a trade you open in another app. Think about keeping a stop at your broker as well.`,
    ],
    ["Do I have to change broker?", "You need a MetaTrader 5 account. Connect a demo account first to make sure yours works."],
    ...(site.signal_free
      ? [["Do you sell signals?", `No. ${name} comes with no signal channels in it. You choose any you follow.`] as [string, ReactNode]]
      : []),
    ["Is there an iPhone app?", <>Not yet. On an iPhone, open {name} in your browser. <Link to="/app">See what’s ready</Link>.</>],
    ...(site.partners
      ? [[
          "What’s the catch with free?",
          <>
            There isn’t one for traders. We charge for hosting: a trading community can pay us to run {name} under its own
            name. <a href={CODE_URL}>The code is public</a>, so you can check what it does.
          </>,
        ] as [string, ReactNode]]
      : []),
  ];

  return (
    <SitePage>
      <section className="st-wrap">
        <div className="st-hero">
          <div className="st-stack">
            <h1 className="st-h1">You set the limit. {name} holds you to it.</h1>
            <p className="st-lead">
              {name} is a {site.partners && "free "}trading desk for your MetaTrader 5 account. Write your rules in plain
              English. If an order breaks one, it isn’t placed.
            </p>
            <div className="st-row">
              <Link to="/chart" className="st-btn">
                Open a free chart
              </Link>
              {house ? (
                <a href="#rules" className="st-btn2">
                  Try to break a rule
                </a>
              ) : (
                <Link to="/app" className="st-btn2">
                  Get the app
                </Link>
              )}
            </div>
          </div>
          {house ? <img src={dark ? markDark : markLight} alt="" width={1000} height={981} fetchPriority="high" /> : <LimitDemo />}
        </div>
        {house && (
          <>
            <div className="st-wide st-desk">
              <Shot eager src={desk} size={[2000, 1250]} alt="The app showing Bitcoin with an open practice trade. The stop is marked with a loss of $41 and the target with a gain of $121." />
            </div>
            <div className="st-small">
              <Handset eager src={phoneChart} alt="The app on a phone, showing a Bitcoin chart with sell and buy buttons" />
            </div>
          </>
        )}
      </section>

      <section className="st-wrap st-gap" aria-label="How to start">
        <ol className="st-thirds">
          <li>
            <h2 className="st-h3">
              <span className="st-num">1</span>Connect your account
            </h2>
            <p className="st-p">
              Sign in with your MetaTrader 5 login, or skip it and use the practice account. Your MT5 password is never sent to
              us in a form we can read.
            </p>
          </li>
          <li>
            <h2 className="st-h3">
              <span className="st-num">2</span>Write your rules
            </h2>
            <p className="st-p">Say it the way you’d say it to a friend. {name} reads each rule back before you switch it on.</p>
          </li>
          <li>
            <h2 className="st-h3">
              <span className="st-num">3</span>Trade from the chart
            </h2>
            <p className="st-p">Drag your stop and target to where you want them. Your rules are checked before the order goes to your broker.</p>
          </li>
        </ol>
      </section>

      <section className="st-wrap" id="rules">
        {house && (
          <div className="st-gap st-split">
            <div className="st-stack">
              <h2 className="st-h2">Go on, try to break it</h2>
              <p className="st-p">
                This is a Bitcoin order on a $10,000 account. Pick your limit, then make the trade as big as you like.
              </p>
              <p className="st-p">
                In the app, this check runs before an order goes to your broker. It also covers how many trades you have open,
                losses in a row, your loss for the day and more.
              </p>
            </div>
            <LimitDemo />
          </div>
        )}
        <div className={house ? "st-gap st-split is-even st-middle" : "st-gap"}>
          <div className="st-stack">
            <blockquote className="st-quote">
              “Stop for the day after 2 losses in a row. Never risk more than 1% on a trade. No more than 3 trades open at once.
              Every trade must have a stop.”
            </blockquote>
            <p className="st-p">
              Type it like that. {name} turns it into rules and shows you what it understood, so you can put it right before
              anything is switched on.
            </p>
          </div>
          {house && <Shot src={rulesRead} size={[1120, 758]} alt="Each rule read back in plain words, with a switch beside it" />}
        </div>
      </section>

      <section className="st-wrap st-gap st-end st-split is-even st-middle">
        <div className="st-stack">
          <h2 className="st-h2">You can change your mind. Tomorrow.</h2>
          <p className="st-p">
            You write rules when you’re calm and want rid of them when you’re losing. So once a rule has settled in, any change
            to it waits a day. Making it stricter waits too.
          </p>
        </div>
        <div className="st-stack-wide">
          <div className="st-day">
            <strong>The first 24 hours</strong>
            <div className="st-day-bar">
              <div>Edit it or delete it as often as you like</div>
            </div>
          </div>
          <div className="st-day">
            <strong>After that</strong>
            <div className="st-day-bar">
              <div>You ask</div>
              <div className="wait">24 hours. The old rule still counts</div>
              <div>It changes</div>
            </div>
            <p className="st-p">Cooled off by then? Call it off and nothing changes.</p>
          </div>
        </div>
      </section>

      <Habits picture={house} />

      <section className="st-gap">{house ? <ChartTour /> : <OrderDemo />}</section>

      {house && (
        <section className="st-gap">
          <div className="st-band">
            <div className="st-wrap">
              <div className="st-stack">
                <h2 className="st-h2 st-h2-big">Your desk goes where you go</h2>
                <p className="st-lead">
                  Move your stop to breakeven, take part of the profit or close the trade, from wherever you are. Use your{" "}
                  {windows?.trading ? "browser, or the app for Android or Windows." : "browser or the Android app, or watch your account from the desktop app."}
                </p>
                <Link to="/app" className="st-btn">
                  Download the app
                </Link>
              </div>
              <div className="st-hands">
                <Handset src={phoneTrades} alt="Three open trades on a phone, with buttons to move the stop or close" />
                <div className="st-wide">
                  <Handset src={phoneChart} alt="A Bitcoin chart on a phone with sell and buy buttons" />
                </div>
              </div>
            </div>
          </div>
        </section>
      )}

      <section className={house ? "st-wrap st-gap st-split is-left st-middle" : "st-wrap st-gap"}>
        <div className="st-stack">
          <h2 className="st-h2">Signals still have to follow your rules</h2>
          <p className="st-p">Follow a channel and each call arrives with its entry, stop and targets written out.</p>
          <p className="st-p">
            For each channel you choose: just show me, ask me first, or trade it for me. Whichever you pick, your limits still
            apply.
          </p>
        </div>
        {house && (
          <div className="st-first">
            <div className="st-wide">
              <Shot src={signals} size={[1400, 1085]} alt="Signals from three example channels, each with entry, stop and targets" />
            </div>
            <div className="st-small">
              <Handset src={phoneSignals} alt="Signals from three example channels on a phone" />
            </div>
          </div>
        )}
      </section>

      {site.partners && <Plans />}

      <section className="st-wrap st-gap st-end st-split is-even">
        <div className="st-stack">
          <h2 className="st-h2">Never placed a trade? Start with pretend money.</h2>
          <p className="st-p">
            The practice account uses live prices, needs no email and never runs out. Find out what suits you before real money
            is involved.
          </p>
          {site.training && (
            <p className="st-p">
              Nine free training tracks take you through the rest, starting with how to protect your account.{" "}
              <Link to="/training">See the training</Link>.
            </p>
          )}
          <Link to="/paper" className="st-btn">
            Start practising
          </Link>
        </div>
        <div className="st-faq">
          <h2 className="st-h2 st-h2-small">Fair questions</h2>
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
