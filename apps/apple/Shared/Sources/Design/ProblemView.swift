import SwiftUI

struct Callout: Equatable, Sendable {
    let title: String
    let remedy: Remedy?
}

extension Callout {
    init(_ problem: Problem) {
        self.init(title: problem.title, remedy: problem.hasRemedy ? problem.remedy : nil)
    }

    init(_ hidden: HiddenMachine) {
        self.init(title: hidden.title, remedy: hidden.hasRemedy ? hidden.remedy : nil)
    }

    init(_ cause: EndCause) {
        self.init(title: cause.title, remedy: cause.hasRemedy ? cause.remedy : nil)
    }
}

struct ProblemView: View {
    let callout: Callout
    var done: () -> Void = {}
    @Environment(CoreStore.self) private var store
    @State private var hostKey: HostKeyDetails?

    var body: some View {
        VStack(spacing: Tokens.Space.l) {
            Text(verbatim: callout.title)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            if let hostKey {
                HostKeyPanel(details: hostKey, done: done)
            } else if let remedy = callout.remedy {
                Button(remedy.text) { act(remedy) }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(Tokens.Space.l)
        .frame(maxWidth: 320)
        .onAppear {
            AccessibilityNotification.Announcement(callout.title).post()
        }
    }

    private func act(_ remedy: Remedy) {
        switch store.perform(remedy) {
        case .finished: done()
        case .hostKey(let details): hostKey = details
        }
    }
}

private struct HostKeyPanel: View {
    let details: HostKeyDetails
    let done: () -> Void
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(spacing: Tokens.Space.m) {
            VStack(spacing: Tokens.Space.xs) {
                Text(verbatim: labels("problem.host_key_changed.pinned"))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text(verbatim: details.pinned)
                    .font(.caption.monospaced())
                    .multilineTextAlignment(.center)
                    .textSelection(.enabled)
            }
            Button(labels("problem.host_key_changed.forget"), role: .destructive) {
                store.send(details.forget)
                done()
            }
        }
    }
}

#Preview("Problem") {
    let store = CoreFactory.preview("problem-not-allowed-other-owner")
    if let hidden = store.state.hiddenMachines.first {
        ProblemView(callout: Callout(hidden))
            .environment(store)
    }
}
