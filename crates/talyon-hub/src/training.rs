//! Unified Risk-First Trading Training Engine (`gd-hub`).
//!
//! - Mandatory Step 0 Safeguarding Gate ("Should You Be Trading?" — Risk & Vulnerability)
//!   must be cleared before unlocking trading courses, execution labs, or Replay challenges.
//! - 9 institutional curriculum tracks (preserving the original 5 Talyon tracks
//!   plus Order Flow Mastery, Prop Firm Survival, Pine Script v6 Lab, and Psychology/MAE-MFE).
//! - Server-side quiz, chart-drill, and Replay challenge grading (answer keys never leak).
//! - Journal-Driven Personalised Coach detecting losing UTC hours, low capture %, oversized
//!   risk, and rapid revenge-loss clusters directly from the member's closed trades.
//! - Staff per-brand Course & Lesson CMS merged cleanly into the catalogue.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::storage::{Connection, OptionalExtension, params, q};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainingQuizQuestion {
    pub id: String,
    pub prompt: String,
    pub options: Vec<String>,
    /// Correct option index (kept server-side, NEVER serialized to public/learner GET responses).
    #[serde(skip_serializing)]
    pub correct_index: usize,
    #[serde(skip_serializing)]
    pub explanation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainingLesson {
    pub id: String,
    pub title: String,
    pub minutes: u32,
    pub format: String, // "read" | "video" | "drill" | "pine" | "replay"
    pub summary: String,
    pub body_md: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drill_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starter_pine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainingTrack {
    pub id: String,
    pub slug: String,
    pub number: String,
    pub title: String,
    pub subtitle: String,
    pub free_public: bool,
    pub requires_risk_gate: bool,
    pub requires_risk_quiz: bool,
    pub est_minutes: u32,
    pub lessons: Vec<TrainingLesson>,
    pub quiz_id: String,
    pub quiz_pass_pct: u32,
    pub quiz_questions: Vec<TrainingQuizQuestion>,
    pub custom: bool,
    /// False for a draft, which only staff are sent.
    #[serde(default = "published_default")]
    pub published: bool,
}

fn published_default() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskGateAnswers {
    pub age_18_plus: bool,
    pub disposable_capital_only: bool,
    pub no_borrowed_or_debt_money: bool,
    pub not_relying_on_trading_for_bills: bool,
    pub accepts_high_risk_of_loss: bool,
    pub no_recent_gambling_or_emotional_distress: bool,
    pub commits_to_demo_before_live: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LearnerTrainingState {
    pub risk_status: String, // "not_started" | "hold" | "cleared"
    pub risk_reasons: Vec<String>,
    pub risk_updated_ms: i64,
    pub completed_lessons: Vec<String>,
    pub quiz_scores: serde_json::Map<String, Value>,
    pub drills_passed: serde_json::Map<String, Value>,
    pub certificates: Vec<Value>,
    pub streak_days: i64,
    pub last_active_day: String,
    pub readiness_score: u32,
}

pub fn uk_support_resources() -> Value {
    json!([
        {
            "name": "StepChange Debt Charity (UK)",
            "detail": "Free, confidential debt advice and practical plans.",
            "url": "https://www.stepchange.org/"
        },
        {
            "name": "Citizens Advice (UK)",
            "detail": "Free, independent guidance on money, bills, and financial pressure.",
            "url": "https://www.citizensadvice.org.uk/"
        },
        {
            "name": "National Debtline",
            "detail": "Free telephone and online debt support across Great Britain.",
            "url": "https://nationaldebtline.org/"
        },
        {
            "name": "Mind UK",
            "detail": "Mental health and emotional wellbeing support when stress feels heavy.",
            "url": "https://www.mind.org.uk/"
        }
    ])
}

/// Evaluate mandatory Step 0: "Should You Be Trading?" Safeguarding Assessment.
pub fn evaluate_risk_gate(a: &RiskGateAnswers) -> (&'static str, Vec<String>) {
    let mut reasons = Vec::new();
    if !a.age_18_plus {
        reasons.push("This training platform is strictly for adults aged 18 and over.".into());
    }
    if !a.disposable_capital_only {
        reasons.push("Only money you can afford to lose entirely should ever be risked in leveraged markets.".into());
    }
    if !a.no_borrowed_or_debt_money {
        reasons.push("Trading with borrowed funds, credit cards, or money needed for debt repayments puts you at severe financial risk.".into());
    }
    if !a.not_relying_on_trading_for_bills {
        reasons.push("Leveraged trading cannot be relied upon to pay rent, bills, or essential living costs.".into());
    }
    if !a.accepts_high_risk_of_loss {
        reasons.push(
            "You must understand that most retail CFD accounts lose money and losses are normal."
                .into(),
        );
    }
    if !a.no_recent_gambling_or_emotional_distress {
        reasons.push("When under emotional strain or impulse-trading pressure, stepping back protects both capital and wellbeing.".into());
    }
    if !a.commits_to_demo_before_live {
        reasons.push("Clear process and sizing discipline on demo/simulation first before risking real capital.".into());
    }

    if reasons.is_empty() {
        ("cleared", reasons)
    } else {
        ("hold", reasons)
    }
}

/// Canonical 9-track institutional curriculum (UK English, risk-first, zero hype).
pub fn builtin_tracks() -> Vec<TrainingTrack> {
    vec![
        TrainingTrack {
            id: "track:01-risk-foundation".into(),
            slug: "risk-foundation".into(),
            number: "01".into(),
            title: "Risk & Vulnerability Foundation".into(),
            subtitle: "Position sizing, stop losses, R-multiples, drawdown maths, and emotional discipline before risking a penny.".into(),
            free_public: true,
            requires_risk_gate: true,
            requires_risk_quiz: false,
            est_minutes: 45,
            lessons: vec![
                TrainingLesson {
                    id: "risk-01".into(),
                    title: "Why Risk Comes First".into(),
                    minutes: 6,
                    format: "read".into(),
                    summary: "Why survival beats win rate, and how professional desks measure downside before ever looking at targets.".into(),
                    body_md: "Every professional desk starts with one number: how much can be lost on this idea if the market proves us wrong? Entries are uncertain; your maximum loss is the only variable you control before clicking Buy or Sell.\n\n**Core rule:** Never open a trade without first defining the invalidation price (broker stop loss) and exact cash risk as a fixed percentage of equity (0.25% to 1.0%).".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "risk-02".into(),
                    title: "Risk Per Trade & Broker Stop Losses".into(),
                    minutes: 7,
                    format: "read".into(),
                    summary: "Why a mental stop is not a stop, and why percentage-of-equity sizing automatically protects you during losing runs.".into(),
                    body_md: "A stop loss kept only in your head fails at the exact moment you need it—during news spikes, connection drops, or emotional hesitation. Only a stop order held on the broker server is a real stop.\n\nSizing by **percentage of equity** shrinks your cash risk automatically during a drawdown and keeps a Gold (XAUUSD) trade directly comparable to EURUSD or BTCUSD.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "risk-03".into(),
                    title: "Exact Position Sizing (Always Round Down)".into(),
                    minutes: 8,
                    format: "read".into(),
                    summary: "How to convert equity, risk %, stop distance, and tick value into exact broker lot size—and when to skip a setup.".into(),
                    body_md: "**Formula:** `Lots = (Equity × Risk%) ÷ (Stop Distance in Ticks × Tick Value)`.\n\nAlways **floor (round down)** to the broker's volume step (typically 0.01 lots). If even 0.01 lots exceeds your risk limit, skip the setup—never tighten a logical stop just to force a trade.".into(),
                    video_url: None,
                    drill_id: Some("drill:risk-sizing".into()),
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "risk-04".into(),
                    title: "R-Multiples, Expectancy & Losing Streaks".into(),
                    minutes: 8,
                    format: "read".into(),
                    summary: "Understanding expectancy = (Win% × AvgWinR) − (Loss% × 1R) and why 6 losses in a row are mathematically normal.".into(),
                    body_md: "1R is your initial risked amount. A 40% win-rate method that averages +2.5R on winners produces `+0.40R` expectancy per trade, yet still has an ~87% chance of experiencing 6 consecutive losses within 100 trades.\n\nTest this yourself inside our free **Monte Carlo Risk-of-Ruin Simulator** in the Tools tab.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "risk-05".into(),
                    title: "Drawdown Asymmetry & Correlated Exposure".into(),
                    minutes: 8,
                    format: "read".into(),
                    summary: "Why a 50% drawdown requires a +100% gain to recover, and why XAUUSD + XAGUSD count as one combined risk.".into(),
                    body_md: "Recovery gain needed = `Loss ÷ (1 − Loss)`. Losing 10% takes +11.1% to recover; losing 50% takes +100%.\n\nBuying XAUUSD and XAGUSD at the same time—or stacking three entries at similar Gold prices—acts as one oversized trade. Cap combined open correlated risk strictly.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "risk-06".into(),
                    title: "Leverage, Margin & Emotional Circuit Breakers".into(),
                    minutes: 8,
                    format: "read".into(),
                    summary: "Separating broker leverage from actual trade risk, and setting hard daily loss limits before the session starts.".into(),
                    body_md: "High broker leverage (e.g. 1:500) does not force high risk—your **lot size × stop distance** determines risk. Leverage only lowers required margin, which tempts undisciplined traders to oversize.\n\nConfigure your daily loss limit and Arm/Disarm guardrails before every session so emotion cannot override your plan.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
            ],
            quiz_id: "quiz:risk_knowledge".into(),
            quiz_pass_pct: 90,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "rq1".into(),
                    prompt: "Your account equity is $8,000 and you risk 1% per trade. What is the most you plan to lose if the stop loss is hit?".into(),
                    options: vec!["$8".into(), "$80".into(), "$160".into(), "$800".into()],
                    correct_index: 1,
                    explanation: "1% of $8,000 is $80. Fixed percentage risk is set before entering.".into(),
                },
                TrainingQuizQuestion {
                    id: "rq2".into(),
                    prompt: "A stop loss you keep in your head protects you just as well as a stop order held on the broker server.".into(),
                    options: vec!["True".into(), "False".into()],
                    correct_index: 1,
                    explanation: "False. Gaps, connection drops, and hesitation defeat mental stops. Only a broker-held stop protects your account.".into(),
                },
                TrainingQuizQuestion {
                    id: "rq3".into(),
                    prompt: "Equity is $10,000 and you risk 1% ($100). You buy XAUUSD at 3,650.00 with SL at 3,640.00 ($1,000 per 1.00 lot). What lot size keeps risk at 1%?".into(),
                    options: vec!["0.01 lots".into(), "0.10 lots".into(), "0.25 lots".into(), "1.00 lot".into()],
                    correct_index: 1,
                    explanation: "$100 risk ÷ $1,000 per lot = 0.10 lots.".into(),
                },
                TrainingQuizQuestion {
                    id: "rq4".into(),
                    prompt: "Your sizing calculates 0.087 lots and the broker's volume step is 0.01 lots. What size should you trade?".into(),
                    options: vec!["0.08 lots".into(), "0.087 lots".into(), "0.09 lots".into(), "0.10 lots".into()],
                    correct_index: 0,
                    explanation: "Always round down (floor) to the broker volume step so you never exceed your risk limit.".into(),
                },
                TrainingQuizQuestion {
                    id: "rq5".into(),
                    prompt: "Your account falls by 50%. What percentage gain on the remaining balance is required to get back to breakeven?".into(),
                    options: vec!["50%".into(), "75%".into(), "100%".into(), "200%".into()],
                    correct_index: 2,
                    explanation: "0.5 ÷ (1 − 0.5) = 100%. You must double what remains—which is why small drawdowns are vital.".into(),
                },
            ],
            custom: false,
            published: true,
        },
        TrainingTrack {
            id: "track:02-trade-management".into(),
            slug: "trade-management".into(),
            number: "02".into(),
            title: "Trade Management & ATM Execution".into(),
            subtitle: "Multi-target scale-outs (TP1/TP2), Auto-Breakeven cushions, 5-mode trailing stops, and ATM strategy templates.".into(),
            free_public: false,
            requires_risk_gate: true,
            requires_risk_quiz: true,
            est_minutes: 35,
            lessons: vec![
                TrainingLesson {
                    id: "tm-01".into(),
                    title: "ATM Strategy Templates (Scalp, Intraday, Prop Safe)".into(),
                    minutes: 8,
                    format: "read".into(),
                    summary: "Eliminating post-entry hesitation by pre-binding Risk %, TP1/TP2 scale-outs, and Auto-BE before entry.".into(),
                    body_md: "An ATM (Advanced Trade Management) template attaches your full exit blueprint the millisecond you enter:\n\n- **Scalp 0.5%**: 1:2 target with Auto-BE at +1.0R (+1 pip cushion)\n- **Intraday 1%**: 50% closed at +1.5R TP1, 50% trailed to +3.0R TP2\n- **Prop Safe 0.25%**: Tight drawdown profile with Auto-BE at +0.8R and step-ratchet trailing.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "tm-02".into(),
                    title: "Play the Trade: Bar-by-Bar Replay Drill".into(),
                    minutes: 15,
                    format: "replay".into(),
                    summary: "Step candle-by-candle through a real London Open Gold expansion, size your ATM order, and manage partials without seeing future candles.".into(),
                    body_md: "Launch the interactive **Bar-by-Bar Replay Simulator** below. Place a simulated order with a valid Stop Loss (`<= 1%` risk) and Take Profit, advance bar-by-bar, move to Breakeven once +1R prints, and earn a Passing Execution Grade.".into(),
                    video_url: None,
                    drill_id: Some("replay:gold-london-open".into()),
                    starter_pine: None,
                },
            ],
            quiz_id: "quiz:trade_management".into(),
            quiz_pass_pct: 80,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "tmq1".into(),
                    prompt: "Why do institutional desks add a small cushion (e.g. +1 to +2 pips) when moving a stop to breakeven?".into(),
                    options: vec![
                        "To cover broker spread and commission so a BE hit does not finish negative".into(),
                        "To widen risk beyond 1R".into(),
                        "To cancel take-profit orders".into(),
                    ],
                    correct_index: 0,
                    explanation: "Spread and commission turn an exact-entry stop into a tiny loss; a +1–2 pip cushion keeps breakeven genuinely flat.".into(),
                },
                TrainingQuizQuestion {
                    id: "tmq2".into(),
                    prompt: "When using a split-target ATM (50% TP1 at 1.5R, 50% TP2 at 3.0R), what is your blended full-target R-multiple?".into(),
                    options: vec!["1.50R".into(), "2.25R".into(), "3.00R".into()],
                    correct_index: 1,
                    explanation: "(0.5 × 1.5R) + (0.5 × 3.0R) = 2.25R blended reward while banking risk early.".into(),
                },
            ],
            custom: false,
            published: true,
        },
        TrainingTrack {
            id: "track:03-charting-structure".into(),
            slug: "charting-structure".into(),
            number: "03".into(),
            title: "Multi-Timeframe Charting & Market Structure".into(),
            subtitle: "HH/HL trends, BOS & CHoCH shifts, liquidity sweeps, Fair Value Gaps, PDH/PDL levels, and 2×2 linked layouts.".into(),
            free_public: false,
            requires_risk_gate: true,
            requires_risk_quiz: true,
            est_minutes: 40,
            lessons: vec![
                TrainingLesson {
                    id: "cs-01".into(),
                    title: "Top-Down Alignment: H4 Narrative to M15 Execution".into(),
                    minutes: 10,
                    format: "read".into(),
                    summary: "Using 2-Split and 1+2 linked workspaces to keep higher-timeframe PDH/PDL and structure visible while timing M5/M15 entries.".into(),
                    body_md: "Never zoom into M1 without knowing where price sits inside the H4 and Daily range. Use the **1+2 Linked Layout** in the Chart Terminal: H4 structure on the left, M15 setup top-right, and M5 trigger bottom-right.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "cs-02".into(),
                    title: "Chart Drill: Mark the Structure Invalidation & Liquidity Sweep".into(),
                    minutes: 15,
                    format: "drill".into(),
                    summary: "Hands-on interactive UnifiedChart drill: identify the exact BOS invalidation level on XAUUSD H1 candles.".into(),
                    body_md: "Use the interactive chart drill below to mark the key swing invalidation level where bullish structure shifts bearish (CHoCH/BOS). Submit your level for immediate tolerance grading.".into(),
                    video_url: None,
                    drill_id: Some("drill:xauusd-bos".into()),
                    starter_pine: None,
                },
            ],
            quiz_id: "quiz:charting_structure".into(),
            quiz_pass_pct: 80,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "csq1".into(),
                    prompt: "In an uptrend (HH + HL), what confirms a structural Change of Character (CHoCH) to bearish?".into(),
                    options: vec![
                        "A single red wick inside the previous candle".into(),
                        "A clean candle close below the last protected Higher Low (HL)".into(),
                        "RSI crossing 50".into(),
                    ],
                    correct_index: 1,
                    explanation: "Protected swing lows anchor uptrend structure; a decisive close below the last HL signals structural shift.".into(),
                },
            ],
            custom: false,
            published: true,
        },
        TrainingTrack {
            id: "track:04-broker-mechanics".into(),
            slug: "broker-mechanics".into(),
            number: "04".into(),
            title: "MT5, FIX 4.4 & cTrader Execution Mechanics".into(),
            subtitle: "Bid/Ask spread mechanics, rollover widening, zero-trust onboarding, single-writer leases, and avoiding execution errors.".into(),
            free_public: false,
            requires_risk_gate: true,
            requires_risk_quiz: true,
            est_minutes: 30,
            lessons: vec![
                TrainingLesson {
                    id: "bm-01".into(),
                    title: "Bid vs Ask, Spread Expansion & Rollover Traps".into(),
                    minutes: 10,
                    format: "read".into(),
                    summary: "Why Buy orders fill on Ask, Sell stops trigger on Ask, and why 21:55–22:15 UTC rollover stops out tight trades.".into(),
                    body_md: "Charts plot the **Bid** price by default. Buy orders open at the **Ask** and close at the **Bid**; Sell orders open at the **Bid** and close at the **Ask**. During 22:00 UTC daily rollover or Tier-1 news, spreads can widen 5×–10× and trigger tight Sell stops even when the Bid candle never visually touched your line.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "bm-02".into(),
                    title: "Connecting MT5, FIX API & cTrader Safely (Zero-Trust)".into(),
                    minutes: 10,
                    format: "read".into(),
                    summary: "How single-device execution leases prevent duplicate orders and why broker passwords never touch the Hub database.".into(),
                    body_md: "Link your MT5, FIX 4.4/5.0, or cTrader Open API account ID on `/account` with zero stored passwords. Only one armed session holds the execution lease at any instant, protecting you against accidental double fills across phone and browser.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
            ],
            quiz_id: "quiz:broker_mechanics".into(),
            quiz_pass_pct: 80,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "bmq1".into(),
                    prompt: "You hold a Sell position with a Stop Loss at 3660.00. Which price triggers your Stop Loss?".into(),
                    options: vec!["The Bid price reaching 3660.00".into(), "The Ask price reaching 3660.00".into(), "The mid price".into()],
                    correct_index: 1,
                    explanation: "Closing a Sell requires buying back at the Ask price, so wide spreads can trigger Sell stops before the Bid chart prints the level.".into(),
                },
            ],
            custom: false,
            published: true,
        },
        TrainingTrack {
            id: "track:05-gold-fundamentals".into(),
            slug: "gold-fundamentals".into(),
            number: "05".into(),
            title: "Gold (XAUUSD) & Session Playbooks".into(),
            subtitle: "London Open & NY Overlap liquidity windows, US real yields & DXY drivers, and high-impact news blackout discipline.".into(),
            free_public: false,
            requires_risk_gate: true,
            requires_risk_quiz: true,
            est_minutes: 35,
            lessons: vec![
                TrainingLesson {
                    id: "gf-01".into(),
                    title: "Gold Session Anatomy: Asia Range → London Sweep → NY Expansion".into(),
                    minutes: 12,
                    format: "read".into(),
                    summary: "Why Gold consolidates in Asia, hunts liquidity around 07:00–09:00 UTC London Open, and trends hardest during 12:30–16:00 UTC NY Overlap.".into(),
                    body_md: "Gold is deeply session-driven. Tight Asia ranges often establish liquidity pools above Asia High and below Asia Low. Waiting for London or NY Overlap volume instead of forcing entries at 02:00 UTC drastically improves expectancy.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "gf-02".into(),
                    title: "Macro Drivers: US Real Yields, CPI, NFP & FOMC Blackouts".into(),
                    minutes: 10,
                    format: "read".into(),
                    summary: "How US 10Y real yields move XAUUSD and why PropGuard news blackout windows prevent slippage blowouts.".into(),
                    body_md: "Rising US real yields and a surging US Dollar typically pressure Gold, while dovish rate expectations fuel expansion. Use the built-in economic calendar and PropGuard news blackout window (±5 minutes around CPI/NFP/FOMC) to avoid unpredictable slippage.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
            ],
            quiz_id: "quiz:gold_fundamentals".into(),
            quiz_pass_pct: 80,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "gfq1".into(),
                    prompt: "Which UTC window typically carries peak liquidity and tightest spreads for XAUUSD?".into(),
                    options: vec!["21:30–23:00 UTC rollover".into(), "12:30–16:00 UTC London/NY overlap".into(), "02:00–04:00 UTC late Asia".into()],
                    correct_index: 1,
                    explanation: "London/New York overlap combines European and US institutional order flow for maximum liquidity.".into(),
                },
            ],
            custom: false,
            published: true,
        },
        TrainingTrack {
            id: "track:06-orderflow-mastery".into(),
            slug: "orderflow-mastery".into(),
            number: "06".into(),
            title: "Order Flow Mastery (Footprint, TPO & SuperDOM)".into(),
            subtitle: "Reading Bid×Ask clusters, 300% diagonal imbalances, absorption at PDH/PDL, TPO Value Area (VAH/POC/VAL), and DOM execution.".into(),
            free_public: false,
            requires_risk_gate: true,
            requires_risk_quiz: true,
            est_minutes: 40,
            lessons: vec![
                TrainingLesson {
                    id: "of-01".into(),
                    title: "Footprint Bid×Ask Clusters & 300% Diagonal Imbalances".into(),
                    minutes: 12,
                    format: "read".into(),
                    summary: "Looking inside the candle: spotting aggressive buyers lifting the Ask vs passive absorption stalling a breakout.".into(),
                    body_md: "Switch the Chart Terminal style to **Footprint (Bid×Ask)**. Each price row compares aggressive market sellers (Bid) against aggressive market buyers (Ask) diagonally. Stacked **300%+ buy imbalances** breaking out of a range confirm real participation; heavy buying volume at a high that fails to advance signals **passive absorption**.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "of-02".into(),
                    title: "TPO Market Profile (POC, VAH, VAL) & Clickable SuperDOM".into(),
                    minutes: 14,
                    format: "read".into(),
                    summary: "Trading Value Area rotations, Point of Control magnets, and distinguishing L2 Exchange feeds from Tick Estimates.".into(),
                    body_md: "The **70% Value Area (VAL to VAH)** represents fair value where the market spent most of its time; **POC** is peak acceptance. Always verify the SuperDOM provenance badge (`L2 Exchange` vs `Tick Est.`) before leaning on resting depth.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
            ],
            quiz_id: "quiz:orderflow_mastery".into(),
            quiz_pass_pct: 80,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "ofq1".into(),
                    prompt: "In a Footprint chart, heavy positive delta at resistance with price failing to make a new high usually indicates:".into(),
                    options: vec![
                        "Guaranteed breakout continuation".into(),
                        "Passive limit sellers absorbing aggressive market buyers".into(),
                        "Zero liquidity".into(),
                    ],
                    correct_index: 1,
                    explanation: "When aggressive market buys hit a wall of passive limit offers without advancing price, absorption often precedes a reversal.".into(),
                },
            ],
            custom: false,
            published: true,
        },
        TrainingTrack {
            id: "track:07-prop-survival".into(),
            slug: "prop-survival".into(),
            number: "07".into(),
            title: "Prop Firm Survival & Drawdown Engineering".into(),
            subtitle: "Static vs Trailing Equity Drawdown, daily loss buffers, consistency rules, and configuring PropGuard hard locks.".into(),
            free_public: false,
            requires_risk_gate: true,
            requires_risk_quiz: true,
            est_minutes: 30,
            lessons: vec![
                TrainingLesson {
                    id: "pf-01".into(),
                    title: "Static vs Trailing Equity Drawdown — The Hidden Blowout Trap".into(),
                    minutes: 12,
                    format: "read".into(),
                    summary: "Why unrealized floating profit raises a Trailing Equity floor and turns a normal pullback into an account breach.".into(),
                    body_md: "On a **Trailing Equity** evaluation, letting a +3% floating winner retrace back to breakeven consumes 3% of your permanent trailing drawdown buffer! Risking **0.25% to 0.50%** (our built-in `Prop Safe 0.25%` ATM preset) and locking in partials prevents floating-equity traps.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "pf-02".into(),
                    title: "Configuring Account Guardian (PropGuard) Hard Blocks".into(),
                    minutes: 10,
                    format: "read".into(),
                    summary: "Setting FTMO, FundedNext, The5ers, or Trailing Eval presets so the engine physically blocks rule-breaking orders.".into(),
                    body_md: "Select your firm preset in Account Guardian so `gd-propguard` computes remaining daily and total drawdown headroom before every single order and refuses any trade that risks breaching your firm's hard limit.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
            ],
            quiz_id: "quiz:prop_survival".into(),
            quiz_pass_pct: 80,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "pfq1".into(),
                    prompt: "On an evaluation with a 4% daily loss limit, you are already down 3.2% today. What is the safest action?".into(),
                    options: vec![
                        "Double lot size to win it back before New York close".into(),
                        "Stop trading for the day—0.8% headroom leaves no safe margin for spread or slippage".into(),
                        "Remove stop losses so you cannot be stopped out".into(),
                    ],
                    correct_index: 1,
                    explanation: "Preserving the account for tomorrow always beats forcing low-margin recovery trades near a daily limit.".into(),
                },
            ],
            custom: false,
            published: true,
        },
        TrainingTrack {
            id: "track:08-pine-script-lab".into(),
            slug: "pine-script-lab".into(),
            number: "08".into(),
            title: "Pine Script v4/v5/v6 Strategy Lab".into(),
            subtitle: "Write, plot, backtest, and deploy custom indicators, lower oscillator panes, and live Entry::Pine Alert strategies.".into(),
            free_public: false,
            requires_risk_gate: true,
            requires_risk_quiz: true,
            est_minutes: 45,
            lessons: vec![
                TrainingLesson {
                    id: "ps-01".into(),
                    title: "Hands-On Lab: Build & Plot an EMA 20/50 Trend Overlay".into(),
                    minutes: 15,
                    format: "pine".into(),
                    summary: "Edit and run a real Pine Script v6 indicator directly on live candles inside the lesson.".into(),
                    body_md: "Use the live **Pine Script Lab** below to compile and apply a dual-EMA trend filter (`overlay=true`). Modify the fast/slow lengths, inspect plots directly on the chart, and verify zero compile errors.".into(),
                    video_url: None,
                    drill_id: Some("pine:ema-crossover".into()),
                    starter_pine: Some("//@version=6\nindicator(\"Training EMA Trend\", overlay=true)\nfast = ta.ema(close, 20)\nslow = ta.ema(close, 50)\nplot(fast, \"EMA 20\", color=#38bdf8)\nplot(slow, \"EMA 50\", color=#f59e0b)\n".into()),
                },
                TrainingLesson {
                    id: "ps-02".into(),
                    title: "Hands-On Lab: Separate Lower RSI Oscillator & Backtesting".into(),
                    minutes: 15,
                    format: "pine".into(),
                    summary: "Build an `overlay=false` momentum oscillator rendered in its own lower pane, then backtest a disciplined strategy.".into(),
                    body_md: "Set `overlay=false` to render oscillators cleanly beneath price with `hline(70)` and `hline(30)`. Remember: backtest over at least 200+ bars across multiple market regimes before ever deploying live Alert rules.".into(),
                    video_url: None,
                    drill_id: Some("pine:rsi-pane".into()),
                    starter_pine: Some("//@version=6\nindicator(\"Training RSI Pane\", overlay=false)\nr = ta.rsi(close, 14)\nplot(r, \"RSI 14\", color=#c084fc)\nhline(70, \"Overbought\", color=#ef4444)\nhline(30, \"Oversold\", color=#10b981)\n".into()),
                },
            ],
            quiz_id: "quiz:pine_script_lab".into(),
            quiz_pass_pct: 80,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "psq1".into(),
                    prompt: "Which header option renders a Pine Script indicator in its own separate lower sub-pane instead of on top of price candles?".into(),
                    options: vec!["overlay=true".into(), "overlay=false".into(), "scale=price".into()],
                    correct_index: 1,
                    explanation: "`overlay=false` places oscillators like RSI or MACD cleanly in a dedicated lower sub-pane.".into(),
                },
            ],
            custom: false,
            published: true,
        },
        TrainingTrack {
            id: "track:09-psychology-review".into(),
            slug: "psychology-review".into(),
            number: "09".into(),
            title: "Psychology, Execution Quality & Trade Review".into(),
            subtitle: "Using MAE/MFE Capture %, UTC Session Heatmaps, and weekly journal debriefs to eliminate costly behavioural leaks.".into(),
            free_public: false,
            requires_risk_gate: true,
            requires_risk_quiz: true,
            est_minutes: 35,
            lessons: vec![
                TrainingLesson {
                    id: "pr-01".into(),
                    title: "MAE/MFE Capture % & Stopping Revenge-Trade Clusters".into(),
                    minutes: 12,
                    format: "read".into(),
                    summary: "Reading your own Execution Analytics heatmap to lock losing hours and let winners capture full planned R.".into(),
                    body_md: "Most traders do not have an entry problem—they have an **hour-of-day** or **early-exit** leak. Review your 24-hour UTC Session Heatmap weekly: lock out any UTC hour with consistent negative expectancy, and compare your realized exit against MFE (Maximum Favourable Excursion) to see if fear is cutting winners at 40% of target.".into(),
                    video_url: None,
                    drill_id: None,
                    starter_pine: None,
                },
                TrainingLesson {
                    id: "pr-02".into(),
                    title: "Graduation Replay Challenge: Prove Discipline for Readiness Certificate".into(),
                    minutes: 15,
                    format: "replay".into(),
                    summary: "Complete a disciplined bar-by-bar simulation with <= 1% risk, mandatory broker SL/TP, and clean execution to earn your verified Readiness Certificate.".into(),
                    body_md: "Pass the final **Play the Trade** graduation challenge below to unlock your verifiable **Trading Readiness Certificate** recorded to your profile.".into(),
                    video_url: None,
                    drill_id: Some("replay:graduation-challenge".into()),
                    starter_pine: None,
                },
            ],
            quiz_id: "quiz:psychology_review".into(),
            quiz_pass_pct: 80,
            quiz_questions: vec![
                TrainingQuizQuestion {
                    id: "prq1".into(),
                    prompt: "Your Execution Quality heatmap shows 3 consecutive weeks of losses between 01:00 and 04:00 UTC. What is the highest-leverage adjustment?".into(),
                    options: vec![
                        "Trade double size during 01:00–04:00 UTC to force profitability".into(),
                        "Lock out 01:00–04:00 UTC in your session rules and focus on your highest-expectancy session".into(),
                        "Stop keeping a trade journal".into(),
                    ],
                    correct_index: 1,
                    explanation: "Eliminating documented losing hours is often the fastest way to improve net expectancy without changing entries.".into(),
                },
            ],
            custom: false,
            published: true,
        },
    ]
}

/// Merge built-in 9 tracks with any custom CMS courses created by this brand's staff.
pub fn catalogue_for_tenant(
    c: &Connection,
    tenant_id: &str,
    include_unpublished: bool,
) -> crate::storage::Result<Vec<TrainingTrack>> {
    let mut tracks = builtin_tracks();
    if let Some(sq) = c.sqlite() {
        let mut stmt = sq
            .prepare(
                "SELECT id, title, summary, sort_order, published, payload_json
                 FROM training_cms_courses
                 WHERE tenant_id = ?1 AND (?2 = 1 OR published = 1)
                 ORDER BY sort_order ASC, id ASC",
            )
            .map_err(crate::storage::sqlite::error)?;
        let rows = stmt
            .query_map(
                rusqlite::params![tenant_id, if include_unpublished { 1i64 } else { 0i64 }],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                },
            )
            .map_err(crate::storage::sqlite::error)?;
        for row in rows {
            let (id, title, summary, sort_order, published, payload_str) =
                row.map_err(crate::storage::sqlite::error)?;
            let payload: Value = serde_json::from_str(&payload_str).unwrap_or_else(|_| json!({}));
            let lessons: Vec<TrainingLesson> = serde_json::from_value(
                payload.get("lessons").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            let slug = id.trim_start_matches("custom:").to_string();
            let est_minutes = lessons.iter().map(|l| l.minutes).sum::<u32>().max(10);
            tracks.push(TrainingTrack {
                id,
                slug,
                number: format!("{:02}", sort_order.clamp(10, 99)),
                title,
                subtitle: summary,
                free_public: payload
                    .get("free_public")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                requires_risk_gate: true,
                requires_risk_quiz: payload
                    .get("requires_risk_quiz")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                est_minutes,
                lessons,
                quiz_id: String::new(),
                quiz_pass_pct: 80,
                quiz_questions: Vec::new(),
                custom: true,
                published: published != 0,
            });
        }
    }
    Ok(tracks)
}

pub fn load_state(c: &Connection, user_id: i64) -> crate::storage::Result<LearnerTrainingState> {
    let row = c
        .query_row(
            q(
                "SELECT risk_status, risk_reasons, risk_updated_ms, completed_json, quizzes_json, drills_json, certs_json, streak_days, last_active_day
                 FROM training_states WHERE user_id = ?1",
                "SELECT VALUE [risk_status, risk_reasons, risk_updated_ms, completed_json, quizzes_json, drills_json, certs_json, streak_days, last_active_day]
                 FROM training_states WHERE user_id = $p1 LIMIT 1",
            ),
            [user_id],
            |r| {
                let risk_status: String = r.get(0)?;
                let risk_reasons: Vec<String> = serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default();
                let risk_updated_ms: i64 = r.get(2)?;
                let completed_lessons: Vec<String> = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
                let quiz_scores: serde_json::Map<String, Value> = serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default();
                let drills_passed: serde_json::Map<String, Value> = serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default();
                let certificates: Vec<Value> = serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
                let streak_days: i64 = r.get(7)?;
                let last_active_day: String = r.get(8)?;
                Ok(LearnerTrainingState {
                    risk_status,
                    risk_reasons,
                    risk_updated_ms,
                    completed_lessons,
                    quiz_scores,
                    drills_passed,
                    certificates,
                    streak_days,
                    last_active_day,
                    readiness_score: 0,
                })
            },
        )
        .optional()?;
    let mut st = row.unwrap_or(LearnerTrainingState {
        risk_status: "not_started".into(),
        risk_reasons: Vec::new(),
        risk_updated_ms: 0,
        completed_lessons: Vec::new(),
        quiz_scores: serde_json::Map::new(),
        drills_passed: serde_json::Map::new(),
        certificates: Vec::new(),
        streak_days: 0,
        last_active_day: String::new(),
        readiness_score: 0,
    });
    st.readiness_score = compute_readiness_score(&st);
    Ok(st)
}

pub fn compute_readiness_score(st: &LearnerTrainingState) -> u32 {
    let mut score = 0u32;
    if st.risk_status == "cleared" {
        score += 20;
    }
    if st
        .quiz_scores
        .get("quiz:risk_knowledge")
        .and_then(|v| v.get("passed"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        score += 25;
    }
    score += (st.completed_lessons.len() as u32 * 2).min(30);
    score += (st.drills_passed.len() as u32 * 7).min(25);
    score.min(100)
}

fn utc_day_string(now_ms: i64) -> String {
    let days = now_ms / 86_400_000;
    format!("d-{days}")
}

pub fn touch_streak(st: &mut LearnerTrainingState, now_ms: i64) {
    let today = utc_day_string(now_ms);
    if st.last_active_day == today {
        return;
    }
    let yesterday = utc_day_string(now_ms - 86_400_000);
    if st.last_active_day == yesterday {
        st.streak_days += 1;
    } else {
        st.streak_days = 1;
    }
    st.last_active_day = today;
}

pub fn save_state(
    c: &Connection,
    tenant_id: &str,
    user_id: i64,
    st: &LearnerTrainingState,
    now_ms: i64,
) -> crate::storage::Result<()> {
    let reasons = serde_json::to_string(&st.risk_reasons).unwrap_or_else(|_| "[]".into());
    let completed = serde_json::to_string(&st.completed_lessons).unwrap_or_else(|_| "[]".into());
    let quizzes = serde_json::to_string(&st.quiz_scores).unwrap_or_else(|_| "{}".into());
    let drills = serde_json::to_string(&st.drills_passed).unwrap_or_else(|_| "{}".into());
    let certs = serde_json::to_string(&st.certificates).unwrap_or_else(|_| "[]".into());

    c.execute(
        q(
            "INSERT INTO training_states
                (user_id, tenant_id, risk_status, risk_reasons, risk_updated_ms, completed_json, quizzes_json, drills_json, certs_json, streak_days, last_active_day, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(user_id) DO UPDATE SET
                risk_status = ?3, risk_reasons = ?4, risk_updated_ms = ?5,
                completed_json = ?6, quizzes_json = ?7, drills_json = ?8, certs_json = ?9,
                streak_days = ?10, last_active_day = ?11, updated_ms = ?12",
            "LET $r = (SELECT VALUE id FROM training_states WHERE user_id = $p1)[0];
             IF $r = NONE {
                CREATE training_states SET
                    user_id = $p1, tenant_id = $p2, risk_status = $p3, risk_reasons = $p4,
                    risk_updated_ms = $p5, completed_json = $p6, quizzes_json = $p7,
                    drills_json = $p8, certs_json = $p9, streak_days = $p10,
                    last_active_day = $p11, updated_ms = $p12
             } ELSE {
                UPDATE $r SET
                    risk_status = $p3, risk_reasons = $p4, risk_updated_ms = $p5,
                    completed_json = $p6, quizzes_json = $p7, drills_json = $p8,
                    certs_json = $p9, streak_days = $p10, last_active_day = $p11, updated_ms = $p12
             }",
        ),
        params![
            user_id,
            tenant_id,
            st.risk_status,
            reasons,
            st.risk_updated_ms,
            completed,
            quizzes,
            drills,
            certs,
            st.streak_days,
            st.last_active_day,
            now_ms
        ],
    )?;
    Ok(())
}

/// Journal-Driven Personalised Coach: analyses the caller's own closed trades and
/// prescribes exact Training tracks & drills to fix concrete behavioural leaks.
pub fn build_personalised_coach(
    c: &Connection,
    user_id: i64,
    st: &LearnerTrainingState,
) -> crate::storage::Result<Value> {
    let mut recommendations: Vec<Value> = Vec::new();
    let mut analyzed_trades = 0i64;
    let mut losing_hours: Vec<u32> = Vec::new();
    let mut early_exit_count = 0i64;
    let mut winner_with_tp = 0i64;
    let mut revenge_clusters = 0i64;

    if st.risk_status != "cleared" {
        recommendations.push(json!({
            "priority": "critical",
            "title": "Complete Step 0: Should You Be Trading?",
            "reason": "Clear the mandatory Risk & Vulnerability foundation check first before unlocking execution tracks.",
            "track_slug": "risk-foundation",
            "action_label": "Start Risk Check"
        }));
    }

    if let Some(sq) = c.sqlite() {
        let mut stmt = sq
            .prepare(
                "SELECT side, profit, opened_ms, closed_ms, open_price, close_price, stop_loss, take_profit
                 FROM journal_entries
                 WHERE user_id = ?1 AND closed_ms IS NOT NULL AND profit IS NOT NULL
                 ORDER BY closed_ms DESC LIMIT 120",
            )
            .map_err(crate::storage::sqlite::error)?;
        let rows = stmt
            .query_map([user_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<f64>>(4)?,
                    r.get::<_, Option<f64>>(5)?,
                    r.get::<_, Option<f64>>(6)?,
                    r.get::<_, Option<f64>>(7)?,
                ))
            })
            .map_err(crate::storage::sqlite::error)?;

        let mut hour_stats = [(0i64, 0i64, 0.0f64); 24]; // (trades, wins, net)
        let mut last_loss_close_ms: Option<i64> = None;

        for row in rows {
            let (side, profit, opened_ms, closed_ms, open_px, close_px, _sl_px, tp_px) =
                row.map_err(crate::storage::sqlite::error)?;
            analyzed_trades += 1;
            let h = (((opened_ms / 3_600_000) % 24) + 24) as usize % 24;
            hour_stats[h].0 += 1;
            hour_stats[h].2 += profit;
            if profit > 0.0 {
                hour_stats[h].1 += 1;
                if let (Some(op), Some(cp), Some(tp)) = (open_px, close_px, tp_px) {
                    let sign = if side == "sell" { -1.0 } else { 1.0 };
                    let planned = (tp - op) * sign;
                    let realized = (cp - op) * sign;
                    if planned > 1e-6 && realized > 0.0 {
                        winner_with_tp += 1;
                        if realized / planned < 0.48 {
                            early_exit_count += 1;
                        }
                    }
                }
            } else if profit < 0.0 {
                if let Some(prev_ms) = last_loss_close_ms {
                    if (prev_ms - closed_ms).abs() <= 15 * 60_000 {
                        revenge_clusters += 1;
                    }
                }
                last_loss_close_ms = Some(closed_ms);
            }
        }

        for (h, (cnt, wins, net)) in hour_stats.iter().enumerate() {
            if *cnt >= 3 && *net < 0.0 && (*wins as f64 / *cnt as f64) < 0.42 {
                losing_hours.push(h as u32);
            }
        }
    }

    if !losing_hours.is_empty() {
        let hrs: Vec<String> = losing_hours
            .iter()
            .map(|h| format!("{h:02}:00 UTC"))
            .collect();
        recommendations.push(json!({
            "priority": "high",
            "title": format!("Losing session hours detected ({})", hrs.join(", ")),
            "reason": "Your journal shows repeated losses during low-edge UTC hours. Review Gold Session Anatomy and lock weak hours in PropGuard.",
            "track_slug": "gold-fundamentals",
            "action_label": "Study Session Playbooks"
        }));
    }

    if winner_with_tp >= 3 && (early_exit_count as f64 / winner_with_tp as f64) >= 0.45 {
        recommendations.push(json!({
            "priority": "high",
            "title": "Cutting winners early (< 48% of planned TP)",
            "reason": "Nearly half your winning trades closed far short of planned Take Profit. Practise ATM split scale-outs and Auto-BE inside the Bar-by-Bar Replay Drill.",
            "track_slug": "trade-management",
            "action_label": "Run Replay Drill"
        }));
    }

    if revenge_clusters >= 2 {
        recommendations.push(json!({
            "priority": "high",
            "title": format!("Rapid re-entry loss clusters ({revenge_clusters} detected)"),
            "reason": "Multiple losses closed within 15 minutes of each other suggest emotional re-entries. Review Emotional Circuit Breakers and daily loss lockouts.",
            "track_slug": "psychology-review",
            "action_label": "Open Psychology Track"
        }));
    }

    if recommendations.is_empty() {
        recommendations.push(json!({
            "priority": "normal",
            "title": "Keep building execution mastery",
            "reason": if analyzed_trades == 0 {
                "No closed trades synced yet. Complete Track 01 Risk Foundation and practise inside the Bar-by-Bar Replay Simulator."
            } else {
                "Your recent journal shows clean discipline. Level up with Order Flow Mastery (Footprint/SuperDOM) or Pine Script v6 Strategy Lab."
            },
            "track_slug": if st.completed_lessons.len() < 4 { "risk-foundation" } else { "orderflow-mastery" },
            "action_label": "Continue Learning Path"
        }));
    }

    Ok(json!({
        "analyzed_trades": analyzed_trades,
        "losing_utc_hours": losing_hours,
        "revenge_clusters": revenge_clusters,
        "readiness_score": st.readiness_score,
        "recommendations": recommendations,
    }))
}

/// A brand's own course: added, or replaced when the brand already has that id.
#[allow(clippy::too_many_arguments)]
pub fn upsert_cms_course(
    c: &Connection,
    id: &str,
    tenant: &str,
    title: &str,
    summary: &str,
    sort_order: i64,
    published: bool,
    payload_json: &str,
    by: i64,
    now_ms: i64,
) -> crate::storage::Result<()> {
    c.execute(
        q(
            "INSERT INTO training_cms_courses (id, tenant_id, title, summary, sort_order, published, payload_json, updated_by, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(tenant_id, id) DO UPDATE SET
                title = ?3, summary = ?4, sort_order = ?5, published = ?6, payload_json = ?7, updated_by = ?8, updated_ms = ?9",
            "LET $r = (SELECT VALUE id FROM training_cms_courses WHERE tenant_id = $p2 AND id = $p1)[0];
             IF $r = NONE {
                CREATE training_cms_courses SET id = $p1, tenant_id = $p2, title = $p3, summary = $p4, sort_order = $p5, published = $p6, payload_json = $p7, updated_by = $p8, updated_ms = $p9
             } ELSE {
                UPDATE $r SET title = $p3, summary = $p4, sort_order = $p5, published = $p6, payload_json = $p7, updated_by = $p8, updated_ms = $p9
             }",
        ),
        params![id, tenant, title, summary, sort_order, if published { 1i64 } else { 0i64 }, payload_json, by, now_ms],
    )?;
    Ok(())
}

pub fn delete_cms_course(c: &Connection, tenant: &str, id: &str) -> crate::storage::Result<()> {
    c.execute(
        q(
            "DELETE FROM training_cms_courses WHERE tenant_id = ?1 AND id = ?2",
            "DELETE training_cms_courses WHERE tenant_id = $p1 AND id = $p2",
        ),
        params![tenant, id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;

    #[test]
    fn risk_gate_blocks_vulnerability_and_clears_when_safe() {
        let unsafe_ans = RiskGateAnswers {
            age_18_plus: true,
            disposable_capital_only: false,
            no_borrowed_or_debt_money: false,
            not_relying_on_trading_for_bills: true,
            accepts_high_risk_of_loss: true,
            no_recent_gambling_or_emotional_distress: true,
            commits_to_demo_before_live: true,
        };
        let (status, reasons) = evaluate_risk_gate(&unsafe_ans);
        assert_eq!(status, "hold");
        assert_eq!(reasons.len(), 2);

        let safe_ans = RiskGateAnswers {
            age_18_plus: true,
            disposable_capital_only: true,
            no_borrowed_or_debt_money: true,
            not_relying_on_trading_for_bills: true,
            accepts_high_risk_of_loss: true,
            no_recent_gambling_or_emotional_distress: true,
            commits_to_demo_before_live: true,
        };
        let (status2, reasons2) = evaluate_risk_gate(&safe_ans);
        assert_eq!(status2, "cleared");
        assert!(reasons2.is_empty());
    }

    #[test]
    fn state_persistence_and_personalised_coach_detect_losing_hours() {
        let c = crate::db::open_sqlite_in_memory().unwrap();
        let uid = store::create_user(&c, "talyon", "learner@test.io", "Learner", "h", "customer")
            .unwrap();
        let now = 1_795_890_000_000i64;

        let mut st = load_state(&c, uid).unwrap();
        assert_eq!(st.risk_status, "not_started");
        st.risk_status = "cleared".into();
        st.risk_updated_ms = now;
        touch_streak(&mut st, now);
        save_state(&c, "talyon", uid, &st, now).unwrap();

        let reloaded = load_state(&c, uid).unwrap();
        assert_eq!(reloaded.risk_status, "cleared");
        assert_eq!(reloaded.streak_days, 1);
        assert!(reloaded.readiness_score >= 20);

        // Seed 3 losses at 02:00 UTC -> coach should prescribe gold-fundamentals!
        let sq = c.sqlite().unwrap();
        let base_day = 1_795_824_000_000i64; // divisible by 86_400_000 -> 00:00 UTC
        for i in 1..=3 {
            let t = base_day + 2 * 3_600_000 + i * 1000;
            sq.execute(
                "INSERT INTO journal_entries (tenant_id, user_id, source, account, ticket, symbol, side, lots, opened_ms, closed_ms, profit, created_ms, updated_ms)
                 VALUES ('talyon', ?1, 'trade', 1001, ?2, 'XAUUSD', 'buy', 0.1, ?3, ?4, -80.0, ?3, ?4)",
                rusqlite::params![uid, i, t, t + 60_000],
            ).unwrap();
        }
        let coach = build_personalised_coach(&c, uid, &reloaded).unwrap();
        assert_eq!(coach["analyzed_trades"], 3);
        assert_eq!(coach["losing_utc_hours"], json!([2]));
        let recs = coach["recommendations"].as_array().unwrap();
        assert!(recs.iter().any(|r| r["track_slug"] == "gold-fundamentals"));
    }
}
