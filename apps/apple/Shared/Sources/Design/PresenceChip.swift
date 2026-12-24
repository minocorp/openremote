import SwiftUI

struct PresenceChip: View {
    let presence: CardPresence
    let pulse: UInt64
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var wave = 0
    @State private var lastWave = Date.distantPast

    private var outer: CGFloat {
        Tokens.Presence.chip + 2 * (Tokens.Presence.ringGap + Tokens.Presence.ring)
    }

    var body: some View {
        ZStack {
            if presence.ring {
                PresenceRing(size: outer, wave: wave, reduced: reduceMotion)
            }
            Circle()
                .fill(.white)
                .frame(width: Tokens.Presence.chip, height: Tokens.Presence.chip)
                .shadow(color: .black.opacity(0.35), radius: 2)
            PresenceMark(face: presence.face)
        }
        .frame(width: outer, height: outer)
        .onChange(of: pulse) {
            let now = Date()
            guard now.timeIntervalSince(lastWave) >= Tokens.Presence.Pulse.minInterval else { return }
            lastWave = now
            wave += 1
        }
    }
}

private struct PresenceMark: View {
    let face: CardPresence.OneOf_Face?

    var body: some View {
        switch face {
        case .initial(let initial):
            Text(verbatim: initial)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.black)
        case .device(let os):
            Image(systemName: DeviceSymbol.name(os))
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(.black)
        case nil:
            EmptyView()
        }
    }
}

enum DeviceSymbol {
    static func name(_ os: Os) -> String {
        switch os {
        case .macos: "laptopcomputer"
        case .ios: "iphone"
        case .ipados: "ipad"
        case .windows: "pc"
        case .linux: "desktopcomputer"
        case .unspecified, .UNRECOGNIZED: "laptopcomputer.and.iphone"
        }
    }
}

private struct Wave {
    var scale: CGFloat = 1
    var opacity: CGFloat = 0
    var glow: CGFloat = 0
}

private struct PresenceRing: View {
    let size: CGFloat
    let wave: Int
    let reduced: Bool

    var body: some View {
        Circle()
            .strokeBorder(Color.accentColor, lineWidth: Tokens.Presence.ring)
            .frame(width: size, height: size)
            .keyframeAnimator(initialValue: Wave(), trigger: wave) { ring, value in
                ring
                    .brightness(value.glow)
                    .background {
                        Circle()
                            .strokeBorder(Color.accentColor, lineWidth: Tokens.Presence.ring)
                            .scaleEffect(value.scale)
                            .opacity(value.opacity)
                    }
            } keyframes: { _ in
                KeyframeTrack(\.scale) {
                    LinearKeyframe(1, duration: 0)
                    CubicKeyframe(reduced ? 1 : Tokens.Presence.Pulse.scale, duration: Tokens.Presence.Pulse.duration)
                }
                KeyframeTrack(\.opacity) {
                    LinearKeyframe(reduced ? 0 : Tokens.Presence.Pulse.opacityFrom, duration: 0)
                    CubicKeyframe(0, duration: Tokens.Presence.Pulse.duration)
                }
                KeyframeTrack(\.glow) {
                    LinearKeyframe(reduced ? 0.4 : 0, duration: 0)
                    CubicKeyframe(0, duration: Tokens.Presence.PulseReduced.duration)
                }
            }
    }
}
