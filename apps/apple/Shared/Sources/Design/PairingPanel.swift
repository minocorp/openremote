import SwiftUI

struct PairingPanel: View {
    let pairing: Pairing
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @State private var name = ""
    @State private var closed: Problem?

    var body: some View {
        VStack(spacing: Tokens.Space.l) {
            Text(verbatim: labels("pairing.title"))
                .font(.title3.bold())
            Text(verbatim: labels("pairing.hint"))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            #if os(iOS)
            ScanButton()
            #endif
            NameEntry(name: $name) { store.send(.addMachine(named: name)) }
            PairingProgress(pairing: pairing, closed: $closed)
        }
        .padding(Tokens.Space.l)
        .onChange(of: pairing.checking) { _, checking in
            if checking {
                closed = nil
            }
        }
    }
}

private struct NameEntry: View {
    @Binding var name: String
    let add: () -> Void
    @Environment(\.labels) private var labels

    var body: some View {
        HStack(spacing: Tokens.Space.s) {
            TextField(labels("pairing.name"), text: $name)
                .textFieldStyle(.roundedBorder)
                .autocorrectionDisabled()
                .onSubmit(add)
            Button(labels("pairing.add"), action: add)
                .disabled(name.isEmpty)
        }
    }
}

private struct PairingProgress: View {
    let pairing: Pairing
    @Binding var closed: Problem?

    var body: some View {
        if pairing.checking {
            HStack(spacing: Tokens.Space.s) {
                ProgressView()
                Text(verbatim: pairing.status)
                    .foregroundStyle(.secondary)
            }
        } else if pairing.hasProblem, pairing.problem != closed {
            ProblemView(callout: Callout(pairing.problem)) { closed = pairing.problem }
        }
    }
}

#Preview("Add a computer") {
    let store = CoreFactory.preview("pairing-checking")
    PairingPanel(pairing: store.state.pairing)
        .environment(store)
}
