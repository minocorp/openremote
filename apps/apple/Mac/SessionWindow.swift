import AppKit
import SwiftUI

struct SessionWindow: View {
    let id: UInt64?
    @Environment(CoreStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var window: NSWindow?
    @State private var last: Session?

    var body: some View {
        if let id, let session = store.state.session(id) ?? last {
            SessionWindowContent(session: session)
                .background(
                    WindowReader { found in
                        window = found
                        CardZoom.open(found, from: session.machine)
                    }
                )
                .onDisappear { store.closeWindow(of: id) }
                .onChange(of: store.state.session(id), initial: true) { _, listed in
                    if let listed {
                        last = listed
                    } else {
                        end(session)
                    }
                }
        } else {
            Color.clear
                .onAppear { dismiss() }
        }
    }
}

struct SessionWindowContent: View {
    let session: Session
    @Environment(CoreStore.self) private var store
    @State private var capsuleShown: Bool
    @State private var fullScreen = false
    @State private var reveal: Task<Void, Never>?

    init(session: Session, capsuleShown: Bool = false) {
        self.session = session
        _capsuleShown = State(initialValue: capsuleShown)
    }

    var body: some View {
        SessionScreen(session: session) {
            if capsuleShown {
                SessionCapsule(session: session)
                    .padding(.top, Tokens.Space.s)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .overlay {
            if let ended = UserDefaults.standard.string(forKey: "ended") {
                EndedPanel(title: ended, close: session.close)
            }
        }
        .toolbar {
            if UserDefaults.standard.string(forKey: "ended") == nil {
                ToolbarItemGroup(placement: .primaryAction) {
                    if session.phase.phase == .streaming(.init()) {
                        SessionToolButtons(session: session)
                    }
                }
            }
        }
        .navigationTitle(session.title)
        .background(FullScreenReader(fullScreen: $fullScreen))
        .onContinuousHover(perform: hover)
        .onChange(of: session.incoming.count) { old, new in
            if fullScreen, new > old {
                show(for: Tokens.Capsule.filesReveal)
            }
        }
        .onChange(of: fullScreen) { _, on in
            capsuleShown = false
            KeyboardCapture.apply(session.capture, fullScreen: on)
        }
        .onChange(of: session.capture) { _, capture in
            KeyboardCapture.apply(capture, fullScreen: fullScreen)
        }
        .dropDestination(for: URL.self) { files, _ in
            store.send(.sendFiles(session.id, paths: files.map { $0.path(percentEncoded: false) }))
            return true
        }
    }

    private func hover(_ phase: HoverPhase) {
        guard fullScreen else { return }
        switch phase {
        case .active(let point) where point.y <= Tokens.Capsule.revealEdge:
            show(after: Tokens.Capsule.revealDwell)
        case .active(let point) where point.y > Tokens.Space.xxl * 3:
            hide()
        case .active:
            break
        case .ended:
            hide()
        }
    }

    private func show(after dwell: TimeInterval) {
        guard reveal == nil, !capsuleShown else { return }
        reveal = Task {
            try? await Task.sleep(for: .seconds(dwell))
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: Tokens.Motion.Capsule.duration)) { capsuleShown = true }
            reveal = nil
        }
    }

    private func show(for duration: TimeInterval) {
        withAnimation(.easeOut(duration: Tokens.Motion.Capsule.duration)) { capsuleShown = true }
        reveal?.cancel()
        reveal = Task {
            try? await Task.sleep(for: .seconds(duration))
            guard !Task.isCancelled else { return }
            hide()
        }
    }

    private func hide() {
        reveal?.cancel()
        reveal = nil
        withAnimation(.easeOut(duration: Tokens.Motion.Capsule.duration)) { capsuleShown = false }
    }
}

private struct EndedPanel: View {
    let title: String
    let close: Intent
    @Environment(CoreStore.self) private var store

    var body: some View {
        ZStack {
            Color.black.opacity(0.55)
            VStack(spacing: Tokens.Space.l) {
                Text(verbatim: title)
                    .font(.title3)
                HStack(spacing: Tokens.Space.m) {
                    Button { store.send(close) } label: { Text(verbatim: "창 닫기") }
                        .keyboardShortcut(.cancelAction)
                    Button {} label: { Text(verbatim: "다시 연결") }
                        .buttonStyle(.borderedProminent)
                        .keyboardShortcut(.defaultAction)
                }
                .controlSize(.large)
            }
            .padding(Tokens.Space.xxl)
            .background(.regularMaterial, in: .rect(cornerRadius: 20))
        }
    }
}

@MainActor
enum KeyboardCapture {
    private static let captured: NSApplication.PresentationOptions = [.disableProcessSwitching, .disableHideApplication]

    static func apply(_ capture: InputCapture, fullScreen: Bool) {
        let options = NSApp.presentationOptions
        guard options.contains(.autoHideDock) || options.contains(.hideDock) else { return }
        NSApp.presentationOptions =
            capture == .fullKeyboard && fullScreen ? options.union(captured) : options.subtracting(captured)
    }
}

private struct FullScreenReader: NSViewRepresentable {
    @Binding var fullScreen: Bool

    func makeNSView(context: Context) -> WindowWatcher {
        WindowWatcher()
    }

    func updateNSView(_ view: WindowWatcher, context: Context) {
        view.onChange = { fullScreen = $0 }
    }
}

private final class WindowWatcher: NSView {
    var onChange: (Bool) -> Void = { _ in }
    private var observers: [NSObjectProtocol] = []

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        guard let window else { return }
        observers = [NSWindow.didEnterFullScreenNotification, NSWindow.didExitFullScreenNotification].map { name in
            NotificationCenter.default.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.report()
                }
            }
        }
    }

    private func report() {
        onChange(window?.styleMask.contains(.fullScreen) == true)
    }
}

extension SessionWindow {
    private func end(_ session: Session) {
        guard let window else {
            dismiss()
            return
        }
        CardZoom.close(window, to: session.machine) { dismiss() }
    }
}

#Preview("Session") {
    let store = CoreFactory.preview("session-streaming")
    if let session = store.state.sessions.first {
        SessionWindowContent(session: session, capsuleShown: true)
            .environment(store)
            .frame(width: 960, height: 600)
    }
}
