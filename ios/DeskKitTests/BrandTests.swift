import XCTest
@testable import DeskKit

/// The same cases as the Android BrandSymbolsTest.
final class BrandSymbolsTests: XCTestCase {
    private let tmt = ["XAUUSD", "BTCUSD", "DXY"]
    private let vantage = ["AUDUSD", "BTCUSD", "DXCM", "EURUSD", "USDX", "XAUUSD", "XAUUSD.r", "DX.test"]

    func testVantageDollarIndexIsUsdx() {
        XCTAssertEqual(BrandSymbols.resolve("DXY", broker: vantage), "USDX")
        XCTAssertEqual(BrandSymbols.resolve("XAUUSD", broker: vantage), "XAUUSD")
    }

    func testExactNamesBeatSuffixedOnes() {
        XCTAssertEqual(BrandSymbols.resolve("DXY", broker: ["DXY.cash", "DXY"]), "DXY")
        XCTAssertEqual(BrandSymbols.resolve("DXY", broker: ["DXY.cash", "USDX"]), "USDX")
        XCTAssertEqual(BrandSymbols.resolve("DXY", broker: ["EURUSD", "DXY.cash"]), "DXY.cash")
    }

    func testEachAliasIsTried() {
        for name in ["DX", "USDIDX", "usdindex", "DXY_m", "USDX+", "DXYm"] {
            XCTAssertEqual(BrandSymbols.resolve("DXY", broker: ["EURUSD", name]), name)
        }
        XCTAssertEqual(BrandSymbols.resolve("XAUUSD", broker: ["XAUUSDm", "EURUSDm"]), "XAUUSDm")
        XCTAssertEqual(BrandSymbols.resolve("XAUUSD", broker: ["GOLD", "SILVER"]), "GOLD")
    }

    func testABarePrefixIsNotAMatch() {
        XCTAssertNil(BrandSymbols.resolve("DXY", broker: ["DXCM", "DXYZ", "USDXX", "DXM"]))
        XCTAssertNil(BrandSymbols.resolve("DXY", broker: []))
    }

    func testRestrictedMarketsOfferOnlyTheBrandsThreeUnderTheirOwnNames() {
        let m = BrandSymbols.markets(broker: vantage, allowed: tmt)
        XCTAssertTrue(m.restricted)
        XCTAssertEqual(m.symbols, ["XAUUSD", "BTCUSD", "USDX"])
        XCTAssertEqual(m.label("USDX"), "DXY")
        XCTAssertEqual(m.label("XAUUSD"), "XAUUSD")
        XCTAssertEqual(m.broker("DXY"), "USDX")
        XCTAssertFalse(m.allows("EURUSD"))
        XCTAssertFalse(m.allows("DXCM"))
        XCTAssertEqual(m.offer(["USDX", "EURUSD", "BTCUSD", "XAUUSD", "XAUUSD.r"]), ["XAUUSD", "BTCUSD", "USDX"])
    }

    func testAMarketTheBrokerDoesNotListIsNotOffered() {
        let m = BrandSymbols.markets(broker: ["XAUUSD", "EURUSD"], allowed: tmt)
        XCTAssertEqual(m.symbols, ["XAUUSD"])
        XCTAssertNil(m.broker("DXY"))
    }

    func testAnEmptyAllowListChangesNothing() {
        let m = BrandSymbols.markets(broker: vantage, allowed: [])
        XCTAssertFalse(m.restricted)
        XCTAssertEqual(m.offer(vantage), vantage)
        XCTAssertEqual(m.label("USDX"), "USDX")
        XCTAssertTrue(m.allows("EURUSD"))
        XCTAssertEqual(m.symbols, [])
        XCTAssertEqual(Markets.all.offer(vantage), vantage)
    }
}

final class BrandTests: XCTestCase {
    /// Client brands are added outside this repository, so this uses whatever the tokens list.
    func testEachTargetNamesItsBrandByIdAndTheTokensSupplyTheRest() {
        for theme in Tokens.brands {
            let b = Brand(info: ["GDBrandId": theme.id, "GDBrandSymbols": "XAUUSD, BTCUSD,DXY", "GDSupportsTerminalBridge": "NO"])
            XCTAssertEqual(b.id, theme.id)
            XCTAssertEqual(b.name, theme.name)
            XCTAssertEqual(b.theme, theme)
            XCTAssertEqual(b.customerApp, theme.customerApp)
            XCTAssertEqual(b.hubTenant, theme.hubTenant)
            XCTAssertEqual(b.symbols, ["XAUUSD", "BTCUSD", "DXY"])
            XCTAssertFalse(b.supportsTerminalBridge)
        }
    }

    func testMissingOrUnknownIdsFallBackToTalyon() {
        let b = Brand(info: [:])
        XCTAssertEqual(b, .fallback)
        XCTAssertEqual(b.id, "talyon")
        XCTAssertEqual(b.name, "Talyon")
        XCTAssertEqual(b.symbols, ["XAUUSD", "BTCUSD", "DXY"])
        XCTAssertFalse(b.supportsTerminalBridge)
        XCTAssertEqual(b.theme.accentDark, 0xD9A441)
        XCTAssertEqual(Brand(info: ["GDBrandId": "nobody"]).id, "talyon")
    }
}

/// The checks Android's BrandTokensTest and ios/scripts/gen_tokens.py run,
/// here on the generated Swift the app actually reads.
final class BrandTokensTests: XCTestCase {
    private func luminance(_ rgb: RGBHex) -> Double {
        func ch(_ v: RGBHex) -> Double {
            let c = Double(v) / 255
            return c <= 0.03928 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * ch((rgb >> 16) & 0xFF) + 0.7152 * ch((rgb >> 8) & 0xFF) + 0.0722 * ch(rgb & 0xFF)
    }

    private func contrast(_ a: RGBHex, _ b: RGBHex) -> Double {
        let x = luminance(a)
        let y = luminance(b)
        return (max(x, y) + 0.05) / (min(x, y) + 0.05)
    }

    func testEveryBrandPassesTheContrastChecks() {
        XCTAssertFalse(Tokens.brands.isEmpty)
        for b in Tokens.brands {
            XCTAssertGreaterThanOrEqual(contrast(b.accentDark, Tokens.dark.background), Tokens.Contrast.accentOnDarkBackground, b.id)
            XCTAssertGreaterThanOrEqual(contrast(b.onAccentDark, b.accentDark), Tokens.Contrast.onAccentOnAccent, b.id)
            XCTAssertGreaterThanOrEqual(contrast(b.accentLight, Tokens.light.background), Tokens.Contrast.accentLightOnLightBackground, b.id)
            XCTAssertGreaterThanOrEqual(contrast(b.onAccentLight, b.accentLight), Tokens.Contrast.onAccentLightOnAccentLight, b.id)
        }
    }

    func testBrandIdsAreUniqueAndFindable() {
        XCTAssertEqual(Set(Tokens.brands.map { $0.id }).count, Tokens.brands.count)
        for b in Tokens.brands { XCTAssertEqual(Tokens.brand(id: b.id), b) }
        XCTAssertNil(Tokens.brand(id: "nobody"))
    }

    func testTheColourBlindPaletteMovesCautionAndAlarm() {
        XCTAssertEqual(Tokens.Status.cautionColourBlindDark.bg, 0xF4DC5A)
        XCTAssertEqual(Tokens.Status.alarmColourBlind.bg, 0x9C1F74)
        XCTAssertEqual(Tokens.Glyph.minus, "\u{2212}")
    }
}

final class ConnectionTests: XCTestCase {
    func testDeskAddressesAreNormalised() {
        XCTAssertEqual(DeskClient.deskURL("100.64.0.1:8791")?.absoluteString, "http://100.64.0.1:8791")
        XCTAssertEqual(DeskClient.deskURL(" https://desk.tail1234.ts.net/ ")?.absoluteString, "https://desk.tail1234.ts.net")
        XCTAssertNil(DeskClient.deskURL(""))
        XCTAssertNil(DeskClient.deskURL("ftp://desk"))
    }

    func testInAppEngineConfigIsLoopbackAndNeverArmedOnStart() throws {
        let data = try inAppHostConfig(engineId: "ios-1", token: "tok", dataDir: "/tmp/gd",
                                       link: .webTerminal(login: 5_123, server: " Vantage-Demo ", password: "pw"))
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(obj["bind"] as? String, "127.0.0.1:0")
        XCTAssertEqual(obj["require_fresh_arm"] as? Bool, true)
        let transport = try XCTUnwrap(obj["transport"] as? [String: Any])
        XCTAssertEqual(transport["kind"] as? String, "web_term")
        XCTAssertEqual(transport["server"] as? String, "Vantage-Demo")
        XCTAssertEqual(transport["login"] as? Int, 5_123)

        XCTAssertThrowsError(try inAppHostConfig(engineId: "i", token: "t", dataDir: "/d",
            link: .bridge(url: "http://100.64.0.1:8702", token: "b")))

        XCTAssertThrowsError(try inAppHostConfig(engineId: "i", token: "t", dataDir: "/d", link: .webTerminal(login: 0, server: "s", password: "p")))
        XCTAssertThrowsError(try inAppHostConfig(engineId: "i", token: "t", dataDir: "/d", link: .bridge(url: "", token: "")))
    }

    private let bundle = Data("""
    {"address":"broker.example:443","profile":{"client_build":6182,"server_build":5830,"environment":"synthetic",
     "account":{"login":5123,"mode":"demo","server":"ExampleBroker-Demo"}}}
    """.utf8)

    func testNativeMT5IsItsOwnTransportWithTheProfileFile() throws {
        let b = try NativeBundle.parse(bundle)
        XCTAssertEqual(b.login, 5_123)
        XCTAssertEqual(b.server, "ExampleBroker-Demo")
        let data = try inAppHostConfig(engineId: "i", token: "t", dataDir: "/d",
            link: .native(address: b.address, login: b.login, server: b.server, password: "pw", clientBuild: b.clientBuild, profilePath: "/d/native-profile.json"))
        let transport = try XCTUnwrap((JSONSerialization.jsonObject(with: data) as? [String: Any])?["transport"] as? [String: Any])
        XCTAssertEqual(transport["kind"] as? String, "mt5_native")
        XCTAssertEqual(transport["address"] as? String, "broker.example:443")
        XCTAssertEqual(transport["login_profile_path"] as? String, "/d/native-profile.json")
        XCTAssertEqual(transport["client_build"] as? Int, 6182)
        XCTAssertThrowsError(try inAppHostConfig(engineId: "i", token: "t", dataDir: "/d",
            link: .native(address: "", login: 1, server: "s", password: "p", clientBuild: 6182, profilePath: "/p")), "no profile, no native")
    }

    func testAProfileTheEngineWouldRefuseIsRefusedHere() {
        let old = Data(#"{"address":"a:1","profile":{"client_build":6182,"server_build":5830,"environment":"e","account":{"login":1,"server":"s"},"f28":"x"}}"#.utf8)
        XCTAssertThrowsError(try NativeBundle.parse(old))
        let otherBuild = Data(#"{"address":"a:1","profile":{"client_build":6000,"server_build":5830,"environment":"e","account":{"login":1,"server":"s"}}}"#.utf8)
        XCTAssertThrowsError(try NativeBundle.parse(otherBuild))
        XCTAssertThrowsError(try NativeBundle.parse(Data(#"{"client_build":6182}"#.utf8)), "a bare profile has no address")
    }

    func testASavedConnectionIsHonouredOrRefusedNeverReplaced() {
        XCTAssertEqual(BrokerKind.saved("native", bridgeAllowed: false), .native)
        XCTAssertEqual(BrokerKind.saved("webterm", bridgeAllowed: false), .webterm)
        XCTAssertNil(BrokerKind.saved("bridge", bridgeAllowed: false), "an unavailable bridge is not turned into the web terminal")
        XCTAssertNil(BrokerKind.saved("bridge", bridgeAllowed: true), "legacy brand flags cannot enable the retired bridge")
        XCTAssertNil(BrokerKind.saved(nil, bridgeAllowed: true))
        XCTAssertEqual(BrokerKind.native.label, "Native MT5")
        XCTAssertEqual(BrokerKind.webterm.label, "MT5 web terminal")
    }
}
