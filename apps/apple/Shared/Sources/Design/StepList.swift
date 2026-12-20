import SwiftUI

struct StepList: View {
    let items: [SetupItem]
    let run: (Intent) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.l) {
            ForEach(items, id: \.step) { item in
                StepRow(item: item, run: run)
            }
        }
    }
}

private struct StepRow: View {
    let item: SetupItem
    let run: (Intent) -> Void

    var body: some View {
        HStack(alignment: .top, spacing: Tokens.Space.m) {
            Image(systemName: StepSymbol.name(item.step))
                .font(.title2)
                .foregroundStyle(.secondary)
                .frame(width: Tokens.Space.xxl)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Tokens.Space.xs) {
                Text(verbatim: item.title)
                    .font(.headline)
                Text(verbatim: item.sentence)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if item.warning {
                    SystemWarningPreview()
                        .padding(.top, Tokens.Space.s)
                }
            }
            Spacer(minLength: Tokens.Space.m)
            StepState(item: item, run: run)
        }
    }
}

private struct StepState: View {
    let item: SetupItem
    let run: (Intent) -> Void
    @Environment(\.labels) private var labels

    var body: some View {
        if item.done {
            Image(systemName: "checkmark.circle.fill")
                .font(.title3)
                .foregroundStyle(.tint)
                .accessibilityLabel(labels("onboarding.done"))
        } else if item.hasAction {
            Button(item.button) { run(item.action) }
        }
    }
}

private struct SystemWarningPreview: View {
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.xs) {
            VStack(spacing: Tokens.Space.s) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.title2)
                    .foregroundStyle(.secondary)
                Bar(width: 140)
                Bar(width: 110)
                HStack(spacing: Tokens.Space.s) {
                    Bar(width: 56, height: 18)
                    Bar(width: 56, height: 18)
                }
            }
            .padding(Tokens.Space.m)
            .background(.background, in: .rect(cornerRadius: Tokens.Radius.popover))
            .overlay {
                RoundedRectangle(cornerRadius: Tokens.Radius.popover)
                    .strokeBorder(.separator)
            }
            Text(verbatim: labels("onboarding.warning"))
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(labels("onboarding.warning"))
    }
}

private struct Bar: View {
    let width: CGFloat
    var height: CGFloat = 8

    var body: some View {
        RoundedRectangle(cornerRadius: height / 2)
            .fill(.quaternary)
            .frame(width: width, height: height)
    }
}

enum StepSymbol {
    static func name(_ step: SetupStep) -> String {
        switch step {
        case .screenPermission: "rectangle.dashed.badge.record"
        case .inputPermission: "hand.point.up.left"
        case .remoteDesktopPermission: "display.2"
        case .service: "gearshape.2"
        case .tailscaleUnattended: "network"
        case .portalConsent: "rectangle.on.rectangle"
        case .virtualMonitor: "display"
        case .unspecified, .UNRECOGNIZED: "gearshape"
        }
    }
}
