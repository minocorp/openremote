import SwiftUI

struct SessionView: View {
    let id: UInt64
    @Environment(CoreStore.self) private var store
    @State private var last: Session?
    @State private var assist = Assist.shared
    @State private var keyboard: CGFloat = 0
    @AppStorage("trackpad") private var trackpad = false

    init(id: UInt64, capsuleShown: Bool = false) {
        self.id = id
    }

    var body: some View {
        if let session = store.state.session(id) ?? last {
            GeometryReader { proxy in
                let safe = proxy.safeAreaInsets
                let landscape = proxy.size.width > proxy.size.height
                let full = CGSize(width: proxy.size.width + safe.leading + safe.trailing, height: proxy.size.height + safe.top + safe.bottom)
                let top = landscape || UIDevice.current.userInterfaceIdiom == .pad ? 0 : safe.top
                let bottom = landscape ? 0 : safe.bottom + 60
                let side = landscape ? max(safe.leading, 64) : 0
                let left = safe.leading > 0 ? side : 0
                ZStack(alignment: .topLeading) {
                    Color.black
                    ZStack(alignment: .top) {
                        Picture(session: session)
                        Stage(
                            session: session.id,
                            capture: session.capture,
                            desktop: desktop(session),
                            covered: max(0, keyboard - bottom),
                            caret: assist.focus.caret,
                            trackpad: trackpad
                        )
                        .accessibilityLabel(session.screenLabel)
                        if Zoom.shared.panel {
                            Color.clear.contentShape(.rect).onTapGesture { Zoom.shared.panel = false }
                        }
                        if let ending {
                            Ended(cause: ending.cause)
                        } else {
                            PhaseOverlay(session: session, landscape: landscape)
                        }
                    }
                    .frame(width: full.width - side - left, height: full.height - top - bottom)
                    .offset(x: left, y: top)
                    if landscape {
                        SessionBar(session: session, vertical: true, trackpad: $trackpad, ended: ending?.cause, dismiss: ending?.dismiss)
                            .padding(.vertical, 24)
                            .frame(width: side)
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
                            .opacity(keyboard > 0 ? 0 : 1)
                    } else {
                        SessionBar(session: session, vertical: false, trackpad: $trackpad, ended: ending?.cause, dismiss: ending?.dismiss)
                            .padding(.horizontal, 16)
                            .frame(height: 48)
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                            .padding(.bottom, max(safe.bottom - 6, 8))
                            .opacity(keyboard > 0 ? 0 : 1)
                    }
                }
                .frame(width: full.width, height: full.height)
                .offset(x: -safe.leading, y: -safe.top)
            }
            .ignoresSafeArea(.keyboard)
            .statusBarHidden(ending == nil && UIDevice.current.userInterfaceIdiom == .pad)
            .preferredColorScheme(.dark)
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)) { note in
                guard let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else { return }
                let full = CGSize(width: 0, height: UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.screen.bounds.height }.first ?? 874)
                let height = max(0, full.height - frame.minY)
                withAnimation(.easeOut(duration: 0.25)) { keyboard = height < 80 ? 0 : height }
            }
            .onAppear { assist.start() }
            .onDisappear { assist.stop() }
            .onChange(of: store.state.session(id), initial: true) { _, listed in
                if listed?.phase.phase != .streaming(.init()) {
                    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                }
                if let listed { last = listed }
            }
        }
    }

    private var ending: CardEnding? {
        guard store.state.session(id) == nil, let last,
            let machine = store.state.machines.first(where: { $0.id == last.machine }), machine.hasEnding
        else { return nil }
        return machine.ending
    }

    private func desktop(_ session: Session) -> CGSize {
        guard let display = session.displays.first(where: { $0.id == session.activeDisplay }) ?? session.displays.first else {
            return assist.desktop
        }
        return CGSize(width: CGFloat(display.logicalSize.width), height: CGFloat(display.logicalSize.height))
    }
}

private struct Picture: View {
    let session: Session

    var body: some View {
        if session.phase.phase != .streaming(.init()),
            let image = ThumbnailCache.shared.image(at: session.thumbnailPath, version: session.thumbnailVersion)
        {
            Image(decorative: image, scale: 1)
                .resizable()
                .scaledToFit()
                .frame(maxHeight: .infinity, alignment: .top)
        }
    }
}

private struct PhaseOverlay: View {
    let session: Session
    let landscape: Bool

    var body: some View {
        switch session.phase.phase {
        case .streaming: EmptyView()
        case .awaitingApproval:
            Veil {
                Text(verbatim: session.stage.text).multilineTextAlignment(.center)
                Text(verbatim: session.stage.code.grouped).font(.system(size: 40, weight: .semibold).monospacedDigit())
            }
        case .awaitingTakeOver:
            TakeOver(session: session)
        default:
            if landscape {
                Late {
                    Veil {
                        ProgressView()
                        Text(verbatim: session.stage.text)
                    }
                }
            } else {
                Color.black.opacity(0.5)
            }
        }
    }
}

private struct Ended: View {
    let cause: EndCause
    @Environment(CoreStore.self) private var store

    var body: some View {
        Veil {
            Text(verbatim: cause.title).multilineTextAlignment(.center)
            if cause.hasRemedy {
                Button(cause.remedy.text) { _ = store.perform(cause.remedy) }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
            }
        }
    }
}

private struct TakeOver: View {
    let session: Session
    @Environment(CoreStore.self) private var store

    var body: some View {
        Veil { EmptyView() }
            .onAppear { store.send(.takeOver(session.id)) }
    }
}

private struct Veil<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ZStack {
            Color.black.opacity(0.5)
            VStack(spacing: Tokens.Space.l) { content }
                .font(.title3)
                .padding(Tokens.Space.xl)
                .background(.regularMaterial, in: .rect(cornerRadius: 28))
                .padding(Tokens.Space.xl)
        }
    }
}

struct Late<Content: View>: View {
    @ViewBuilder let content: Content
    @State private var shown = false

    var body: some View {
        content
            .opacity(shown ? 1 : 0)
            .task {
                try? await Task.sleep(for: .seconds(0.7))
                withAnimation { shown = true }
            }
    }
}
