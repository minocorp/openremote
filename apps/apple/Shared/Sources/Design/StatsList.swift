import SwiftUI

struct StatsList: View {
    let session: Session

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.xs) {
            ForEach(Array(session.connection.enumerated()), id: \.offset) { _, row in
                LabeledContent(row.label, value: row.value)
                    .monospacedDigit()
                if !row.detail.isEmpty {
                    Text(verbatim: row.detail)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                }
            }
        }
    }
}

enum StatsOverlay {
    static let key = "statsOverlay"
}

struct StatsOverlayPanel: View {
    let session: Session
    @AppStorage(StatsOverlay.key) private var shown = false

    var body: some View {
        if shown {
            StatsList(session: session)
                .font(.caption)
                .padding(Tokens.Space.m)
                .frame(width: 260)
                .background(.ultraThinMaterial, in: .rect(cornerRadius: Tokens.Radius.popover))
                .padding(Tokens.Space.m)
                .allowsHitTesting(false)
        }
    }
}
