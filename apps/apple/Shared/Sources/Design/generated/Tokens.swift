import SwiftUI

enum Tokens {
    enum Capsule {
        static let filesReveal: TimeInterval = 2
        static let revealDwell: TimeInterval = 0.3
        static let revealEdge: CGFloat = 8
    }
    enum Card {
        static let aspect: CGFloat = 1.6
        static let gap: CGFloat = 24
        static let maxWidth: CGFloat = 420
        static let minWidth: CGFloat = 220
    }
    enum Motion {
        enum Capsule {
            static let duration: TimeInterval = 0.18
        }
        enum Open {
            static let duration: TimeInterval = 0.35
            static let springDamping: CGFloat = 0.86
        }
        enum Reduced {
            static let duration: TimeInterval = 0
        }
    }
    enum Notice {
        static let collapse: TimeInterval = 5
    }
    enum Presence {
        static let chip: CGFloat = 26
        static let dimOffline: CGFloat = 0.4
        static let inset: CGFloat = 12
        static let ring: CGFloat = 2
        static let ringGap: CGFloat = 2
        enum Pulse {
            static let duration: TimeInterval = 0.6
            static let minInterval: TimeInterval = 0.8
            static let opacityFrom: CGFloat = 0.6
            static let scale: CGFloat = 1.5
        }
        enum PulseReduced {
            static let duration: TimeInterval = 0.2
        }
    }
    enum Radius {
        static let capsule: CGFloat = 999
        static let popover: CGFloat = 12
        static let thumb: CGFloat = 6
    }
    enum Session {
        static let progressDelay: TimeInterval = 0.5
    }
    enum Space {
        static let l: CGFloat = 16
        static let m: CGFloat = 12
        static let s: CGFloat = 8
        static let xl: CGFloat = 24
        static let xs: CGFloat = 4
        static let xxl: CGFloat = 32
    }
    enum Typography {
        static let approvalCode: Font.TextStyle = .largeTitle
        static let cardTitle: Font.TextStyle = .headline
    }
}
