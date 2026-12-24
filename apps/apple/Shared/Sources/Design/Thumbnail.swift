import ImageIO
import SwiftUI

@MainActor
final class ThumbnailCache {
    static let shared = ThumbnailCache()
    private var images: [String: CGImage] = [:]

    func image(at path: String, version: UInt64) -> CGImage? {
        guard !path.isEmpty else { return nil }
        let key = "\(version):\(path)"
        if let image = images[key] {
            return image
        }
        guard let source = CGImageSourceCreateWithURL(URL(filePath: path) as CFURL, nil),
            let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
        else { return nil }
        images[key] = image
        return image
    }
}

struct Thumbnail: View {
    let path: String
    let version: UInt64

    var body: some View {
        Rectangle()
            .fill(.quaternary)
            .overlay(alignment: .top) {
                if let image = ThumbnailCache.shared.image(at: path, version: version) {
                    Image(decorative: image, scale: 1)
                        .resizable()
                        .scaledToFill()
                }
            }
            .overlay {
                if path.isEmpty {
                    Image(systemName: "desktopcomputer").font(.system(size: 40)).foregroundStyle(.tertiary)
                }
            }
            .aspectRatio(Tokens.Card.aspect, contentMode: .fit)
            .clipShape(.rect(cornerRadius: Tokens.Radius.thumb))
            .overlay { RoundedRectangle(cornerRadius: Tokens.Radius.thumb).strokeBorder(.primary.opacity(0.12), lineWidth: 0.5) }
    }
}

struct ScreenBackdrop: View {
    let path: String
    let version: UInt64
    let style: StageBackdrop

    var body: some View {
        ZStack {
            Color.black
            if let image = ThumbnailCache.shared.image(at: path, version: version) {
                Image(decorative: image, scale: 1)
                    .resizable()
                    .scaledToFit()
                    .blur(radius: style == .blurred ? Tokens.Space.l : 0)
                    .grayscale(style == .faded ? 1 : 0)
                    .opacity(style == .faded ? 0.5 : 1)
            }
        }
    }
}
