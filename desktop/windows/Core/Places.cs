using System.Text.Json;

namespace Kedge.Desktop.Windows.Core;

/// <summary>A page inside a place.</summary>
/// <param name="To">Its address, the same as on the website.</param>
/// <param name="Words">Other words people look for it by.</param>
/// <param name="Needs">The brand switch that opens it; empty: always there.</param>
/// <param name="Staff">Any one of these permissions opens it; empty: everyone may.</param>
/// <param name="Line">What it is for, in a few words.</param>
public sealed record PlaceView(string Label, string To, string Words, string Needs = "", string[]? Staff = null, string Line = "");

/// <param name="Long">Its full name in the menu, where there is room for it.</param>
/// <param name="Line">What is in it, in a few words, under its name in the menu.</param>
public sealed record Place(string Key, string Label, string Glyph, IReadOnlyList<PlaceView> Views, string? Long = null, string Line = "")
{
    public string To => Views[0].To;
    public string FullName => Long ?? Label;
}

/// <summary>A setting a member can search for. <see cref="Label"/> is the setting's own wording on its page.</summary>
public sealed record SettingEntry(string Label, string To, string On, string Words);

/// <summary>Something the search found.</summary>
/// <param name="Setting">A setting on that page, to bring into view.</param>
/// <param name="Market">A market to open on the chart.</param>
public sealed record Found(string Label, string Where, string To, string? Setting = null, string? Market = null);

/// <summary>
/// Where everything lives (web/src/app/navigation.ts and settings-index.ts): a
/// few places on the side bar, chosen by the member, and the rest in one menu.
/// The bar, the menu and the search all read this one list.
/// </summary>
public static class Places
{
    private static readonly string[] Crm =
    {
        "profiles.manage", "channels.manage", "channels.label", "channels.trailing", "audit.view_all", "users.view", "roles.manage", "accounts.view",
        "channels.grant", "branding.manage", "audit.view", "tenants.manage", "live.manage", "events.manage", "traders.manage",
    };
    private static readonly string[] Monitor = { "channels.manage", "tenants.manage", "audit.view_all" };

    public static readonly IReadOnlyList<Place> All = new Place[]
    {
        new("home", "Home", "\uE80F", new PlaceView[]
        {
            new("Today", "/", "home overview equity balance", Line: "Your account today"),
            new("Calendar and news", "/calendar", "economic releases events nfp cpi fomc", Line: "Releases coming up"),
        }, Line: "Your account today, and the calendar"),
        new("signals", "Signals", "\uE701", new PlaceView[]
        {
            new("Inbox", "/signals", "calls waiting", Line: "What is waiting for you"),
            new("Channels", "/signals/performance", "performance record win rate", Line: "Each channel and its results"),
            new("Channel settings", "/signals/settings", "auto ask me trading rules pending links", Line: "Which channels trade, and how"),
        }, Line: "Channels, and what is waiting for you"),
        new("chart", "Chart", "\uE9D2", new PlaceView[]
        {
            new("Chart", "/chart", "candles drawings studies indicators replay order flow", Line: "Candles, studies and orders"),
            new("Markets", "/markets", "prices watchlist heatmap quotes", Line: "Prices, heatmap and your watchlist"),
            new("Price alerts", "/alerts", "notify alarm level", Line: "Tell me when a price is reached"),
            new("Ask AI", "/ai", "assistant ai trading desk analysis", Line: "Ask the AI about a market"),
            new("Shared charts", "/shared-charts", "community drawings follow", Line: "Lines shared with your community"),
        }, Line: "Charts, markets, price alerts and Ask AI"),
        new("trades", "Trades", "\uE8AB", new PlaceView[] { new("Trades", "/trade", "positions pending orders close breakeven partial", Line: "Open trades and waiting orders") }, Line: "Open trades and waiting orders"),
        new("history", "History", "\uE81C", new PlaceView[]
        {
            new("Trades and notes", "/history", "journal performance equity", "journal", Line: "Your journal"),
            new("Account history", "/history/account", "closed trades replay review", Line: "What closed on the account in use"),
        }, Line: "Closed trades and your journal"),
        new("rules", "Rules", "\uE9D5", new PlaceView[]
        {
            new("Non-negotiables", "/rules", "rulebook discipline limits loss", Line: "Your own limits, checked on every order"),
            new("Trade management", "/rules/management", "breakeven trailing layering take profit protections risk", Line: "Breakeven, trailing, layering and targets"),
            new("Account Guardian", "/rules/guardian", "prop firm drawdown daily loss", Line: "Daily and total loss limits for this account"),
        }, "Rules and non-negotiables", "Your limits, breakeven and trailing"),
        new("strategies", "Strategies", "\uE950", new PlaceView[] { new("Strategies", "/strategies", "strategy lab backtest builder automatic portfolio", Line: "Yours, ready-made, and build your own") }, Line: "Yours, ready-made, and build your own"),
        new("scripts", "Scripts", "\uE943", new PlaceView[]
        {
            new("My scripts", "/scripts", "indicators installed", Line: "On your charts, and saved"),
            new("Pine Studio", "/scripts/studio", "pine script editor write code", Line: "Write, run and test a script"),
            new("Marketplace", "/scripts/marketplace", "install community indicators", Line: "Scripts shared by others"),
        }, "Scripts and marketplace", "Pine Studio, your scripts and others’"),
        new("learn", "Learn", "\uE7BE", new PlaceView[]
        {
            new("Training", "/training", "course lessons drills quiz calculator", Line: "Lessons, drills and calculators"),
            new("Live calls", "/live-calls", "webinar recording", "live_calls", Line: "Join, and see what is coming"),
            new("Events", "/events", "hubs meet-ups bookings", "hubs_and_events", Line: "Meet-ups near you"),
            new("Traders", "/traders", "mentors profiles follow", "trader_profiles", Line: "Meet the traders"),
        }, "Learn and community", "Training, calculators and live calls"),
        new("settings", "Settings", "\uE713", new PlaceView[]
        {
            new("All settings", "/settings", "preferences options", Line: "Every setting, in groups"),
            new("Accounts", "/settings/accounts", "mt5 paper broker connect log in demo real arm arming", Line: "Add, switch, arm or disarm, MT5 and paper together"),
            new("Your details", "/account/details", "profile name telegram whatsapp", Line: "Your name, and how the brand reaches you"),
            new("Sign-in and security", "/account/security", "password authenticator two-step recovery", Line: "Password, two-step sign-in and signing out"),
            new("Appearance", "/settings/appearance", "theme dark light colours colour-blind bar tabs", Line: "Light or dark, and the colours of a result"),
            new("AI and access", "/settings/ai", "computers tokens assistants", Line: "Your computers, and tokens for assistants"),
            new("Your data", "/settings/data", "download delete account privacy statistics", Line: "Download it, choose what is counted, or delete it"),
            new("Get the app", "/app", "download android windows mac linux", Line: "For your phone and other computers"),
            new("About", "/settings/about", "licences terms privacy partners updates version", Line: "Version, updates and licences"),
        }, Line: "Accounts, sign-in, rules and appearance"),
        new("admin", "Admin", "\uE7EF", new PlaceView[]
        {
            new("Brand admin", "/admin", "crm members users roles branding telegram audit brokers", Staff: Crm, Line: "Everything your role can open"),
            new("Monitoring", "/monitor", "service health platform", Staff: Monitor, Line: "Which services are running, and how fast"),
        }, Line: "Members, channels and branding"),
    };

    /// <summary>The places open to this member, each with the views open to them. No switches yet: what needs one is left out.</summary>
    public static List<Place> For(IReadOnlySet<string>? switches, IReadOnlyCollection<string> capabilities) =>
        All.Select(p => p with
        {
            Views = p.Views.Where(v => (v.Needs.Length == 0 || switches?.Contains(v.Needs) == true)
                                       && (v.Staff is null || v.Staff.Any(capabilities.Contains))).ToList(),
        }).Where(p => p.Views.Count > 0).ToList();

    public static Place? Of(string to) => All.FirstOrDefault(p => p.Views.Any(v => v.To == to));

    /// <summary>Pages opened from another page. The menu does not list them; the search finds them.</summary>
    public static readonly IReadOnlyList<(string Label, string To, string Of, string Words)> Inside = new[]
    {
        ("Build a strategy", "/strategies/build", "/strategies", "builder custom rule wizard entry exit write describe plain english own words paste pine script tradingview convert"),
        ("New order", "/trade/new", "/trade", "order ticket buy sell limit stop place trade"),
        ("Log a trade", "/journal/new", "/history", "journal note manual write up"),
    };

    // ---- which places are on the side bar --------------------------------------------

    public static readonly string[] UsualTabs = { "home", "signals", "chart", "trades", "history" };
    public const int MostTabs = 5;

    /// <summary>Settings and Admin stay in the menu, so there is always a way back to this choice.</summary>
    public static bool CanBeTab(string key) => key is not ("settings" or "admin");

    /// <summary>The bar as saved, in the list's own order, or the usual five.</summary>
    public static IReadOnlyList<string> Tabs(IEnumerable<string>? saved)
    {
        var tabs = saved is null ? new List<string>() : All.Select(p => p.Key).Where(k => CanBeTab(k) && saved.Contains(k)).Take(MostTabs).ToList();
        return tabs.Count > 0 ? tabs : UsualTabs;
    }

    // ---- the settings that can be searched --------------------------------------------

    private static IEnumerable<SettingEntry> On(string page, string to, params (string Label, string Words)[] list) => list.Select(s => new SettingEntry(s.Label, to, page, s.Words));

    public static readonly IReadOnlyList<SettingEntry> Settings = new[]
    {
        On("Accounts", "/settings/accounts",
            ("Add an account", "mt5 broker login paper demo real new connect"),
            ("Connection and arming", "switch arm disarm account trading on off log in again"),
            ("Trading now", "armed devices computer phone"),
            ("Nickname", "rename account name")),
        On("Your details", "/account/details",
            ("Name", "display profile"), ("WhatsApp number", "phone mobile"), ("Telegram username", "handle"), ("Link Telegram", "connect bot")),
        On("Sign-in and security", "/account/security",
            ("Password", "change new"), ("Two-step sign-in", "authenticator 2fa mfa code recovery"), ("Sign out", "log out leave everywhere")),
        On("Appearance", "/settings/appearance",
            ("Theme", "dark light system night"),
            ("Colours for profit and loss", "colour blind green red blue orange palette colors"),
            ("What is on the bar", "tabs side menu navigation layout")),
        On("AI and access", "/settings/ai",
            ("Your computers’ AI", "local assistant claude"), ("AI assistants", "access token api mcp connect")),
        On("Your data", "/settings/data",
            ("Anonymised platform statistics", "privacy share usage"), ("Download my data", "export copy gdpr"), ("Delete my account", "remove close gdpr")),
        On("About", "/settings/about", ("Updates", "version check new install automatic"), ("Terms and licences", "privacy fonts legal")),
        On("Chart layout", "/chart",
            ("Where Buy and Sell sits", "trade bar top bottom on the chart hidden position"),
            ("1-click trading", "one click tap confirm instant order"),
            ("Account beside the market", "switches account chip toolbar"), ("Drawing tools down the side", "rail draw"),
            ("My trades and orders", "show hide lines positions"), ("My alerts", "show hide lines"), ("My drawings", "show hide lines"),
            ("Bid and ask lines", "spread quotes show hide"), ("Grid", "lines background"), ("Time left on the candle", "countdown timer"), ("Crosshair", "cursor pointer"), ("Volume", "bars profile bottom side")),
        On("Trade management", "/rules/management",
            ("Account limits", "risk cap daily loss stop currency exposure leverage hedging hedge both ways"),
            ("Strategy checks", "drift pause backtest"),
            ("Auto breakeven", "break even stop entry lock"),
            ("Trailing stop", "trail distance step"),
            ("Layering", "adds scale in pyramid pullback spacing"),
            ("Close all when in profit", "target cash basket"),
            ("Daily target", "goal stop for today bank")),
        On("Account Guardian", "/rules/guardian",
            ("Prop firm limits", "ftmo fundednext drawdown daily loss the5ers"), ("Close everything", "emergency flatten panic")),
        On("Channel settings", "/signals/settings",
            ("Brand channels and their setups", "auto ask me signals risk copy")),
    }.SelectMany(s => s).ToList();

    /// <summary>The screens with settings on them outside Settings itself, which carry the same search.</summary>
    public static bool HasSettings(string to) => to is "/rules/management" or "/rules/guardian" or "/signals/settings" || Of(to)?.Key == "settings";

    // ---- search ------------------------------------------------------------------------

    private static string[] WordsOf(string query) => query.ToLowerInvariant().Split(' ', StringSplitOptions.RemoveEmptyEntries);

    /// <summary>Settings and settings pages open to this member. Every typed word must be found; a name that starts with it comes first.</summary>
    public static List<Found> FindSettings(string query, IReadOnlyList<Place> places)
    {
        var words = WordsOf(query);
        if (words.Length == 0) return new List<Found>();
        var open = places.SelectMany(p => p.Views).Select(v => v.To).ToHashSet();
        var pages = places.Where(p => p.Key == "settings").SelectMany(p => p.Views.Where(v => v.To != "/settings").Select(v => (Found: new Found(v.Label, p.Label, v.To), v.Words)));
        var each = Settings.Where(s => open.Contains(s.To)).Select(s => (Found: new Found(s.Label, s.On, s.To, s.Label), s.Words));
        bool Has(string text) => words.All(w => text.Contains(w, StringComparison.OrdinalIgnoreCase));
        return each.Concat(pages)
            .Where(f => Has($"{f.Found.Label} {f.Found.Where} {f.Words}"))
            .OrderBy(f => f.Found.Label.StartsWith(words[0], StringComparison.OrdinalIgnoreCase) ? 0 : Has(f.Found.Label) ? 1 : 2)
            .Select(f => f.Found).ToList();
    }

    public static string NoSetting(string query) => $"No setting found for “{query.Trim()}”. Try a word such as password, theme or breakeven.";

    /// <summary>Pages by name or by the words people use for them, then single settings, then markets. A market typed in full comes first.</summary>
    public static List<Found> Search(string query, IReadOnlyList<Place> places, IEnumerable<string> markets)
    {
        var words = WordsOf(query);
        var pages = places.SelectMany(p => p.Views.Select(v => (
            Found: new Found(v.Label, p.Views.Count > 1 || v.Label != p.Label ? p.Label : "", v.To), Hay: $"{v.Label} {p.FullName} {v.Words}")))
            .Concat(Inside.Where(i => places.Any(p => p.Views.Any(v => v.To == i.Of))).Select(i => (Found: new Found(i.Label, places.First(p => p.Views.Any(v => v.To == i.Of)).Label, i.To), Hay: $"{i.Label} {i.Words}"))).ToList();
        if (words.Length == 0) return pages.Select(p => p.Found).ToList();
        var found = pages.Where(p => words.All(w => p.Hay.Contains(w, StringComparison.OrdinalIgnoreCase))).Select(p => p.Found)
            .OrderBy(f => f.Label.StartsWith(words[0], StringComparison.OrdinalIgnoreCase) ? 0 : 1).ToList();
        var settings = FindSettings(query, places).Where(s => s.Setting is not null && !found.Any(f => f.To == s.To && f.Label == s.Label));
        var typed = string.Concat(words);
        var symbols = markets.Where(m => m.Contains(typed, StringComparison.OrdinalIgnoreCase) || MarketNames.Friendly(m).Contains(query.Trim(), StringComparison.OrdinalIgnoreCase))
            .OrderBy(m => string.Equals(m, typed, StringComparison.OrdinalIgnoreCase) ? 0 : 1).Take(8)
            .Select(m => new Found(MarketNames.WithSymbol(m), "Open on the chart", "/chart", Market: m)).ToList();
        var exact = symbols.Count > 0 && string.Equals(symbols[0].Market, typed, StringComparison.OrdinalIgnoreCase);
        return (exact ? symbols : new List<Found>()).Concat(found).Concat(settings).Concat(exact ? new List<Found>() : symbols).ToList();
    }
}
