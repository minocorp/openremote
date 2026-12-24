import UIKit

enum TouchInput {
    static func phase(_ state: UIGestureRecognizer.State) -> Openremote_Wire_V1_ScrollPhase {
        switch state {
        case .began: .began
        case .changed: .changed
        case .ended, .cancelled, .failed: .ended
        case .possible: .unspecified
        @unknown default: .unspecified
        }
    }
}
