import Foundation

// The training course (`/v1/training/*`, web/src/api/training.ts): lessons,
// quizzes, the check before you start, and what your own trades say to work on.

public struct TrainingLesson: Equatable, Identifiable {
    public var id, title, summary, body, video: String
    public var minutes: Int
    public var takeaways: [String]

    init(_ d: JSONDoc) {
        id = Doc.str(d["id"]); title = Doc.str(d["title"]); summary = Doc.str(d["summary"]); body = Doc.str(d["body"]); video = Doc.str(d["video_url"])
        minutes = Int(Doc.num(d["minutes"], 6)); takeaways = Doc.words(d["key_takeaways"])
    }
    /// Read aloud in this order.
    public var spoken: String { "\(title). \(summary). \(body)" }
}

public struct TrainingQuestion: Equatable, Identifiable {
    public var id, prompt: String
    public var options: [String]
    init(_ d: JSONDoc) { id = Doc.str(d["id"]); prompt = Doc.str(d["prompt"]); options = Doc.words(d["options"]) }
}

public struct TrainingTrack: Equatable, Identifiable {
    public var id, number, title, subtitle, badge, quiz, drill: String
    public var custom: Bool
    public var minutes, passPercent: Int
    public var lessons: [TrainingLesson]
    public var questions: [TrainingQuestion]

    init(_ d: JSONDoc) {
        id = Doc.str(d["id"]); number = Doc.str(d["number"]); title = Doc.str(d["title"]); subtitle = Doc.str(d["subtitle"]); badge = Doc.str(d["badge"])
        quiz = Doc.str(d["quiz_id"]); drill = Doc.str(d["drill_id"]); custom = Doc.isTrue(d["custom"])
        minutes = Int(Doc.num(d["estimated_minutes"], 20)); passPercent = Int(Doc.num(d["quiz_pass_pct"], 80))
        lessons = Doc.docs(d["lessons"]).map(TrainingLesson.init); questions = Doc.docs(d["quiz_questions"]).map(TrainingQuestion.init)
    }
}

/// Somewhere to turn for help, free and confidential.
public struct SupportPlace: Equatable, Identifiable {
    public var name, phone, note: String
    public var url: URL?
    public var id: String { name }
    init(_ d: JSONDoc) {
        name = Doc.str(d["name"]); phone = Doc.str(d["phone"]); note = Doc.str(d["note"])
        url = WebLink.url(Doc.str(d["url"]))
    }
}

/// A link another person typed: opened only when it is a plain web address.
public enum WebLink {
    public static func url(_ text: String) -> URL? {
        guard let url = URL(string: text.trimmingCharacters(in: .whitespaces)), let scheme = url.scheme?.lowercased(), ["https", "http"].contains(scheme), url.host?.isEmpty == false else { return nil }
        return url
    }
}

public struct TrainingState: Equatable {
    public enum Gate: Equatable { case due, cleared, hold }
    public struct QuizScore: Equatable { public var passed: Bool, best: Int }
    public struct Certificate: Equatable, Identifiable { public var id, title, holder: String }

    public var gate: Gate
    public var reasons: [String]
    public var done: Set<String>
    public var quizzes: [String: QuizScore]
    public var drills: Set<String>
    public var certificates: [Certificate]
    public var streak, readiness: Int

    init(_ d: JSONDoc) {
        switch Doc.str(d["risk_status"]) {
        case "cleared": gate = .cleared
        case "hold": gate = .hold
        default: gate = .due
        }
        reasons = Doc.words(d["risk_reasons"]); done = Set(Doc.words(d["completed_lessons"]))
        quizzes = Doc.obj(d["quiz_scores"]).mapValues { let q = Doc.obj($0); return QuizScore(passed: Doc.isTrue(q["passed"]), best: Int(Doc.num(q["best_pct"], Doc.isTrue(q["passed"]) ? 100 : 0))) }
        drills = Set(Doc.obj(d["drills_passed"]).filter { Doc.isTrue($0.value) || Doc.isTrue(Doc.obj($0.value)["passed"]) }.map(\.key))
        certificates = Doc.docs(d["certificates"]).enumerated().map { i, c in
            Certificate(id: Doc.str(c["id"]).isEmpty ? "certificate-\(i)" : Doc.str(c["id"]), title: Doc.str(c["title"]).isEmpty ? "Trading readiness certificate" : Doc.str(c["title"]), holder: Doc.str(c["holder"]))
        }
        streak = Int(Doc.num(d["streak_days"])); readiness = Int(Doc.num(d["readiness_score"]))
    }

    public static let empty = TrainingState([:])
    public static func parse(_ data: Data) throws -> TrainingState { TrainingState(Doc.obj(try RawJSON.object(data)["state"])) }

    public func lessonsDone(_ track: TrainingTrack) -> Int { track.lessons.filter { done.contains($0.id) }.count }
}

public struct TrainingCourse: Equatable {
    public var tracks: [TrainingTrack]
    public var support: [SupportPlace]
    /// Nil when nobody is signed in: the lessons can be read all the same.
    public var state: TrainingState?

    public static func parse(_ data: Data) throws -> TrainingCourse {
        let d = try RawJSON.object(data)
        return TrainingCourse(tracks: Doc.docs(d["tracks"]).map(TrainingTrack.init), support: Doc.docs(d["uk_support"]).map(SupportPlace.init),
                              state: d["state"] is JSONDoc ? TrainingState(Doc.obj(d["state"])) : nil)
    }
}

/// The check before the course: what is said, and whether it is so.
public struct TrainingGate: Equatable {
    public static let questions: [(key: String, label: String)] = [
        ("is_18_or_older", "I am 18 or older."),
        ("can_afford_loss", "I would only risk money I can lose completely without touching rent, bills or family essentials."),
        ("understands_no_guarantees", "I understand this is education, not financial advice, and that most people who trade CFDs lose money."),
        ("commits_to_risk_cap", "I will learn to size trades to a small risk before I risk real money."),
        ("using_borrowed_money", "I plan to trade with borrowed money, a credit card, an overdraft or a loan."),
        ("in_financial_distress", "I am behind on essential bills, or hope trading will solve an urgent debt."),
        ("trading_under_emotional_distress", "I am very distressed now, or feel an urge to win back losses."),
    ]
    /// The last three are ticked only when they are true, and mean stop for now.
    public static let warnings: Set<String> = ["using_borrowed_money", "in_financial_distress", "trading_under_emotional_distress"]

    public var ticked: Set<String> = []
    public init() {}
    public var json: JSONDoc { Dictionary(uniqueKeysWithValues: TrainingGate.questions.map { ($0.key, ticked.contains($0.key) as Any) }) }
}

public struct QuizResult: Equatable {
    public struct Answer: Equatable { public var correct: Bool, why: String }
    public var score, pass: Int
    public var passed: Bool
    public var answers: [String: Answer]
    public var state: TrainingState

    public static func parse(_ data: Data) throws -> QuizResult {
        let d = try RawJSON.object(data)
        let answers = Doc.docs(d["feedback"]).map { (Doc.str($0["question_id"]), Answer(correct: Doc.isTrue($0["correct"]), why: Doc.str($0["explanation"]))) }
        return QuizResult(score: Int(Doc.num(d["score_pct"])), pass: Int(Doc.num(d["pass_pct"])), passed: Doc.isTrue(d["passed"]),
                          answers: Dictionary(answers, uniquingKeysWith: { a, _ in a }), state: TrainingState(Doc.obj(d["state"])))
    }
}

public struct CoachReport: Equatable {
    public struct Tip: Equatable, Identifiable { public var severity, title, detail, track, drill: String; public var id: String { title + detail } }
    public var trades: Int
    public var tips: [Tip]

    public static func parse(_ data: Data) throws -> CoachReport {
        let d = try RawJSON.object(data)
        return CoachReport(trades: Int(Doc.num(d["trades_analysed"])), tips: Doc.docs(d["recommendations"]).map {
            Tip(severity: Doc.str($0["severity"]), title: Doc.str($0["title"]), detail: Doc.str($0["detail"]), track: Doc.str($0["track_id"]), drill: Doc.str($0["drill_id"]))
        })
    }
}

extension HubClient {
    /// The course without a sign-in: the same lessons, with nothing kept.
    public func publicTraining() async throws -> TrainingCourse { try TrainingCourse.parse(try await openGet("/v1/public/training/catalogue")) }
    public func training() async throws -> TrainingCourse { try TrainingCourse.parse(try await authed("GET", "/v1/training/me")) }
    public func trainingGate(_ gate: TrainingGate) async throws -> TrainingCourse {
        // The reply has the state and where to find help, but no tracks.
        try TrainingCourse.parse(try await authed("POST", "/v1/training/risk-gate", body: try RawJSON.data(gate.json)))
    }
    public func completeLesson(_ id: String) async throws -> TrainingState {
        try TrainingState.parse(try await authed("POST", "/v1/training/lessons/\(Self.component(id))/complete", body: Data("{}".utf8)))
    }
    public func answerQuiz(_ id: String, _ answers: [Int]) async throws -> QuizResult {
        try QuizResult.parse(try await authed("POST", "/v1/training/quizzes/\(Self.component(id))/attempt", body: try RawJSON.data(["answers": answers])))
    }
    public func submitDrill(_ id: String, _ grade: DrillGrade) async throws -> TrainingState {
        try TrainingState.parse(try await authed("POST", "/v1/training/drills/\(Self.component(id))/submit", body: try RawJSON.data([
            "passed": grade.passed, "score_pct": RawJSON.wire(grade.score), "summary": grade.words, "max_risk_pct": RawJSON.wire(grade.mostRisk),
        ] as JSONDoc)))
    }
    public func trainingCoach() async throws -> CoachReport { try CoachReport.parse(try await authed("GET", "/v1/training/coach")) }
}

// MARK: - the calculators (web/src/training/calculators.ts)

public struct SizeMarket: Equatable, Identifiable {
    public var id, label: String
    /// Units in one lot.
    public var contract: Double
    public var digits: Int

    public static let all: [SizeMarket] = [
        SizeMarket(id: "XAUUSD", label: "Gold", contract: 100, digits: 2),
        SizeMarket(id: "EURUSD", label: "EUR/USD", contract: 100_000, digits: 5),
        SizeMarket(id: "GBPUSD", label: "GBP/USD", contract: 100_000, digits: 5),
        SizeMarket(id: "USDJPY", label: "USD/JPY", contract: 100_000, digits: 3),
        SizeMarket(id: "US30", label: "Dow Jones (US30)", contract: 1, digits: 1),
        SizeMarket(id: "NAS100", label: "Nasdaq 100 (NAS100)", contract: 1, digits: 1),
        SizeMarket(id: "BTCUSD", label: "Bitcoin", contract: 1, digits: 2),
    ]
}

public struct PositionSize: Equatable {
    public var lots: Double
    /// What the stop would really lose at that size.
    public var loses, losesPercent, distance: Double
    public var warning: String?

    public static func work(balance: Double, risk: Double, entry: Double, stop: Double, contract: Double, least: Double = 0.01, step: Double = 0.01) -> PositionSize {
        let distance = abs(entry - stop), money = balance * min(risk, 100) / 100
        guard balance > 0, distance > 0, money > 0, entry > 0, balance.isFinite, distance.isFinite, money.isFinite else {
            return PositionSize(lots: 0, loses: 0, losesPercent: 0, distance: distance, warning: "Type a balance, a risk, and two different prices.")
        }
        // A yen pair pays in yen: turned into dollars at the entry price.
        let perLot = distance * (contract == 100_000 && entry > 20 ? contract / max(1, entry) : contract)
        let raw = money / perLot, floored = (raw / step + 1e-9).rounded(.down) * step
        let lots = floored + 1e-9 >= least ? (floored * 10_000).rounded() / 10_000 : 0
        let loses = lots * perLot, percent = loses / balance * 100
        var warning: String?
        if lots == 0 { warning = "The stop is too far away for \(Format.volume(risk))% on this balance: it needs less than \(Format.volume(least)) lots." }
        else if risk > 2 { warning = "More than 2% on one trade makes a deep loss much more likely." }
        else if risk > 1 { warning = "Above 1% on one trade: watch your daily limit if this is a prop firm account." }
        return PositionSize(lots: lots, loses: loses, losesPercent: percent, distance: distance, warning: warning)
    }
}

public struct Expectancy: Equatable {
    /// What an average trade makes, in units of what it risks.
    public var each, breakevenWinRate, projected: Double
    public var words: String

    public static func work(winRate: Double, reward: Double, risk: Double, trades: Double) -> Expectancy {
        let p = min(1, max(0, winRate / 100)), rr = max(0.05, reward)
        let edge = p * rr - (1 - p)
        let words = edge > 0.35 ? "A strong average. What matters now is doing it the same way each time."
            : edge > 0.05 ? "A positive average. Spread, slippage and early exits can still eat it."
            : edge >= -0.05 ? "About even: costs will most likely make it lose." : "It loses on average. Do not trade this with real money."
        return Expectancy(each: edge, breakevenWinRate: 100 / (1 + rr), projected: edge * max(0.05, risk) * max(1, trades.rounded()), words: words)
    }
}

/// Many made-up runs of the same trader, to see how bad it can get. The same
/// numbers as the website, as both start from the same seed.
public struct RiskOfRuin: Equatable {
    public var ruin, medianEnd, worstDrop, usualWorstDrop: Double
    public var losingRun: Int

    struct Dice {
        var a: UInt32
        mutating func next() -> Double {
            a = a &+ 0x6d2b79f5
            var t = (a ^ (a >> 15)) &* (1 | a)
            t = (t &+ ((t ^ (t >> 7)) &* (61 | t))) ^ t
            return Double(t ^ (t >> 14)) / 4_294_967_296
        }
    }

    public static func work(winRate: Double, reward: Double, risk: Double, trades: Double, limit: Double, runs: Int = 400, seed: UInt32 = 20_261_128) -> RiskOfRuin {
        func held(_ v: Double, _ low: Double, _ high: Double) -> Double { v.isFinite ? min(high, max(low, v)) : low }
        let p = held(winRate / 100, 0.01, 0.99), rr = held(reward, 0.1, 1000), part = held(risk / 100, 0.0005, 0.25)
        let count = Int(held(trades.rounded(), 10, 500)), many = min(2000, max(50, runs)), stop = held(limit, 1, 95)
        var dice = Dice(a: seed), ruined = 0
        var ends: [Double] = [], drops: [Double] = [], streaks: [Int] = []
        for _ in 0..<many {
            var equity = 100.0, peak = 100.0, drop = 0.0, losing = 0, longest = 0
            for _ in 0..<count {
                let at = equity * part
                if dice.next() < p { equity += at * rr; losing = 0 } else { equity = max(0, equity - at); losing += 1; longest = max(longest, losing) }
                peak = max(peak, equity)
                drop = max(drop, (peak - equity) / peak * 100)
            }
            if drop >= stop { ruined += 1 }
            ends.append(equity); drops.append(drop); streaks.append(longest)
        }
        ends.sort(); drops.sort(); streaks.sort()
        let late = min(many - 1, many * 95 / 100)
        func one(_ v: Double) -> Double { (v * 10).rounded() / 10 }
        return RiskOfRuin(ruin: one(Double(ruined) / Double(many) * 100), medianEnd: one(ends[many / 2] - 100), worstDrop: one(drops[many - 1]), usualWorstDrop: one(drops[late]), losingRun: streaks[late])
    }
}

public struct TradingSession: Equatable, Identifiable {
    public var name, hours, note: String
    public var open: Bool
    public var id: String { name }

    /// Fixed hours in UTC, as on the website.
    public static func all(at date: Date) -> (clock: String, overlap: Bool, sessions: [TradingSession]) {
        let minutes = Int(date.timeIntervalSince1970 / 60) % 1440, h = minutes / 60
        let london = h >= 7 && h < 16, york = h >= 12 && h < 21
        return (String(format: "%02d:%02d UTC", h, minutes % 60), london && york, [
            TradingSession(name: "Sydney", hours: "22:00 to 07:00 UTC", note: "Spreads are widest from about 21:00 to 22:15.", open: h >= 22 || h < 7),
            TradingSession(name: "Tokyo", hours: "00:00 to 09:00 UTC", note: "Gold often moves in a range, and its high and low are watched later.", open: h < 9),
            TradingSession(name: "London", hours: "07:00 to 16:00 UTC", note: "The first strong moves in gold often come from 07:00 to 10:30.", open: london),
            TradingSession(name: "New York", hours: "12:00 to 21:00 UTC", note: "The busiest time for gold, with most US releases from 12:30 to 16:00.", open: york),
        ])
    }
}
