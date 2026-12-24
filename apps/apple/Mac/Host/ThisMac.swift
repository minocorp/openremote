import SwiftUI

struct ThisMac: View {
    @Environment(CoreStore.self) private var store
    @State private var pairing = false
    @AppStorage("pairing.asked") private var asked = false

    var body: some View {
        let host = store.state.host
        let steps = store.state.setup.steps
        let ready = steps.allSatisfy(\.done)
        VStack(alignment: .leading, spacing: Tokens.Space.xl) {
            HStack(spacing: Tokens.Space.l) {
                Toggle(isOn: enabled) { Text(verbatim: "다른 기기에서 이 Mac에 접속 허용") }
                    .toggleStyle(.switch)
                Spacer()
                Button {
                    asked = true
                    if !host.enabled { enabled.wrappedValue = true }
                } label: { Text(verbatim: "iPhone·iPad 연결…") }
            }
            if host.enabled, !ready {
                SetupChecklist(items: steps) { store.send($0) }
            }
        }
        .onChange(of: asked && host.enabled && ready && !host.pairingURL.isEmpty, initial: true) { _, go in
            if go { pairing = true; asked = false }
        }
        .padding(.horizontal, Tokens.Space.xl)
        .padding(.vertical, Tokens.Space.l)
        .sheet(isPresented: $pairing) { PairingCode(url: host.pairingURL) }
    }

    private var enabled: Binding<Bool> {
        Binding(
            get: { store.state.host.enabled },
            set: { on in store.send(store.state.setup.askHosting ? .answerHostQuestion(on) : .hostEnabled(on)) }
        )
    }
}
