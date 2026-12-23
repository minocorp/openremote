import CoreGraphics
import SwiftUI
import Testing

@MainActor
struct PerceptualDifferenceTests {
    @Test("Two renders of the same view are not a visible difference")
    func identicalRendersMatch() throws {
        let difference = try Specimen.compare(Specimen(), Specimen())
        #expect(!difference.isVisible, "\(difference)")
    }

    @Test("Noise of up to two levels in every pixel is not a visible difference")
    func smallNoiseIsInvisible() throws {
        let reference = try Specimen().pixels()
        let noisy = Specimen.perturb(reference) { pixel in (pixel * 7919) % 5 - 2 }
        let difference = PerceptualDifference(reference: reference, actual: noisy)
        #expect(difference.changedPixels > reference.width * reference.height / 2)
        #expect(!difference.isVisible, "\(difference)")
    }

    @Test("Lone pixels that move by six levels are not a visible difference")
    func loneAntialiasingNoiseIsInvisible() throws {
        let reference = try Specimen().pixels()
        let noisy = Specimen.perturb(reference) { pixel in pixel % 97 == 0 ? 6 : 0 }
        let difference = PerceptualDifference(reference: reference, actual: noisy)
        #expect(difference.changedPixels > 0)
        #expect(!difference.isVisible, "\(difference)")
    }

    @Test("Moving everything by one pixel is a visible difference")
    func onePixelShiftIsVisible() throws {
        let difference = try Specimen.compare(Specimen(), Specimen(shift: 1 / SnapshotStore.scale))
        #expect(difference.isVisible)
    }

    @Test("Moving only the button by one pixel is a visible difference")
    func onePixelShiftOfOneElementIsVisible() throws {
        let difference = try Specimen.compare(Specimen(), Specimen(buttonShift: 1 / SnapshotStore.scale))
        #expect(difference.isVisible)
    }

    @Test("Changing one letter of a word is a visible difference")
    func changedWordIsVisible() throws {
        let difference = try Specimen.compare(Specimen(), Specimen(sentence: "Approve this device on Mac Mini"))
        #expect(difference.isVisible)
    }

    @Test("A colour change past the just noticeable difference is visible and one below it is not")
    func colourChangeIsVisibleFromTheThreshold() throws {
        let visible = try Specimen.compare(Specimen(), Specimen(tint: Specimen.rgb(0, 112, 255)))
        let invisible = try Specimen.compare(Specimen(), Specimen(tint: Specimen.rgb(0, 118, 255)))
        #expect(visible.isVisible, "ΔE94 3.7 is above the threshold")
        #expect(!invisible.isVisible, "ΔE94 1.5 is below the threshold: \(invisible)")
        #expect(invisible.changedPixels > 0)
    }
}

private struct Specimen: View {
    var sentence = "Approve this device on Mac mini"
    var tint = Specimen.rgb(0, 122, 255)
    var shift: CGFloat = 0
    var buttonShift: CGFloat = 0

    var body: some View {
        VStack(spacing: 12) {
            Text(verbatim: sentence)
                .font(.title3)
                .foregroundStyle(Specimen.rgb(29, 29, 31))
            Text(verbatim: "482 913")
                .font(.system(size: 28, weight: .semibold, design: .monospaced))
                .foregroundStyle(Specimen.rgb(29, 29, 31))
            Capsule()
                .fill(tint)
                .frame(width: 120, height: 28)
                .offset(x: buttonShift)
        }
        .offset(x: shift)
        .frame(width: 320, height: 140)
        .background(Specimen.rgb(242, 242, 247))
    }

    static func rgb(_ red: Double, _ green: Double, _ blue: Double) -> Color {
        Color(.sRGB, red: red / 255, green: green / 255, blue: blue / 255)
    }

    @MainActor
    func pixels() throws -> SnapshotPixels {
        let renderer = ImageRenderer(content: self)
        renderer.scale = SnapshotStore.scale
        var drawn: Result<SnapshotPixels, Error> = .failure(SnapshotFailure(description: "Cannot render the specimen"))
        renderer.render { size, draw in
            drawn = Result { try SnapshotPixels(size: size, scale: SnapshotStore.scale, draw: draw) }
        }
        return try drawn.get()
    }

    @MainActor
    static func compare(_ reference: Specimen, _ actual: Specimen) throws -> PerceptualDifference {
        PerceptualDifference(reference: try reference.pixels(), actual: try actual.pixels())
    }

    static func perturb(_ pixels: SnapshotPixels, by offset: (Int) -> Int) -> SnapshotPixels {
        var bytes = pixels.bytes
        for pixel in 0..<pixels.width * pixels.height {
            let change = offset(pixel)
            for channel in 0..<3 {
                let index = pixel * 4 + channel
                bytes[index] = UInt8(clamping: Int(bytes[index]) + change)
            }
        }
        return SnapshotPixels(width: pixels.width, height: pixels.height, bytes: bytes)
    }
}
