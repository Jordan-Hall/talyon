import XCTest
@testable import DeskKit

private actor DeferredRefresh {
    private var reply: CheckedContinuation<HubTokens, Error>?
    private var started: [CheckedContinuation<Void, Never>] = []
    func run() async throws -> HubTokens {
        try await withCheckedThrowingContinuation { continuation in
            reply = continuation
            started.forEach { $0.resume() }
            started = []
        }
    }
    func waitUntilStarted() async {
        if reply != nil { return }
        await withCheckedContinuation { started.append($0) }
    }
    func finish(_ result: Result<HubTokens, Error>) {
        let continuation = reply
        reply = nil
        continuation?.resume(with: result)
    }
}

final class HubAuthLifecycleTests: XCTestCase {
    func testRefreshCannotMoveTheSameMemberToAnotherTenant() async throws {
        let store = MemoryTokenStore()
        let original: HubTokens = { var value = hubTokens(1, expiresIn: 0); value.user.tenantId = "tmt"; return value }()
        let moved: HubTokens = { var value = hubTokens(2); value.user.tenantId = "other"; return value }()
        let auth = HubAuth(store: store) { _ in moved }
        await auth.accept(original)
        do { _ = try await auth.accessToken(); XCTFail("Refresh cannot change the reviewed tenant") } catch {}
        XCTAssertNil(store.saved)
    }
    func testRefreshCannotChangeTheAuthoritativeMember() async throws {
        let store = MemoryTokenStore()
        let other: HubTokens = {
            var tokens = hubTokens(2)
            tokens.user.id = 9
            return tokens
        }()
        let auth = HubAuth(store: store) { _ in other }
        await auth.accept(hubTokens(1, expiresIn: 0))
        do { _ = try await auth.accessToken(); XCTFail("A refresh must preserve its original member") } catch {}
        XCTAssertNil(store.saved, "A mismatched refresh must require a new sign-in")
    }
    func testOldRefreshSuccessCannotReplaceANewLogin() async throws {
        let gate = DeferredRefresh()
        let store = MemoryTokenStore()
        let auth = HubAuth(store: store) { _ in try await gate.run() }
        await auth.accept(hubTokens(1, expiresIn: 0))
        let earlier = Task { try await auth.accessToken() }
        await gate.waitUntilStarted()
        await auth.accept(hubTokens(9))
        await gate.finish(.success(hubTokens(2)))
        do { _ = try await earlier.value; XCTFail("An earlier refresh cannot become the new member session") } catch {}
        let token = try await auth.accessToken()
        XCTAssertEqual(token, "a9")
        XCTAssertEqual(store.saved?.refreshToken, "r9")
    }
    func testOldRefreshRefusalCannotSignOutANewLogin() async throws {
        let gate = DeferredRefresh()
        let store = MemoryTokenStore()
        let auth = HubAuth(store: store) { _ in try await gate.run() }
        await auth.accept(hubTokens(1, expiresIn: 0))
        let earlier = Task { try await auth.accessToken() }
        await gate.waitUntilStarted()
        await auth.accept(hubTokens(9))
        await gate.finish(.failure(HubError(status: 401, message: "earlier refresh revoked")))
        do { _ = try await earlier.value; XCTFail("The earlier refresh should fail") } catch {}
        let token = try await auth.accessToken()
        let reason = await auth.endedReason
        XCTAssertEqual(token, "a9")
        XCTAssertEqual(store.saved?.refreshToken, "r9")
        XCTAssertNil(reason)
    }
}
