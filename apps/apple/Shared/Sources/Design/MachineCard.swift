import SwiftUI

struct MachineCard: View {
    let machine: Machine

    var body: some View {
        let face = machine.card
        VStack(alignment: .leading, spacing: Tokens.Space.s) {
            CardPicture(machine: machine, mark: face.mark)
            Text(verbatim: machine.name)
                .font(.system(Tokens.Typography.cardTitle))
                .lineLimit(1)
        }
        .opacity(face.mark == .dimmed(.init()) ? Tokens.Presence.dimOffline : 1)
        .contentShape(.rect)
        .help(face.tooltip)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(face.label)
        .accessibilityAddTraits(.isButton)
    }
}

private struct CardPicture: View {
    let machine: Machine
    let mark: CardFace.OneOf_Mark?

    var body: some View {
        Thumbnail(path: mark == .locked(.init()) ? "" : machine.thumbnailPath, version: machine.thumbnailVersion)
            .overlay { CenterMark(mark: mark) }
            .overlay(alignment: .topTrailing) {
                if case .presence(let presence) = mark {
                    PresenceChip(presence: presence, pulse: machine.inputPulse)
                        .padding(Tokens.Presence.inset - Tokens.Presence.ring - Tokens.Presence.ringGap)
                }
            }
    }
}

private struct CenterMark: View {
    let mark: CardFace.OneOf_Mark?

    var body: some View {
        switch mark {
        case .locked:
            Image(systemName: "lock.fill")
                .font(.title2)
                .foregroundStyle(.secondary)
        case .attention:
            Image(systemName: "exclamationmark")
                .font(.system(size: 14, weight: .bold))
                .foregroundStyle(.black)
                .frame(width: Tokens.Presence.chip, height: Tokens.Presence.chip)
                .background(.white, in: .circle)
        case .dimmed, .presence, nil:
            EmptyView()
        }
    }
}
