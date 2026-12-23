import CoreGraphics
import Foundation

struct SnapshotPixels: Sendable {
    let width: Int
    let height: Int
    let bytes: [UInt8]

    init(width: Int, height: Int, bytes: [UInt8]) {
        self.width = width
        self.height = height
        self.bytes = bytes
    }

    init(_ image: CGImage) throws {
        try self.init(width: image.width, height: image.height) { context in
            context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
    }

    init(size: CGSize, scale: CGFloat, draw: (CGContext) -> Void) throws {
        let width = Int((size.width * scale).rounded())
        let height = Int((size.height * scale).rounded())
        try self.init(width: width, height: height) { context in
            context.scaleBy(x: scale, y: scale)
            draw(context)
        }
    }

    private init(width: Int, height: Int, draw: (CGContext) -> Void) throws {
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        let drawn = bytes.withUnsafeMutableBytes { buffer -> Bool in
            guard let space = CGColorSpace(name: CGColorSpace.sRGB),
                let context = CGContext(
                    data: buffer.baseAddress,
                    width: width,
                    height: height,
                    bitsPerComponent: 8,
                    bytesPerRow: width * 4,
                    space: space,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                )
            else { return false }
            draw(context)
            return true
        }
        guard drawn else { throw SnapshotFailure(description: "Cannot draw \(width)×\(height) pixels as sRGB") }
        self.init(width: width, height: height, bytes: bytes)
    }

    func image() throws -> CGImage {
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
            let provider = CGDataProvider(data: Data(bytes) as CFData),
            let image = CGImage(
                width: width,
                height: height,
                bitsPerComponent: 8,
                bitsPerPixel: 32,
                bytesPerRow: width * 4,
                space: space,
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                provider: provider,
                decode: nil,
                shouldInterpolate: false,
                intent: .defaultIntent
            )
        else { throw SnapshotFailure(description: "Cannot make a \(width)×\(height) sRGB image") }
        return image
    }

    func hasSameBytes(as other: SnapshotPixels) -> Bool {
        width == other.width && height == other.height
            && bytes.withUnsafeBytes { mine in
                other.bytes.withUnsafeBytes { theirs in memcmp(mine.baseAddress, theirs.baseAddress, mine.count) == 0 }
            }
    }
}

struct PerceptualDifference: Sendable, CustomStringConvertible {
    static let justNoticeable = 2.0
    static let patchSide = 2

    let changedPixels: Int
    let patches: Int
    let visiblePatches: Int
    let largest: Double
    private let marks: [Mark]

    private enum Mark: UInt8, Sendable {
        case same
        case invisible
        case visible
    }

    var isVisible: Bool {
        visiblePatches > 0
    }

    var description: String {
        let largest = String(format: "%.1f", largest)
        return
            "\(visiblePatches) of \(patches) one-point patches changed by more than ΔE94 \(Self.justNoticeable) (largest \(largest)); \(changedPixels) pixels differ in any way"
    }

    init(reference: SnapshotPixels, actual: SnapshotPixels) {
        let width = reference.width
        let height = reference.height
        let side = min(Self.patchSide, width, height)
        let columns = max(width - side + 1, 0)
        let rows = max(height - side + 1, 0)
        patches = columns * rows
        guard !reference.hasSameBytes(as: actual) else {
            changedPixels = 0
            visiblePatches = 0
            largest = 0
            marks = []
            return
        }
        var (marks, changed) = Self.changes(reference.bytes, actual.bytes, count: width * height)
        changedPixels = changed.count
        var visible = 0
        var largest = 0.0
        var measured = [Bool](repeating: false, count: patches)
        reference.bytes.withUnsafeBufferPointer { reference in
            actual.bytes.withUnsafeBufferPointer { actual in
                Self.linear.withUnsafeBufferPointer { linear in
                    marks.withUnsafeMutableBufferPointer { marks in
                        let sampler = Sampler(reference: reference, actual: actual, linear: linear, width: width, side: side)
                        for pixel in changed {
                            let (y, x) = pixel.quotientAndRemainder(dividingBy: width)
                            for row in max(y - side + 1, 0)...min(y, rows - 1) {
                                for column in max(x - side + 1, 0)...min(x, columns - 1)
                                where !measured[row * columns + column] {
                                    measured[row * columns + column] = true
                                    let delta = sampler.delta(column, row)
                                    largest = max(largest, delta)
                                    guard delta > Self.justNoticeable else { continue }
                                    visible += 1
                                    sampler.mark(&marks, column, row)
                                }
                            }
                        }
                    }
                }
            }
        }
        visiblePatches = visible
        self.largest = largest
        self.marks = marks
    }

    func picture(over reference: SnapshotPixels) -> SnapshotPixels {
        var bytes = [UInt8](repeating: 255, count: reference.bytes.count)
        for pixel in 0..<reference.width * reference.height {
            let index = pixel * 4
            let color: (UInt8, UInt8, UInt8) =
                switch marks.isEmpty ? .same : marks[pixel] {
                case .visible: (230, 0, 110)
                case .invisible: (255, 176, 0)
                case .same: Self.faded(reference.bytes, index)
                }
            bytes[index] = color.0
            bytes[index + 1] = color.1
            bytes[index + 2] = color.2
        }
        return SnapshotPixels(width: reference.width, height: reference.height, bytes: bytes)
    }

    private static func faded(_ bytes: [UInt8], _ index: Int) -> (UInt8, UInt8, UInt8) {
        let luma = 0.2126 * Double(bytes[index]) + 0.7152 * Double(bytes[index + 1]) + 0.0722 * Double(bytes[index + 2])
        let value = UInt8(255 - (255 - luma) * 0.25)
        return (value, value, value)
    }

    private static func changes(_ reference: [UInt8], _ actual: [UInt8], count: Int) -> ([Mark], [Int]) {
        var marks = [Mark](repeating: .same, count: count)
        var changed: [Int] = []
        reference.withUnsafeBytes { reference in
            actual.withUnsafeBytes { actual in
                let mine = reference.bindMemory(to: UInt32.self)
                let theirs = actual.bindMemory(to: UInt32.self)
                for pixel in 0..<count where mine[pixel] != theirs[pixel] {
                    marks[pixel] = .invisible
                    changed.append(pixel)
                }
            }
        }
        return (marks, changed)
    }

    private enum Backdrop {
        case black
        case white
    }

    private struct Sampler {
        let reference: UnsafeBufferPointer<UInt8>
        let actual: UnsafeBufferPointer<UInt8>
        let linear: UnsafeBufferPointer<Double>
        let width: Int
        let side: Int

        func mark(_ marks: inout UnsafeMutableBufferPointer<Mark>, _ column: Int, _ row: Int) {
            for y in row..<row + side {
                for x in column..<column + side {
                    marks[y * width + x] = .visible
                }
            }
        }

        func delta(_ column: Int, _ row: Int) -> Double {
            let overBlack = PerceptualDifference.deltaE94(
                Lab(mean(reference, column, row, over: .black)),
                Lab(mean(actual, column, row, over: .black))
            )
            guard !opaque(reference, column, row) || !opaque(actual, column, row) else {
                return overBlack
            }
            let overWhite = PerceptualDifference.deltaE94(
                Lab(mean(reference, column, row, over: .white)),
                Lab(mean(actual, column, row, over: .white))
            )
            return max(overBlack, overWhite)
        }

        private func opaque(_ bytes: UnsafeBufferPointer<UInt8>, _ column: Int, _ row: Int) -> Bool {
            for y in row..<row + side {
                for x in column..<column + side where bytes[(y * width + x) * 4 + 3] != 255 {
                    return false
                }
            }
            return true
        }

        private func mean(
            _ bytes: UnsafeBufferPointer<UInt8>,
            _ column: Int,
            _ row: Int,
            over backdrop: Backdrop
        ) -> (Double, Double, Double) {
            var sum = (0.0, 0.0, 0.0)
            for y in row..<row + side {
                for x in column..<column + side {
                    let index = (y * width + x) * 4
                    let fill = backdrop == .white ? 255 - Int(bytes[index + 3]) : 0
                    sum.0 += linear[min(Int(bytes[index]) + fill, 255)]
                    sum.1 += linear[min(Int(bytes[index + 1]) + fill, 255)]
                    sum.2 += linear[min(Int(bytes[index + 2]) + fill, 255)]
                }
            }
            let count = Double(side * side)
            return (sum.0 / count, sum.1 / count, sum.2 / count)
        }
    }

    private static let linear: [Double] = (0...255).map { level in
        let value = Double(level) / 255
        return value <= 0.04045 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
    }

    private struct Lab {
        let lightness: Double
        let a: Double
        let b: Double

        init(_ linear: (Double, Double, Double)) {
            let (red, green, blue) = linear
            let x = (0.4124564 * red + 0.3575761 * green + 0.1804375 * blue) / 0.95047
            let y = 0.2126729 * red + 0.7151522 * green + 0.0721750 * blue
            let z = (0.0193339 * red + 0.1191920 * green + 0.9503041 * blue) / 1.08883
            let (fx, fy, fz) = (Self.compand(x), Self.compand(y), Self.compand(z))
            lightness = 116 * fy - 16
            a = 500 * (fx - fy)
            b = 200 * (fy - fz)
        }

        private static func compand(_ value: Double) -> Double {
            value > 216 / 24389 ? cbrt(value) : (24389 / 27 * value + 16) / 116
        }
    }

    private static func deltaE94(_ reference: Lab, _ actual: Lab) -> Double {
        let lightness = reference.lightness - actual.lightness
        let referenceChroma = hypot(reference.a, reference.b)
        let chroma = referenceChroma - hypot(actual.a, actual.b)
        let a = reference.a - actual.a
        let b = reference.b - actual.b
        let hue = max(a * a + b * b - chroma * chroma, 0)
        let chromaWeight = 1 + 0.045 * referenceChroma
        let hueWeight = 1 + 0.015 * referenceChroma
        return (lightness * lightness + pow(chroma / chromaWeight, 2) + hue / (hueWeight * hueWeight)).squareRoot()
    }
}
