import SwiftUI

struct AiProviderModel: Identifiable {
    let id: String
    let name: String
    let status: String
    let defaultModel: String
    let loginCommand: String
}

/// Native macOS SwiftUI AI Harness Workbench supporting all big-tier subscriptions
/// (Claude Code, OpenAI Codex, Grok/xAI, Gemini CLI, GitHub Copilot, Cursor Agent, Ollama, BYOK).
struct AiHarnessView: View {
    let symbol: String
    let timeframe: String

    @State private var providers: [AiProviderModel] = []
    @State private var selectedProvider = "claude_code"
    @State private var selectedMode = "approval_required"
    @State private var threadId = ""
    @State private var lastSeq: Int64 = 0
    @State private var prompt = ""
    @State private var transcript = ""
    @State private var pendingApprovalId: String? = nil
    @State private var pendingApprovalSummary = ""
    @State private var running = false

    private let modes = [
        ("plan", "Plan"),
        ("approval_required", "Approval"),
        ("auto", "Auto"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("AI Harness").font(.headline)
                Spacer()
                Button("Fork") { forkThread() }.disabled(threadId.isEmpty)
                Button("Refresh") { loadProviders() }
            }

            Picker("Provider", selection: $selectedProvider) {
                ForEach(providers) { p in
                    Text("\(p.name) (\(statusBadge(p.status)))").tag(p.id)
                }
            }

            Picker("Mode", selection: $selectedMode) {
                ForEach(modes, id: \.0) { id, label in
                    Text(label).tag(id)
                }
            }
            .pickerStyle(.segmented)

            if let cur = providers.first(where: { $0.id == selectedProvider }),
               cur.status != "ready_subscription" && cur.status != "ready_api_key" && cur.status != "ready_local",
               !cur.loginCommand.isEmpty {
                Text("Connect subscription: \(cur.loginCommand)")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }

            if let aprId = pendingApprovalId {
                VStack(alignment: .leading, spacing: 6) {
                    Text(pendingApprovalSummary).font(.caption).bold()
                    HStack {
                        Button("Approve") { respondApproval(aprId, approved: true) }.buttonStyle(.borderedProminent)
                        Button("Reject") { respondApproval(aprId, approved: false) }.tint(.red)
                    }
                }
                .padding(8)
                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 8))
            }

            ScrollView {
                Text(transcript.isEmpty ? "Select Claude Code, Codex, Grok, Gemini, Copilot, Cursor, or Ollama and ask about \(symbol) \(timeframe), Pine Script, or risk sizing." : transcript)
                    .font(.system(.callout, design: .monospaced))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .textSelection(.enabled)
            }
            .frame(minHeight: 200)

            HStack {
                TextField("Ask AI Harness...", text: $prompt)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { sendPrompt() }
                if running {
                    Button("Stop") {
                        _ = GDDesktopClient.shared.aiCancelTurn(threadId: threadId)
                        running = false
                    }.tint(.red)
                } else {
                    Button("Send") { sendPrompt() }.buttonStyle(.borderedProminent)
                }
            }
        }
        .padding(10)
        .onAppear { loadProviders() }
    }

    private func statusBadge(_ s: String) -> String {
        switch s {
        case "ready_subscription": return "Sub Ready"
        case "ready_api_key": return "Key Ready"
        case "ready_local": return "Local"
        case "needs_login": return "Sign In"
        default: return "Install CLI"
        }
    }

    private func loadProviders() {
        let raw = GDDesktopClient.shared.aiDiscoverProvidersJSON()
        guard let data = raw.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let list = obj["providers"] as? [[String: Any]] else { return }
        providers = list.compactMap { item in
            guard let id = item["id"] as? String, let name = item["name"] as? String else { return nil }
            return AiProviderModel(
                id: id,
                name: name,
                status: item["status"] as? String ?? "not_installed",
                defaultModel: item["default_model"] as? String ?? "",
                loginCommand: item["login_command"] as? String ?? ""
            )
        }
    }

    private func ensureThread() {
        if !threadId.isEmpty { return }
        let model = providers.first(where: { $0.id == selectedProvider })?.defaultModel ?? ""
        let req = "{\"title\":\"\(symbol) \(timeframe)\",\"provider\":\"\(selectedProvider)\",\"model\":\"\(model)\",\"mode\":\"\(selectedMode)\"}"
        let raw = GDDesktopClient.shared.aiCreateThread(reqJSON: req)
        if let data = raw.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let id = obj["id"] as? String {
            threadId = id
            lastSeq = 0
        }
    }

    private func forkThread() {
        let raw = GDDesktopClient.shared.aiForkThread(sourceThreadId: threadId, title: "\(symbol) Branch")
        if let data = raw.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let id = obj["id"] as? String {
            threadId = id
            lastSeq = 0
            transcript += "\n--- Forked new branch thread ---\n"
        }
    }

    private func sendPrompt() {
        let text = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        ensureThread()
        prompt = ""
        transcript += "\n> \(text)\n"
        running = true
        let ctx = "{\"symbol\":\"\(symbol)\",\"timeframe\":\"\(timeframe)\"}"
        _ = GDDesktopClient.shared.aiSendTurn(threadId: threadId, prompt: text, contextJSON: ctx)
        Task {
            while running {
                try? await Task.sleep(nanoseconds: 120_000_000)
                pollOnce()
            }
        }
    }

    private func pollOnce() {
        let raw = GDDesktopClient.shared.aiPollEvents(threadId: threadId, afterSeq: lastSeq)
        guard let data = raw.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let evs = obj["events"] as? [[String: Any]] else { return }
        for ev in evs {
            if let seq = ev["seq"] as? Int64, seq > lastSeq { lastSeq = seq }
            let kind = ev["type"] as? String ?? ""
            if kind == "text_delta", let delta = ev["delta"] as? String {
                transcript += delta
            } else if kind == "approval_requested", let aid = ev["approval_id"] as? String {
                pendingApprovalId = aid
                pendingApprovalSummary = ev["summary"] as? String ?? "Approve tool action?"
            } else if kind == "turn_error", let msg = ev["message"] as? String {
                transcript += "\n[Error] \(msg)\n"
                running = false
            } else if kind == "turn_completed" || kind == "turn_cancelled" {
                running = false
            }
        }
    }

    private func respondApproval(_ id: String, approved: Bool) {
        _ = GDDesktopClient.shared.aiRespondApproval(threadId: threadId, approvalId: id, approved: approved)
        pendingApprovalId = nil
    }
}
