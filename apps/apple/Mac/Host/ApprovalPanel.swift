import SwiftUI

struct ApprovalPanel: View {
    let key: Data
    let approval: HostApproval
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.s) {
            Text(verbatim: labels("approval.header"))
                .font(.headline)
            VStack(alignment: .leading, spacing: Tokens.Space.xs) {
                Text(verbatim: approval.title)
                    .fixedSize(horizontal: false, vertical: true)
                Text(verbatim: labels("approval.subtitle"))
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            Text(verbatim: approval.code.grouped)
                .font(.system(.title, design: .monospaced, weight: .semibold))
                .monospacedDigit()
                .accessibilityLabel(approval.code.spoken)
            HStack(spacing: Tokens.Space.s) {
                Button(labels("approval.deny")) { decide(false) }
                Button(labels("approval.approve")) { decide(true) }
                    .buttonStyle(.borderedProminent)
            }
        }
        .padding(Tokens.Space.m)
        .background(.quaternary, in: .rect(cornerRadius: Tokens.Radius.popover))
    }

    private func decide(_ approve: Bool) {
        store.send(.decideApproval(key, approve: approve))
    }
}
