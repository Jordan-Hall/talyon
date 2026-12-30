import DeskKit
import Foundation
#if os(iOS)
import TalyonCore
#else
import GDDesktopFFI
#endif

/// Swift wrapper over gd-core's C FFI (`gd_edge_ai`).
/// Runs BOTH Talyon's System-1 Decision AI (`Nexus v6` compiled f32 SIMD + `Nexus-MoE Router`
/// + AI Dynamic Exit + Portfolio Risk Allocator) and local `TradeLM v5` (1.54 MB INT8 BPE)
/// 100% natively on iOS at < 1 ms/bar with zero external API keys and zero server roundtrips.
enum LocalEdgeAiEngine {
    private static let queue = DispatchQueue(label: "gd-core.edge-ai", qos: .userInitiated)
    private static var cachedManifest: Manifest?
    private static var routerLoaded = false
    private static var tradeLmLoaded = false
    private static var loadedMarkets = Set<String>()
    private static var loadedV9Tracks = Set<String>()
    private static var loadedAuxModels = Set<String>()

    struct Manifest: Decodable, Sendable {
        let version: String
        let router: String
        let trade_lm: String
        let nexus_v92: [String: String]?
        let non_decision_ai: [String: String]?
        let ranker: String
        let l2_hft: String
        let verified_markets: [String]
        let verified_futures_equities: [String]
    }

    struct TradeLmStatus: Decodable, Sendable {
        let loaded: Bool
        let version: Int?
        let vocab: Int?
        let bpe: Bool?
        let loops: Int?
        let engram_size: Int?
        let controller_accuracy: Double?
        let domain_accuracy: Double?
    }

    struct RouterStatus: Decodable, Sendable {
        let loaded: Bool
        let version: String?
        let num_experts: Int?
        let hidden_dim: Int?
    }

    struct Status: Decodable, Sendable {
        let loaded_markets: [String]
        let trade_lm: TradeLmStatus
        let router: RouterStatus?
        let v9_tracks: [String]?
        let aux_models: [String]?
    }

    struct V9Decision: Decodable, Sendable {
        let symbol: String
        let track: String
        let version: String
        let model_name: String
        let action: String
        let probs: [Double]
        let logits: [Double]
        let confidence: Double
        let entry_thr: Double
        let entry_gap: Double
        let atr14: Double
        let spr_atr: Double
    }

    struct Decision: Decodable, Sendable {
        let symbol: String
        let model_name: String
        let action: String
        let probs: [Double]
        let pred_vol: Double
        let loops_used: Int
        let control_state: String
        let evidence_pass: Bool
        let evidence_status: String
        let evidence_reason: String
    }

    struct LmReply: Decodable, Sendable {
        let reply: String
        let version: Int
        let vocab: Int
        let bpe: Bool
        let int8_quantized: Bool
    }

    struct BootReport: Sendable {
        let manifest: Manifest
        let routerLoaded: Bool
        let tradeLmLoaded: Bool
        let loadedMarkets: [String]
        let loadedV9Tracks: [String]
        let loadedAuxModels: [String]
    }

    struct OpenPositionInput: Encodable, Sendable {
        let is_long: Bool
        let entry_price: Double
        let current_price: Double
        let stop_loss: Double
        let take_profit: Double
        let initial_risk: Double
        let bar_scale: Double
        let bars_held: Int
        var max_horizon_bars: Int = 24
        var max_favorable_r: Double = 0
        var max_adverse_r: Double = 0
        var entry_prob: Double = 0.55
        var current_spread: Double = 0
        var l2_toxicity: Double = 0
        var l2_lean: Double = 0
        var lots: Double = 0.01
        var lot_step: Double = 0.01
        var partial_taken: Bool = false
    }

    struct OpenRiskLegInput: Encodable, Sendable {
        let symbol: String
        let is_long: Bool
        let risk_pct: Double
    }

    private struct Envelope<T: Decodable>: Decodable {
        let ok: Bool
        let result: T?
        let error: String?
    }

    private static func modelsRoot(in bundle: Bundle) throws -> URL {
        if let dir = bundle.url(forResource: "models", withExtension: nil) {
            return dir
        }
        throw NSError(
            domain: "GoldDesk.EdgeAI",
            code: -10,
            userInfo: [NSLocalizedDescriptionKey: "Bundled models directory not found in app resources."]
        )
    }

    private static func readBundledText(_ manifestPath: String, root: URL) throws -> String {
        let rel = manifestPath
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "^/?models/", with: "", options: .regularExpression)
        let url = root.appendingPathComponent(rel)
        return try String(contentsOf: url, encoding: .utf8)
    }

    private static func normalizeSymbol(_ symbol: String) -> String {
        symbol.trimmingCharacters(in: .whitespacesAndNewlines)
            .uppercased()
            .replacingOccurrences(of: "=", with: "_")
    }

    /// Idempotent startup boot: loads bundled `models/manifest.json`, `nexus_router.json`,
    /// `trade_lm.json`, and any requested `preloadMarkets` into the native Rust runtime.
    static func bootFromBundle(
        bundle: Bundle = .main,
        preloadMarkets: [String] = []
    ) async throws -> BootReport {
        try await withCheckedThrowingContinuation { cont in
            queue.async {
                do {
                    let root = try modelsRoot(in: bundle)
                    let manifest: Manifest
                    if let cached = cachedManifest {
                        manifest = cached
                    } else {
                        let data = try Data(contentsOf: root.appendingPathComponent("manifest.json"))
                        manifest = try JSONDecoder().decode(Manifest.self, from: data)
                        cachedManifest = manifest
                    }

                    if !routerLoaded {
                        let raw = try readBundledText(manifest.router, root: root)
                        _ = try callFFIRawSync(["op": "load_router", "router_json": raw])
                        routerLoaded = true
                    }
                    if !tradeLmLoaded {
                        let raw = try readBundledText(manifest.trade_lm, root: root)
                        _ = try callFFIRawSync(["op": "load_trade_lm", "model_json": raw])
                        tradeLmLoaded = true
                    }
                    if let v9Map = manifest.nexus_v92 {
                        for (track, path) in v9Map where !loadedV9Tracks.contains(track) {
                            if let raw = try? readBundledText(path, root: root) {
                                _ = try? callFFIRawSync(["op": "load_v9_model", "track": track, "model_json": raw])
                                loadedV9Tracks.insert(track)
                            }
                        }
                    }
                    if let auxMap = manifest.non_decision_ai {
                        for (kind, path) in auxMap where !loadedAuxModels.contains(kind) {
                            if let raw = try? readBundledText(path, root: root) {
                                _ = try? callFFIRawSync(["op": "load_aux_model", "kind": kind, "model_json": raw])
                                loadedAuxModels.insert(kind)
                            }
                        }
                    }
                    for sym in preloadMarkets {
                        _ = try loadMarketAssetSync(symbol: sym, manifest: manifest, root: root)
                    }
                    cont.resume(returning: BootReport(
                        manifest: manifest,
                        routerLoaded: routerLoaded,
                        tradeLmLoaded: tradeLmLoaded,
                        loadedMarkets: loadedMarkets.sorted(),
                        loadedV9Tracks: loadedV9Tracks.sorted(),
                        loadedAuxModels: loadedAuxModels.sorted()
                    ))
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
    }

    /// Lazy-load one verified market or futures model from the app bundle into the native runtime.
    static func ensureMarketModel(symbol: String, bundle: Bundle = .main) async throws -> Bool {
        try await withCheckedThrowingContinuation { cont in
            queue.async {
                do {
                    let root = try modelsRoot(in: bundle)
                    let manifest: Manifest
                    if let cached = cachedManifest {
                        manifest = cached
                    } else {
                        let data = try Data(contentsOf: root.appendingPathComponent("manifest.json"))
                        manifest = try JSONDecoder().decode(Manifest.self, from: data)
                        cachedManifest = manifest
                    }
                    let ok = try loadMarketAssetSync(symbol: symbol, manifest: manifest, root: root)
                    cont.resume(returning: ok)
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
    }

    private static func loadMarketAssetSync(symbol: String, manifest: Manifest, root: URL) throws -> Bool {
        let norm = normalizeSymbol(symbol)
        if loadedMarkets.contains(norm) { return true }
        let rel: String
        if manifest.verified_markets.contains(norm) {
            rel = "markets/\(norm).json"
        } else if manifest.verified_futures_equities.contains(norm) {
            rel = "futures/\(norm).json"
        } else {
            return false
        }
        let url = root.appendingPathComponent(rel)
        guard FileManager.default.fileExists(atPath: url.path) else { return false }
        let raw = try String(contentsOf: url, encoding: .utf8)
        _ = try callFFIRawSync(["op": "load_market_model", "symbol": norm, "model_json": raw])
        loadedMarkets.insert(norm)
        return true
    }

    static func status() async throws -> Status {
        try await callDecoded(["op": "status"], as: Status.self)
    }

    static func loadMarketModel(symbol: String, modelJson: String) async throws -> [String: Any] {
        try await callJSONObject(["op": "load_market_model", "symbol": symbol, "model_json": modelJson])
    }

    static func loadTradeLm(modelJson: String) async throws -> [String: Any] {
        try await callJSONObject(["op": "load_trade_lm", "model_json": modelJson])
    }

    static func loadRouter(routerJson: String) async throws -> [String: Any] {
        try await callJSONObject(["op": "load_router", "router_json": routerJson])
    }

    static func loadV9Model(track: String, modelJson: String) async throws -> [String: Any] {
        try await callJSONObject(["op": "load_v9_model", "track": track, "model_json": modelJson])
    }

    static func decideV9Bars(
        symbol: String,
        bars: [CoreBar],
        track: String = "intraday",
        costAtr: Double? = nil,
        spread: Double? = nil
    ) async throws -> V9Decision {
        var payload: [String: Any] = [
            "op": "decide_v9_bars",
            "symbol": symbol,
            "track": track,
            "bars": encodeBars(bars),
        ]
        if let costAtr { payload["cost_atr"] = costAtr }
        if let spread { payload["spread"] = spread }
        return try await callDecoded(payload, as: V9Decision.self)
    }

    static func loadAuxModel(kind: String, modelJson: String) async throws -> [String: Any] {
        try await callJSONObject(["op": "load_aux_model", "kind": kind, "model_json": modelJson])
    }

    static func evaluateMacroRegime(input: [String: Any]) async throws -> [String: Any] {
        try await callJSONObject(["op": "evaluate_macro_regime", "input": input])
    }

    static func evaluateTilt(input: [String: Any]) async throws -> [String: Any] {
        try await callJSONObject(["op": "evaluate_tilt", "input": input])
    }

    static func evaluateTailRisk(input: [String: Any]) async throws -> [String: Any] {
        try await callJSONObject(["op": "evaluate_tail_risk", "input": input])
    }

    static func evaluateExecCost(input: [String: Any]) async throws -> [String: Any] {
        try await callJSONObject(["op": "evaluate_exec_cost", "input": input])
    }

    static func scoreNewsPulse(headline: String) async throws -> [String: Any] {
        try await callJSONObject(["op": "score_news_pulse", "headline": headline])
    }

    static func decideBars(
        symbol: String,
        bars: [CoreBar],
        peer1Bars: [CoreBar]? = nil,
        peer2Bars: [CoreBar]? = nil,
        vixZLag1: Double = 0,
        tnxRet5Lag1: Double = 0
    ) async throws -> Decision {
        var payload: [String: Any] = [
            "op": "decide_bars",
            "symbol": symbol,
            "bars": encodeBars(bars),
            "vix_z_lag1": vixZLag1,
            "tnx_ret5_lag1": tnxRet5Lag1,
        ]
        if let peer1Bars { payload["peer1_bars"] = encodeBars(peer1Bars) }
        if let peer2Bars { payload["peer2_bars"] = encodeBars(peer2Bars) }
        return try await callDecoded(payload, as: Decision.self)
    }

    static func routeDecide(
        symbol: String,
        bars: [CoreBar],
        peer1Bars: [CoreBar]? = nil,
        peer2Bars: [CoreBar]? = nil,
        context: [String: Any] = [:]
    ) async throws -> [String: Any] {
        var payload: [String: Any] = [
            "op": "route_decide",
            "symbol": symbol,
            "bars": encodeBars(bars),
            "context": context,
        ]
        if let peer1Bars { payload["peer1_bars"] = encodeBars(peer1Bars) }
        if let peer2Bars { payload["peer2_bars"] = encodeBars(peer2Bars) }
        return try await callJSONObject(payload)
    }

    static func evaluateExit(
        symbol: String,
        bars: [CoreBar],
        position: OpenPositionInput
    ) async throws -> [String: Any] {
        let posData = try JSONEncoder().encode(position)
        let posObj = try JSONSerialization.jsonObject(with: posData)
        return try await callJSONObject([
            "op": "evaluate_exit",
            "symbol": symbol,
            "bars": encodeBars(bars),
            "position": posObj,
        ])
    }

    static func allocateRisk(
        equity: Double,
        symbol: String,
        isLong: Bool,
        baseRiskPct: Double,
        forecastVolRatio: Double = 1.0,
        openLegs: [OpenRiskLegInput] = [],
        lots: Double = 0.01,
        lotStep: Double = 0.01
    ) async throws -> [String: Any] {
        let legsData = try JSONEncoder().encode(openLegs)
        let legsObj = try JSONSerialization.jsonObject(with: legsData)
        return try await callJSONObject([
            "op": "allocate_risk",
            "equity": equity,
            "symbol": symbol,
            "is_long": isLong,
            "base_risk_pct": baseRiskPct,
            "forecast_vol_ratio": forecastVolRatio,
            "open_legs": legsObj,
            "lots": lots,
            "lot_step": lotStep,
        ])
    }

    static func chatTradeLm(
        prompt: String,
        context: String = "",
        maxTokens: Int = 48
    ) async throws -> LmReply {
        try await callDecoded(
            [
                "op": "chat_lm",
                "prompt": prompt,
                "context": context,
                "max_tokens": maxTokens,
            ],
            as: LmReply.self
        )
    }

    private static func encodeBars(_ bars: [CoreBar]) -> [[String: Any]] {
        bars.map {
            [
                "time": $0.time,
                "open": $0.open,
                "high": $0.high,
                "low": $0.low,
                "close": $0.close,
                "volume": $0.volume,
            ]
        }
    }

    private static func callDecoded<T: Decodable>(_ payload: [String: Any], as type: T.Type) async throws -> T {
        try await withCheckedThrowingContinuation { cont in
            queue.async {
                do {
                    let raw = try callFFIRawSync(payload)
                    let env = try JSONDecoder().decode(Envelope<T>.self, from: Data(raw.utf8))
                    guard env.ok, let result = env.result else {
                        throw NSError(
                            domain: "GoldDesk.EdgeAI",
                            code: -2,
                            userInfo: [NSLocalizedDescriptionKey: env.error ?? "On-device Edge AI call failed."]
                        )
                    }
                    cont.resume(returning: result)
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
    }

    private static func callJSONObject(_ payload: [String: Any]) async throws -> [String: Any] {
        try await withCheckedThrowingContinuation { cont in
            queue.async {
                do {
                    let raw = try callFFIRawSync(payload)
                    guard let root = try JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any] else {
                        throw NSError(
                            domain: "GoldDesk.EdgeAI",
                            code: -1,
                            userInfo: [NSLocalizedDescriptionKey: "Invalid Edge AI JSON response."]
                        )
                    }
                    guard (root["ok"] as? Bool) == true, let result = root["result"] as? [String: Any] else {
                        let msg = root["error"] as? String ?? "On-device Edge AI call failed."
                        throw NSError(domain: "GoldDesk.EdgeAI", code: -2, userInfo: [NSLocalizedDescriptionKey: msg])
                    }
                    cont.resume(returning: result)
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
    }

    private static func callFFIRawSync(_ payload: [String: Any]) throws -> String {
        let data = try JSONSerialization.data(withJSONObject: payload)
        guard let reqStr = String(data: data, encoding: .utf8) else {
            throw NSError(domain: "GoldDesk.EdgeAI", code: -1, userInfo: [NSLocalizedDescriptionKey: "Failed to encode Edge AI request."])
        }
        var outStr: String?
        var outErr: String?
        reqStr.withCString { cstr in
            if let ptr = gd_edge_ai(cstr) {
                outStr = String(cString: ptr)
                gd_string_free(ptr)
            } else if let eptr = gd_last_error() {
                outErr = String(cString: eptr)
                gd_string_free(eptr)
            } else {
                outErr = "Native Edge AI returned null"
            }
        }
        if let outStr { return outStr }
        throw NSError(domain: "GoldDesk.EdgeAI", code: -3, userInfo: [NSLocalizedDescriptionKey: outErr ?? "Unknown error"])
    }
}
