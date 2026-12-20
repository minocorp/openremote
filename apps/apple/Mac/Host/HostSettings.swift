import CoreImage.CIFilterBuiltins
import SwiftUI

@MainActor
enum HostBinding {
    static func enabled(_ store: CoreStore) -> Binding<Bool> {
        Binding(get: { store.state.host.enabled }, set: { store.send(.hostEnabled($0)) })
    }

    static func requireBiometric(_ store: CoreStore) -> Binding<Bool> {
        Binding(
            get: { store.state.host.settings.requireBiometric },
            set: { on in
                var settings = store.state.host.settings
                settings.requireBiometric = on
                store.send(.hostSettings(settings))
            }
        )
    }

    static func lockOnEnd(_ store: CoreStore) -> Binding<Bool> {
        Binding(
            get: { store.state.host.settings.lockOnEnd },
            set: { on in
                var settings = store.state.host.settings
                settings.lockOnEnd = on
                store.send(.hostSettings(settings))
            }
        )
    }
}

struct HostSettingsRows: View {
    let host: HostStatus
    let permissions: [SetupItem]
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @State private var pairing = false

    var body: some View {
        LabeledContent(labels("settings.remote_access")) {
            Toggle(labels("settings.allow_remote_access"), isOn: HostBinding.enabled(store))
        }
        if !permissions.isEmpty {
            LabeledContent(labels("settings.permissions")) {
                VStack(alignment: .leading, spacing: Tokens.Space.s) {
                    ForEach(permissions, id: \.step) { item in
                        PermissionRow(item: item)
                    }
                }
            }
        }
        LabeledContent(labels("settings.verify")) {
            VStack(alignment: .leading) {
                Toggle(labels("settings.require_biometric"), isOn: HostBinding.requireBiometric(store))
                Toggle(labels("settings.lock_on_end"), isOn: HostBinding.lockOnEnd(store))
            }
        }
        LabeledContent(labels("settings.approved_devices")) {
            VStack(alignment: .leading, spacing: Tokens.Space.s) {
                ForEach(host.approvedDevices, id: \.keySha256) { device in
                    ApprovedDeviceRow(device: device)
                }
                Button(labels("settings.add_device")) { pairing = true }
            }
        }
        .sheet(isPresented: $pairing) {
            PairingCode(url: host.pairingURL)
        }
    }
}

private struct PermissionRow: View {
    let item: SetupItem
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        HStack(spacing: Tokens.Space.s) {
            Text(verbatim: item.title)
            if item.done {
                Image(systemName: "checkmark")
                    .foregroundStyle(.tint)
                    .accessibilityLabel(labels("settings.permission_granted"))
            } else {
                Button(labels("settings.permission_allow")) { store.send(item.action) }
            }
        }
    }
}

private struct ApprovedDeviceRow: View {
    let device: ApprovedDevice
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        HStack(spacing: Tokens.Space.s) {
            Text(verbatim: device.deviceName)
            Text(verbatim: device.userName)
                .foregroundStyle(.secondary)
            Button {
                store.send(.removeApprovedDevice(device.keySha256))
            } label: {
                Image(systemName: "minus.circle")
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(labels("settings.remove_device"))
        }
    }
}

struct PairingCode: View {
    let url: String
    @Environment(\.labels) private var labels
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: Tokens.Space.l) {
            Text(verbatim: labels("settings.pairing"))
                .font(.title3.bold())
            if let image = QRCode.image(for: url) {
                Image(decorative: image, scale: 1)
                    .interpolation(.none)
                    .resizable()
                    .frame(width: 200, height: 200)
                    .accessibilityLabel(labels("settings.pairing"))
            }
            Text(verbatim: labels("settings.pairing_hint"))
                .foregroundStyle(.secondary)
            Button(labels("common.close")) { dismiss() }
                .keyboardShortcut(.defaultAction)
        }
        .padding(Tokens.Space.xxl)
    }
}

enum QRCode {
    static func image(for text: String) -> CGImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage else { return nil }
        return CIContext().createCGImage(output, from: output.extent)
    }
}
