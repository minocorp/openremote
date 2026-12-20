import SwiftUI

struct Onboarding: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Group {
            if store.state.setup.askHosting {
                ask
            } else {
                steps
            }
        }
        .padding(Tokens.Space.xxl)
        .frame(width: 520)
    }

    private var ask: some View {
        VStack(spacing: Tokens.Space.xl) {
            Image(systemName: "desktopcomputer")
                .font(.system(size: 48))
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Text(verbatim: labels("onboarding.ask"))
                .font(.title2)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: Tokens.Space.m) {
                Button(labels("onboarding.later")) {
                    store.send(.answerHostQuestion(false))
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
                Button(labels("onboarding.enable")) { store.send(.answerHostQuestion(true)) }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
        }
    }

    private var steps: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.xl) {
            Text(verbatim: labels("onboarding.title"))
                .font(.title2.bold())
            StepList(items: store.state.setup.steps) { store.send($0) }
            HStack {
                Text(verbatim: store.state.hosting.readiness)
                    .foregroundStyle(.secondary)
                Spacer()
                Button(labels("common.close")) { dismiss() }
                    .keyboardShortcut(.defaultAction)
            }
        }
    }
}

#Preview("Ask") {
    let store = CoreFactory.preview("onboarding-ask")
    Onboarding()
        .environment(store)
}

#Preview("Steps") {
    let store = CoreFactory.preview("onboarding-input")
    Onboarding()
        .environment(store)
}
