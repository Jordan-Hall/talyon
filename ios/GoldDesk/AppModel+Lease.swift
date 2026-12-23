import DeskKit
import Foundation

/// Which device trades an MT5 account (DeskKit/AccountLease.swift has the rules).
extension AppModel {
    /// This app, as the hub tells it from the person's other devices.
    var leaseDevice: String { "\(Device.engineName)-\(installationId)" }

    static let leaseAsked = Notification.Name("DeskLeaseAsked")

    /// Before arming: why it may not, or a warning when it could not be checked.
    func checkLease() async -> (refusal: String?, warning: String?) {
        guard let state = engineState else { return (nil, nil) }
        let account = LeaseAccount(login: state.login, server: state.server)
        guard account.known else { return (nil, nil) }
        // A computer elsewhere holds its own lease: this app only reads it.
        var answer = mode == .inApp ? await takeLease(account) : await readLease(account)
        if mode == .inApp, answer == .disarmAsked {
            // A disarm asked of the last arming is not asked of this one.
            await releaseLease(account)
            answer = await takeLease(account)
        }
        return (answer.refusal, answer == .unknown ? LeaseAnswer.couldNotCheck : nil)
    }

    private var leaseHub: HubClient? { hub?.signedIn == true ? hub?.client : nil }

    private func takeLease(_ account: LeaseAccount) async -> LeaseAnswer {
        guard let hub = leaseHub else { return .noHub }
        return (try? await hub.takeLease(account, device: leaseDevice, name: Device.signInLabel(brand.name))) ?? .unknown
    }

    private func readLease(_ account: LeaseAccount) async -> LeaseAnswer {
        guard let hub = leaseHub else { return .noHub }
        return (try? await hub.readLease(account, device: leaseDevice)) ?? .unknown
    }

    private func releaseLease(_ account: LeaseAccount) async {
        guard let hub = leaseHub else { return }
        try? await hub.releaseLease(account, device: leaseDevice)
    }

    /// Runs beside this app's own engine: takes the lease when it is armed,
    /// renews it each minute, and gives it up when it is not.
    func startLease() {
        leaseKeeper?.cancel()
        leaseKeeper = Task { [weak self] in
            var renewed = Date.distantPast
            let asked = LeaseBell()
            let listener = NotificationCenter.default.addObserver(forName: AppModel.leaseAsked, object: nil, queue: .main) { _ in asked.ring() }
            defer { NotificationCenter.default.removeObserver(listener) }
            while !Task.isCancelled {
                guard let self else { return }
                if await self.followLease() { renewed = Date() }
                if self.leaseHeld != nil, asked.answer() || Date().timeIntervalSince(renewed) >= 60 {
                    renewed = Date()
                    await self.renewLease()
                }
                // A disarm asked for from another device is not kept waiting.
                for _ in 0..<10 where !Task.isCancelled && !asked.rung { try? await Task.sleep(nanoseconds: 1_000_000_000) }
            }
        }
    }

    /// The engine is stopping, so nothing here trades the account.
    func endLease() {
        leaseKeeper?.cancel()
        leaseKeeper = nil
        guard let account = leaseHeld else { return }
        leaseHeld = nil
        Task { await releaseLease(account) }
    }

    /// Whether it took one just now.
    private func followLease() async -> Bool {
        guard let client, let now = try? await client.state(), self.client === client, !Task.isCancelled else { return false }
        guard now.engine.armed else {
            if let held = leaseHeld { leaseHeld = nil; await releaseLease(held) }
            return false
        }
        let on = LeaseAccount(login: now.login, server: now.server)
        // Armed while the broker has not said which account: never read as disarmed.
        guard on.known, !on.same(leaseHeld) else { return false }
        if let held = leaseHeld { await releaseLease(held) }
        leaseHeld = on
        await renewLease()
        return true
    }

    private func renewLease() async {
        guard let account = leaseHeld, let client else { return }
        let answer = await takeLease(account)
        guard account.same(leaseHeld), self.client === client, let why = answer.ending(account.login) else { return }
        // Given up only once the engine has disarmed; a failure is tried again.
        guard (try? await client.disarm()) != nil else { return }
        leaseHeld = nil
        if answer == .disarmAsked { await releaseLease(account) }
        await refreshEngine()
        deskNote = why
        await SmartAlertNotice.tell(id: "lease-\(Int(Date().timeIntervalSince1970))", title: "Account disarmed", body: why)
    }
}

/// Rung when the hub says a disarm was asked for.
@MainActor
private final class LeaseBell {
    private(set) var rung = false
    nonisolated func ring() { Task { @MainActor in self.rung = true } }
    func answer() -> Bool { defer { rung = false }; return rung }
}
