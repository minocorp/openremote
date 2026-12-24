import SwiftUI

struct SettingsWindow: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.appVersion) private var appVersion

    var body: some View {
        let state = store.state
        Form {
            HostSettingsRows(host: state.host, permissions: state.setup.steps)
            Section(labels("settings.view")) {
                Toggle(labels("settings.save_last_screen"), isOn: saveLastScreen)
                Toggle(labels("settings.data_saver"), isOn: dataSaver)
            }
            Section(labels("settings.updates")) {
                Toggle(labels("settings.check_for_updates"), isOn: checkForUpdates)
                LabeledContent("OpenRemote \(appVersion)") {
                    Button(labels("settings.check_now")) { Updates.checkNow() }
                }
            }
            Section {
                HStack {
                    Button(labels("settings.copy_diagnostics")) { store.send(.diagnostics) }
                    Spacer()
                    Button(labels("settings.licenses")) { store.send(.openHelp("settings.licenses")) }
                }
                .buttonStyle(.link)
            }
        }
        .formStyle(.grouped)
        .frame(width: 520, height: 640)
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
