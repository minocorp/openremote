import SwiftUI

struct ApprovalWindow: View {
    let pending: (key: Data, approval: HostApproval)
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(spacing: Tokens.Space.l) {
            Text(verbatim: pending.approval.title)
                .font(.title3.bold())
            Text(verbatim: pending.approval.code.grouped)
                .font(.system(size: 40, weight: .semibold, design: .rounded))
                .monospacedDigit()
            Text(verbatim: "그 기기에 같은 번호가 보일 때만 승인하세요.\n승인을 취소할 때까지 계속 연결할 수 있어요.")
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
            HStack(spacing: Tokens.Space.m) {
                Button(labels("approval.deny")) { store.send(.decideApproval(pending.key, approve: false)) }
                    .keyboardShortcut(.cancelAction)
                Button(labels("approval.approve")) { store.send(.decideApproval(pending.key, approve: true)) }
                    .buttonStyle(.borderedProminent)
            }
            .controlSize(.large)
        }
        .padding(Tokens.Space.xxl)
        .frame(width: 400)
    }
}

struct VisitorPill: View {
    let activity: String
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        HStack(spacing: Tokens.Space.m) {
            Image(systemName: "rectangle.inset.filled.and.person.filled")
                .foregroundStyle(.tint)
            Text(verbatim: activity)
            Button(labels("host.end")) { store.send(.stopRemoteSession) }
        }
        .padding(.horizontal, Tokens.Space.l)
        .padding(.vertical, Tokens.Space.s)
        .glassEffect(.regular, in: .capsule)
    }
}

@MainActor
enum HostPanels {
    private static var panels: [NSPanel] = []

    static func show(_ store: CoreStore) {
        guard panels.isEmpty, let screen = NSScreen.main else { return }
        let labels = Labels(language: store.state.language)
        if let pending = store.state.approvals.first {
            let panel = NSPanel(contentRect: .zero, styleMask: [.titled, .closable, .fullSizeContentView, .nonactivatingPanel], backing: .buffered, defer: false)
            panel.titlebarAppearsTransparent = true
            panel.level = .floating
            panel.contentView = NSHostingView(rootView: ApprovalWindow(pending: pending).environment(store).environment(\.labels, labels))
            panel.setContentSize(panel.contentView!.fittingSize)
            panel.center()
            panel.makeKeyAndOrderFront(nil)
            panels.append(panel)
        }
        if store.state.hosting.indicator == .connected {
            let panel = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
            panel.isOpaque = false
            panel.backgroundColor = .clear
            panel.level = .statusBar
            panel.contentView = NSHostingView(rootView: VisitorPill(activity: store.state.hosting.activity).padding(8).environment(store).environment(\.labels, labels))
            let size = panel.contentView!.fittingSize
            panel.setFrame(NSRect(x: screen.frame.midX - size.width / 2, y: screen.visibleFrame.maxY - size.height - 4, width: size.width, height: size.height), display: true)
            panel.orderFrontRegardless()
            panels.append(panel)
        }
    }
}
