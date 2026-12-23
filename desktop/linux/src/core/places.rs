//! Where everything lives: the side bar, the pages in each place, and the
//! settings that can be searched. The bar and the search read this one list.

use std::collections::BTreeSet;

/// (name, address, other words people look for it by, what opens it, what it is for)
pub struct Page {
    pub label: &'static str,
    pub to: &'static str,
    words: &'static str,
    /// A switch of the brand; empty is always there.
    needs: &'static str,
    /// Any one of these permissions opens it; empty is everyone.
    staff: &'static [&'static str],
    pub line: &'static str,
}

pub struct Place {
    pub key: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub pages: &'static [Page],
}

const fn page(
    label: &'static str,
    to: &'static str,
    words: &'static str,
    line: &'static str,
) -> Page {
    Page {
        label,
        to,
        words,
        needs: "",
        staff: &[],
        line,
    }
}

const STAFF: &[&str] = &[
    "profiles.manage",
    "channels.manage",
    "channels.label",
    "channels.trailing",
    "audit.view_all",
    "users.view",
    "roles.manage",
    "accounts.view",
    "channels.grant",
    "branding.manage",
    "audit.view",
    "tenants.manage",
    "live.manage",
    "events.manage",
    "traders.manage",
];

const MONITOR: &[&str] = &["channels.manage", "tenants.manage", "audit.view_all"];

pub static ALL: [Place; 11] = [
    Place {
        key: "home",
        label: "Home",
        icon: "go-home-symbolic",
        pages: &[
            page("Today", "/", "home overview equity balance", "Your account today"),
            page("Calendar and news", "/calendar", "economic releases events nfp cpi fomc", "Releases coming up"),
        ],
    },
    Place {
        key: "signals",
        label: "Signals",
        icon: "mail-unread-symbolic",
        pages: &[
            page("Inbox", "/signals", "calls waiting", "What is waiting for you"),
            page("Channels", "/signals/performance", "performance record win rate", "Each channel and its results"),
            page("Channel settings", "/signals/settings", "auto ask me trading rules pending", "Which channels trade, and how"),
        ],
    },
    Place {
        key: "chart",
        label: "Chart",
        icon: "chart",
        pages: &[
            page("Chart", "/chart", "candles drawings text words studies indicators replay saved views layout own window", "Candles, studies and orders"),
            page("Markets", "/markets", "prices watchlist quotes", "Prices and your list of markets"),
            page("Price alerts", "/alerts", "notify alarm level", "Tell me when a price is reached"),
            page("Ask AI", "/ai", "assistant ai trading desk analysis", "Ask the AI about a market"),
            page("Shared charts", "/shared-charts", "community drawings follow copy traders", "Lines shared with your community"),
        ],
    },
    Place { key: "trades", label: "Trades", icon: "view-list-symbolic", pages: &[page("Trades", "/trade", "positions pending orders close breakeven partial", "Open trades and waiting orders")] },
    Place {
        key: "history",
        label: "History",
        icon: "document-open-recent-symbolic",
        pages: &[
            page("Closed trades", "/history/account", "account history replay review", "What closed on the account in use"),
            Page { needs: "journal", ..page("Trades and notes", "/history", "journal performance equity", "Your journal") },
        ],
    },
    Place {
        key: "rules",
        label: "Rules and non-negotiables",
        icon: "security-high-symbolic",
        pages: &[
            page("Non-negotiables", "/rules", "rulebook discipline limits loss", "Your own limits, checked on every order"),
            page("Trade management", "/rules/management", "breakeven trailing layering take profit protections risk", "Breakeven, trailing, layering and targets"),
            page("Account Guardian", "/rules/guardian", "prop firm drawdown daily loss", "Daily and total loss limits for this account"),
        ],
    },
    Place { key: "strategies", label: "Strategies", icon: "applications-engineering-symbolic", pages: &[page("Strategies", "/strategies", "strategy backtest builder automatic build", "Yours, ready-made, and build your own")] },
    Place {
        key: "scripts",
        label: "Scripts and marketplace",
        icon: "text-x-generic-symbolic",
        pages: &[
            page("My scripts", "/scripts", "indicators installed", "On your charts, and saved"),
            page("Pine Studio", "/scripts/studio", "pine script editor write code", "Write, run and test a script"),
            page("Marketplace", "/scripts/marketplace", "install community indicators", "Scripts shared by others"),
        ],
    },
    Place {
        key: "learn",
        label: "Learn and community",
        icon: "system-users-symbolic",
        pages: &[
            page("Training", "/training", "course lessons quiz calculator", "Lessons and calculators"),
            Page { needs: "live_calls", ..page("Live calls", "/live-calls", "webinar recording", "Join, and see what is coming") },
            Page { needs: "hubs_and_events", ..page("Events", "/events", "hubs meet-ups bookings", "Meet-ups near you") },
            Page { needs: "trader_profiles", ..page("Traders", "/traders", "mentors profiles follow", "Meet the traders") },
        ],
    },
    Place {
        key: "settings",
        label: "Settings",
        icon: "emblem-system-symbolic",
        pages: &[
            page("All settings", "/settings", "preferences options", "Every setting, in groups"),
            page("Accounts and arming", "/settings/accounts", "mt5 paper broker connect log in demo real arm", "Switch, arm or disarm, MT5 and paper together"),
            page("Your details", "/account/details", "profile name telegram whatsapp", "Your name, and how you are reached"),
            page("Sign-in and security", "/account/security", "password authenticator two-step recovery", "Password, two-step sign-in and signing out"),
            page("Appearance", "/settings/appearance", "theme dark light colours colour-blind", "Light or dark, and the colours of a result"),
            page("AI and access", "/settings/ai", "tokens assistants", "Tokens for your own AI assistants"),
            page("Your data", "/settings/data", "download delete account privacy statistics", "Download it, choose what is counted, or delete it"),
            page("About", "/settings/about", "licences terms privacy version", "Version and licences"),
        ],
    },
    Place { key: "admin", label: "Admin", icon: "preferences-system-symbolic", pages: &[Page { staff: STAFF, ..page("Brand admin", "/admin", "members users roles channels audit", "Everything your role can open") }, Page { staff: MONITOR, ..page("Monitoring", "/monitor", "service health platform", "Which services are running, and how fast") }] },
];

/// The pages open to this member, by place. A place with none is left out.
/// Switches not known yet: what needs one is left out.
pub fn open(
    switches: Option<&BTreeSet<String>>,
    may: &BTreeSet<String>,
) -> Vec<(&'static Place, Vec<&'static Page>)> {
    let on = |p: &&Page| {
        (p.needs.is_empty() || switches.is_some_and(|s| s.contains(p.needs)))
            && (p.staff.is_empty() || p.staff.iter().any(|s| may.contains(*s)))
    };
    ALL.iter()
        .map(|p| (p, p.pages.iter().filter(on).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// The place and page an address belongs to, also for one opened from a page.
pub fn of(to: &str) -> Option<(&'static Place, &'static Page)> {
    const INSIDE: [(&str, &str); 7] = [
        ("/history/replay", "/history/account"),
        ("/channels/", "/signals/performance"),
        ("/trade/new", "/trade"),
        ("/journal/", "/history"),
        ("/scripts/studio/", "/scripts/studio"),
        ("/strategies/", "/strategies"),
        ("/training/", "/training"),
    ];
    let find = |to: &str| {
        ALL.iter()
            .find_map(|p| p.pages.iter().find(|v| v.to == to).map(|v| (p, v)))
    };
    find(to).or_else(|| {
        INSIDE
            .iter()
            .find(|(start, _)| to.starts_with(start))
            .and_then(|(_, at)| find(at))
    })
}

// ---- settings -----------------------------------------------------------------

/// Page address, then each setting on it in its own wording, and other words for it.
const SETTINGS: &[(&str, &[(&str, &str)])] = &[
    (
        "/settings/accounts",
        &[
            (
                "Add an account",
                "mt5 broker login paper demo real new connect",
            ),
            ("Switch or arm", "disarm account trading on off"),
            ("Trading now", "armed devices computer phone"),
            ("Nickname", "rename account name"),
        ],
    ),
    (
        "/account/details",
        &[
            ("Name", "display profile"),
            ("WhatsApp number", "phone mobile"),
            ("Telegram username", "handle"),
        ],
    ),
    (
        "/account/security",
        &[
            ("Password", "change new"),
            ("Two-step sign-in", "authenticator 2fa mfa code recovery"),
            ("Sign out", "log out leave everywhere"),
        ],
    ),
    (
        "/settings/appearance",
        &[
            ("Theme", "dark light system night"),
            (
                "Colours for profit and loss",
                "colour blind green red blue orange palette colors",
            ),
        ],
    ),
    (
        "/settings/ai",
        &[("AI assistants", "access token api mcp connect")],
    ),
    (
        "/settings/data",
        &[
            ("Anonymised platform statistics", "privacy share usage"),
            ("Download my data", "export copy gdpr"),
            ("Delete my account", "remove close gdpr"),
        ],
    ),
    (
        "/settings/about",
        &[("Terms and licences", "privacy fonts legal version")],
    ),
    (
        "/settings/chart",
        &[
            (
                "Where Buy and Sell sits",
                "trade bar top bottom hidden position",
            ),
            ("1-click trading", "one click tap confirm instant order"),
            (
                "What the chart shows",
                "hide lines trades orders alerts drawings bid ask grid countdown crosshair",
            ),
            ("Volume", "bars profile bottom side"),
            ("Chart type", "candles hollow heikin line"),
        ],
    ),
    (
        "/rules/management",
        &[
            (
                "Account limits",
                "risk cap daily loss stop currency exposure leverage hedging hedge both ways",
            ),
            ("Strategy checks", "drift pause backtest"),
            ("Auto breakeven", "break even stop entry lock"),
            ("Trailing stop", "trail distance step"),
            ("Layering", "adds scale in pyramid pullback spacing"),
            ("Close all when in profit", "target cash basket"),
            ("Daily target", "goal stop for today bank"),
        ],
    ),
    (
        "/rules/guardian",
        &[
            ("Prop firm limits", "drawdown daily loss firm"),
            ("Close everything", "emergency flatten panic"),
        ],
    ),
    (
        "/signals/settings",
        &[("Channels", "auto ask me signals risk copy brand setups")],
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub label: String,
    pub place: String,
    pub to: &'static str,
    /// A setting on that page, to scroll to and outline.
    pub setting: Option<&'static str>,
}

fn page_name(to: &str) -> &'static str {
    if to == "/settings/chart" {
        "Chart layout"
    } else {
        of(to).map_or("Settings", |(_, p)| p.label)
    }
}

/// Every typed word must be found; a name that starts with it comes first.
pub fn find_settings(query: &str, open: &[(&'static Place, Vec<&'static Page>)]) -> Vec<Found> {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(String::from)
        .collect();
    let Some(first) = words.first() else {
        return vec![];
    };
    let has = |s: &str| {
        let s = s.to_lowercase();
        words.iter().all(|w| s.contains(w.as_str()))
    };
    let mut out: Vec<(u8, Found)> = vec![];
    let mut add = |f: Found, more: &str| {
        if has(&format!("{} {} {more}", f.label, f.place)) {
            let rank = if f.label.to_lowercase().starts_with(first.as_str()) {
                0
            } else {
                1 + u8::from(!has(&f.label))
            };
            out.push((rank, f));
        }
    };
    let can = |to: &str| {
        to == "/settings/chart" || open.iter().any(|(_, v)| v.iter().any(|p| p.to == to))
    };
    for (to, list) in SETTINGS.iter().filter(|(to, _)| can(to)) {
        for (label, more) in *list {
            add(
                Found {
                    label: (*label).into(),
                    place: page_name(to).into(),
                    to,
                    setting: Some(label),
                },
                more,
            );
        }
    }
    for p in open
        .iter()
        .filter(|(p, _)| p.key == "settings")
        .flat_map(|(_, v)| v)
        .filter(|p| p.to != "/settings")
    {
        add(
            Found {
                label: p.label.into(),
                place: "Settings".into(),
                to: p.to,
                setting: None,
            },
            p.words,
        );
    }
    out.sort_by_key(|(rank, _)| *rank);
    out.into_iter().map(|(_, f)| f).collect()
}

pub fn no_setting(query: &str) -> String {
    format!(
        "No setting found for “{}”. Try a word such as password, theme or breakeven.",
        query.trim()
    )
}

/// The front of Settings: every page with settings on it once, in groups.
pub const GROUPS: [(&str, &[&str]); 5] = [
    ("Trading accounts", &["/settings/accounts"]),
    (
        "You",
        &["/account/details", "/account/security", "/settings/data"],
    ),
    (
        "Trading",
        &[
            "/rules",
            "/rules/management",
            "/rules/guardian",
            "/signals/settings",
            "/settings/chart",
        ],
    ),
    ("This computer", &["/settings/appearance", "/settings/ai"]),
    ("Help", &["/settings/about"]),
];

/// (name, what it is for) of a page on the front of Settings.
pub fn front(to: &str) -> (&'static str, &'static str) {
    if to == "/settings/chart" {
        (
            "Chart layout",
            "What the chart shows, where Buy and Sell sit, and 1-click",
        )
    } else {
        of(to).map_or(("", ""), |(_, p)| (p.label, p.line))
    }
}

/// The pages that carry the settings search.
pub fn has_search(to: &str) -> bool {
    GROUPS.iter().any(|g| g.1.contains(&to) && to != "/rules") || to == "/settings"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn everyone() -> Vec<(&'static Place, Vec<&'static Page>)> {
        open(None, &BTreeSet::new())
    }

    #[test]
    fn staff_pages_are_for_staff_and_switches_open_the_rest() {
        assert!(everyone().iter().all(|(p, _)| p.key != "admin"));
        let may: BTreeSet<String> = ["users.view".to_string()].into();
        assert!(open(None, &may).iter().any(|(p, _)| p.key == "admin"));
        let to = |v: &[(&Place, Vec<&Page>)], a: &str| {
            v.iter().any(|(_, p)| p.iter().any(|x| x.to == a))
        };
        assert!(!to(&everyone(), "/live-calls") && !to(&everyone(), "/history"));
        assert!(to(
            &open(Some(&["live_calls".to_string()].into()), &may),
            "/live-calls"
        ));
    }

    #[test]
    fn every_page_with_settings_is_on_the_front_once_and_can_be_found() {
        let front_pages: Vec<&str> = GROUPS.iter().flat_map(|g| g.1).copied().collect();
        for (to, list) in SETTINGS {
            assert_eq!(front_pages.iter().filter(|p| p == &to).count(), 1, "{to}");
            for (label, _) in *list {
                assert!(
                    find_settings(label, &everyone())
                        .iter()
                        .any(|f| f.to == *to && f.setting == Some(label)),
                    "{label}"
                );
            }
        }
        for (_, pages) in everyone().iter().filter(|(p, _)| p.key == "settings") {
            for p in pages.iter().filter(|p| p.to != "/settings") {
                assert!(front_pages.contains(&p.to), "{}", p.to);
            }
        }
        assert!(front_pages.iter().all(|p| !front(p).0.is_empty()));
    }

    #[test]
    fn a_name_that_starts_with_the_word_comes_first() {
        assert_eq!(
            find_settings("trail", &everyone())[0].label,
            "Trailing stop"
        );
        assert_eq!(
            find_settings("colour blind", &everyone())[0].label,
            "Colours for profit and loss"
        );
        assert!(
            find_settings("zzz", &everyone()).is_empty()
                && find_settings(" ", &everyone()).is_empty()
        );
    }

    #[test]
    fn an_inner_page_belongs_to_the_place_it_opened_from() {
        assert_eq!(of("/journal/12").unwrap().1.to, "/history");
        assert_eq!(of("/strategies/build").unwrap().0.key, "strategies");
        assert!(of("/nowhere").is_none());
    }
}
