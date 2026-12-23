import SwiftUI

struct PhoneSettings: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @Environment(\.appVersion) private var appVersion
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Form {
            Section(labels("settings.view")) {
                Toggle(labels("settings.save_last_screen"), isOn: saveLastScreen)
                Toggle(labels("settings.data_saver"), isOn: dataSaver)
            }
            Section(labels("settings.version")) {
                LabeledContent(labels("settings.version"), value: appVersion)
                Button(labels("settings.copy_diagnostics")) { store.send(.diagnostics) }
                Button(labels("settings.licenses")) { store.send(.openHelp("settings.licenses")) }
            }
        }
        .navigationTitle(labels("settings.title"))
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button(labels("common.close")) { dismiss() }
            }
        }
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
    let store = CoreFactory.preview("settings-host-ready")
    NavigationStack {
        PhoneSettings()
    }
    .environment(store)
}
