import Observation
import QuartzCore

@Observable
@MainActor
final class CoreStore {
    private(set) var state = AppState()
    @ObservationIgnored var onNotice: (Notice) -> Void = { _ in }
    @ObservationIgnored var onOpenURL: (String) -> Void = { _ in }
    @ObservationIgnored var onCursor: (CursorUpdate) -> Void = { _ in }
    @ObservationIgnored private let channel: CoreChannel

    init(channel: CoreChannel) {
        self.channel = channel
    }

    func start() {
        channel.start { [weak self] message in
            self?.receive(message)
        }
    }

    func send(_ intent: Intent) {
        channel.send(intent)
    }

    func send(_ input: Input, to session: UInt64) {
        channel.send(input, to: session)
    }

    func perform(_ remedy: Remedy) -> RemedyOutcome {
        switch remedy.action {
        case .send(let intent):
            send(intent)
            return .finished
        case .hostKey(let details):
            return .hostKey(details)
        case .close, nil:
            return .finished
        }
    }

    func closeWindow(of session: UInt64) {
        if let session = state.session(session), session.hasClose {
            send(session.close)
        }
    }

    func attachSurface(_ layer: CAMetalLayer, to session: UInt64, size: SurfaceSize) -> Bool {
        channel.attachSurface(layer, to: session, size: size)
    }

    func resizeSurface(of session: UInt64, to size: SurfaceSize) {
        channel.resizeSurface(of: session, to: size)
    }

    func detachSurface(of session: UInt64) {
        channel.detachSurface(of: session)
    }

    private func receive(_ message: FromCore) {
        switch message.message {
        case .state(let state):
            self.state = state
        case .notice(let notice):
            onNotice(notice)
        case .openURL(let url):
            onOpenURL(url)
        case .cursor(let update):
            onCursor(update)
        case nil:
            break
        }
    }
}

enum RemedyOutcome: Equatable, Sendable {
    case finished
    case hostKey(HostKeyDetails)
}
