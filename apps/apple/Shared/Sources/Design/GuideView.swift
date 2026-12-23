import SwiftUI

struct GuideView: View {
    let guide: Guide

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.l) {
            Text(verbatim: guide.title)
                .font(.title2.bold())
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            ForEach(Array(guide.steps.enumerated()), id: \.offset) { index, step in
                GuideStep(number: index + 1, text: step)
            }
        }
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct GuideStep: View {
    let number: Int
    let text: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.m) {
            Text(number, format: .number)
                .font(.headline.monospacedDigit())
                .foregroundStyle(.secondary)
            Text(verbatim: text)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }
}

#Preview("Guide") {
    let store = CoreFactory.preview("guide-locked")
    GuideView(guide: store.state.guide)
        .padding()
}
