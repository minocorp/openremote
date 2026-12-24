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
        if host.enabled {
            Section(labels("settings.verify")) {
                Toggle(isOn: HostBinding.requireBiometric(store)) {
                    Text(verbatim: labels("settings.require_biometric"))
                    Text(verbatim: "생체 인증이 없는 기기는 연결할 수 없어요")
                }
                if host.settings.requireBiometric {
                    ForEach(host.approvedDevices, id: \.keySha256) { device in
                        ApprovedDeviceRow(device: device)
                    }
                }
                Toggle(labels("settings.lock_on_end"), isOn: HostBinding.lockOnEnd(store))
            }
        }
    }
}

private struct PermissionRow: View {
    let item: SetupItem
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        LabeledContent(item.title) {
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
        LabeledContent {
            Button(role: .destructive) { store.send(.removeApprovedDevice(device.keySha256)) } label: { Text(verbatim: "승인 취소…") }
        } label: {
            Text(verbatim: "\(device.userName)의 \(device.deviceName)")
            Text(verbatim: "\(Date(timeIntervalSince1970: TimeInterval(device.approvedUnixS)).formatted(.dateTime.month().day().locale(.init(identifier: "ko"))))에 승인")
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
            Text(verbatim: "OpenRemote를 열고 이 코드를 스캔하세요")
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
