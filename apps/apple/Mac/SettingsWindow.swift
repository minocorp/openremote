import SwiftUI

struct SettingsWindow: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.appVersion) private var appVersion

    var body: some View {
        let state = store.state
        Form {
            ForEach(state.approvals, id: \.key) { pending in
                ApprovalPanel(key: pending.key, approval: pending.approval)
            }
            HostSettingsRows(host: state.host, permissions: state.setup.steps)
            LabeledContent(labels("settings.view")) {
                VStack(alignment: .leading) {
                    Toggle(labels("settings.save_last_screen"), isOn: saveLastScreen)
                    Toggle(labels("settings.data_saver"), isOn: dataSaver)
                }
            }
            LabeledContent(labels("settings.updates")) {
                VStack(alignment: .leading) {
                    Toggle(labels("settings.check_for_updates"), isOn: checkForUpdates)
                    Button(labels("settings.check_now")) { Updates.checkNow() }
                        .buttonStyle(.link)
                }
            }
            LabeledContent(labels("settings.version")) {
                VStack(alignment: .leading) {
                    Text(verbatim: appVersion)
                    Button(labels("settings.copy_diagnostics")) { store.send(.diagnostics) }
                    Button(labels("settings.licenses")) { store.send(.openHelp("settings.licenses")) }
                }
                .buttonStyle(.link)
            }
        }
        .formStyle(.columns)
        .padding(Tokens.Space.xl)
        .frame(width: 560)
        .navigationTitle(labels("settings.title"))
    }

    private var saveLastScreen: Binding<Bool> {
        Binding(
            get: { store.state.settings.saveLastScreen },
            set: { on in
                var settings = store.state.settings
                settings.saveLastScreen = on
                store.send(.settings(settings))
            }
        )
    }

    private var checkForUpdates: Binding<Bool> {
        Binding(
            get: { store.state.settings.checkForUpdates },
            set: { on in
                var settings = store.state.settings
                settings.checkForUpdates = on
                store.send(.settings(settings))
            }
        )
    }

    private var dataSaver: Binding<Bool> {
        Binding(
            get: { store.state.settings.dataSaver },
            set: { on in
                var settings = store.state.settings
                settings.dataSaver = on
                store.send(.settings(settings))
            }
        )
    }
}

#Preview("Settings") {
    let store = CoreFactory.preview("settings-approval-request")
    SettingsWindow()
        .environment(store)
}
