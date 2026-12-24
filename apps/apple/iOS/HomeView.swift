import SwiftUI

struct HomeView: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @State private var adding = false
    @State private var settings = false

    var body: some View {
        content
            .navigationTitle(labels("home.title"))
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button {
                        settings = true
                    } label: {
                        Label(labels("settings.title"), systemImage: "gearshape")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    if store.state.home != .pairing { Button {
                        adding = true
                    } label: {
                        Label(labels("home.add"), systemImage: "plus")
                    }
                    .popover(isPresented: $adding) {
                        AddMenu(state: store.state)
                            .padding(Tokens.Space.l)
                            .frame(minWidth: 300)
                            .presentationCompactAdaptation(.popover)
                    } }
                }
            }
            .sheet(isPresented: $settings) {
                NavigationStack {
                    PhoneSettings()
                }
            }
            .modifier(GuideSheet(shown: store.state.sessions.isEmpty))
            .onChange(of: store.state.hasGuide) { _, opened in
                if opened {
                    adding = false
                    settings = false
                }
            }
    }
}

extension HomeView {
    @ViewBuilder
    private var content: some View {
        if store.state.home == .pairing {
            FirstRun()
        } else {
            HomeContent(state: store.state)
        }
    }
}

private struct AddMenu: View {
    let state: AppState

    var body: some View {
        VStack(spacing: Tokens.Space.l) {
            if state.hasPairing {
                PairingPanel(pairing: state.pairing)
                Divider()
            }
            HiddenMachineList(hidden: state.hiddenMachines)
        }
    }
}

#Preview("Home") {
    let store = CoreFactory.preview("home-many")
    NavigationStack {
        HomeView()
    }
    .environment(store)
}
