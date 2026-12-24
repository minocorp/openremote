import SwiftUI

struct SessionScreen<TopBar: View>: View {
    let session: Session
    let fullBleed: Edge.Set
    let topBar: TopBar

    init(session: Session, fullBleed: Edge.Set = [], @ViewBuilder topBar: () -> TopBar) {
        self.session = session
        self.fullBleed = fullBleed
        self.topBar = topBar()
    }

    var body: some View {
        ZStack {
            ScreenBackdrop(
                path: session.thumbnailPath,
                version: session.thumbnailVersion,
                style: session.stage.backdrop
            )
            SessionSurface(session: session.id, capture: session.capture)
                .accessibilityLabel(session.screenLabel)
            if session.phase.phase != .streaming(.init()) {
                Color.black.opacity(0.45)
            }
            StageOverlay(session: session)
        }
        .overlay(alignment: .bottomLeading) {
            StatsOverlayPanel(session: session)
        }
        .ignoresSafeArea(edges: fullBleed)
        .overlay(alignment: .top) {
            VStack(spacing: 0) {
                topBar
                NoticeBand(session: session)
            }
        }
        .onChange(of: session.stage.text, initial: true) { _, text in
            if !text.isEmpty {
                AccessibilityNotification.Announcement(text).post()
            }
        }
    }
}

private struct StageOverlay: View {
    let session: Session
    @Environment(CoreStore.self) private var store
    @Environment(\.progressDelay) private var delay

    var body: some View {
        let stage = session.stage
        switch session.phase.phase {
        case .starting, .authenticating, nil:
            ReconnectingPill(text: stage.text, close: session.close)
        case .awaitingApproval:
            ApprovalWait(stage: stage, close: session.close)
        case .awaitingTakeOver:
            Color.clear.onAppear { store.send(.takeOver(session.id)) }
        case .reconnecting:
            ReconnectingPill(text: stage.text, close: session.close)
        case .streaming:
            EmptyView()
        }
    }
}

private struct ConnectingPanel: View {
    let text: String
    let close: Intent
    let delay: TimeInterval
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(spacing: Tokens.Space.l) {
            DelayedProgress(text: text, delay: delay)
            Text(verbatim: text)
                .font(.title3)
                .multilineTextAlignment(.center)
            #if os(macOS)
            Button(labels("phase.awaiting_approval.action")) { store.send(close) }
                .keyboardShortcut(.cancelAction)
            #endif
        }
        .padding(Tokens.Space.xxl)
        .background(.regularMaterial, in: .rect(cornerRadius: 24))
        .padding(Tokens.Space.xl)
    }
}

private struct DelayedProgress: View {
    let text: String
    @State private var shown: Bool
    private let delay: TimeInterval

    init(text: String, delay: TimeInterval) {
        self.text = text
        self.delay = delay
        _shown = State(initialValue: delay <= 0)
    }

    var body: some View {
        ProgressView()
            .controlSize(.large)
            .opacity(shown ? 1 : 0)
            .accessibilityLabel(text)
            .task {
                try? await Task.sleep(for: .seconds(delay))
                shown = true
            }
    }
}

private struct ApprovalWait: View {
    let stage: StageView
    let close: Intent
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(spacing: Tokens.Space.l) {
            Text(verbatim: stage.text)
                .font(.title3)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 280)
            Text(verbatim: stage.code.grouped)
                .font(.system(Tokens.Typography.approvalCode, design: .monospaced, weight: .semibold))
                .monospacedDigit()
                .accessibilityLabel(stage.code.spoken)
            #if os(macOS)
            Button(labels("phase.awaiting_approval.action")) { store.send(close) }
                .keyboardShortcut(.cancelAction)
            #endif
        }
        .padding(Tokens.Space.xxl)
        .background(.regularMaterial, in: .rect(cornerRadius: 24))
        .padding(Tokens.Space.xl)
    }
}

private struct TakeOverPrompt: View {
    let text: String
    let session: UInt64
    let close: Intent
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(spacing: Tokens.Space.l) {
            Text(verbatim: text)
                .font(.title3)
                .multilineTextAlignment(.center)
            HStack(spacing: Tokens.Space.m) {
                Button(labels("phase.awaiting_take_over.cancel")) { store.send(close) }
                    .keyboardShortcut(.cancelAction)
                Button(labels("phase.awaiting_take_over.action")) { store.send(.takeOver(session)) }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(Tokens.Space.xxl)
        .background(.regularMaterial, in: .rect(cornerRadius: Tokens.Radius.popover))
        .padding(Tokens.Space.xl)
    }
}

private struct ReconnectingPill: View {
    let text: String
    let close: Intent
    @State private var late = false
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        HStack(spacing: Tokens.Space.m) {
            ProgressView()
                .controlSize(.small)
            Text(verbatim: text)
            Button(labels("phase.reconnecting.action")) { store.send(close) }
        }
        .padding(.horizontal, Tokens.Space.l)
        .padding(.vertical, Tokens.Space.s)
        .background(.regularMaterial, in: .capsule)
        .opacity(late ? 1 : 0)
        .task {
            try? await Task.sleep(for: .seconds(1))
            late = true
        }
    }
}

private struct NoticeBand: View {
    let session: Session
    @Environment(CoreStore.self) private var store
    @State private var collapsed = false

    var body: some View {
        if !collapsed, session.hasNotice {
            let notice = session.notice
            HStack(spacing: Tokens.Space.m) {
                Text(verbatim: notice.title)
                    .font(.callout)
                if notice.hasRemedy {
                    Button(notice.remedy.text) { _ = store.perform(notice.remedy) }
                        .buttonStyle(.borderless)
                        .font(.callout)
                }
            }
            .padding(.horizontal, Tokens.Space.l)
            .padding(.vertical, Tokens.Space.s)
            .background(.regularMaterial, in: .capsule)
            .padding(.horizontal, Tokens.Space.l)
            .padding(.top, Tokens.Space.m)
            .onAppear { AccessibilityNotification.Announcement(notice.title).post() }
            .task {
                try? await Task.sleep(for: .seconds(Tokens.Notice.collapse))
                withAnimation(.easeOut(duration: Tokens.Motion.Capsule.duration)) { collapsed = true }
            }
        }
    }
}

extension SessionScreen where TopBar == EmptyView {
    init(session: Session) {
        self.init(session: session) { EmptyView() }
    }
}

#Preview("Awaiting approval") {
    let store = CoreFactory.preview("session-awaiting-approval")
    if let session = store.state.sessions.first {
        SessionScreen(session: session)
            .environment(store)
            .frame(width: 960, height: 600)
    }
}
