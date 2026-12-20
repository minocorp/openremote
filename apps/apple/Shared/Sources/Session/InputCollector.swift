import CoreGraphics
import SwiftProtobuf

extension Input {
    static func key(_ code: UInt32, down: Bool, repeating: Bool = false) -> Input {
        .with {
            $0.key = .with {
                $0.code = code
                $0.down = down
                $0.repeat = repeating
            }
        }
    }

    static func button(_ button: Openremote_Wire_V1_ButtonKind, down: Bool, at point: CGPoint) -> Input {
        .with {
            $0.button = .with {
                $0.button = button
                $0.down = down
                $0.at = .at(point)
            }
        }
    }

    static func scroll(
        dx: CGFloat,
        dy: CGFloat,
        unit: Openremote_Wire_V1_ScrollUnit,
        phase: Openremote_Wire_V1_ScrollPhase,
        at point: CGPoint
    ) -> Input {
        .with {
            $0.scroll = .with {
                $0.dx = Float(dx)
                $0.dy = Float(dy)
                $0.unit = unit
                $0.phase = phase
                $0.at = .at(point)
            }
        }
    }

    static func pointer(_ point: CGPoint) -> Input {
        .with { $0.pointer = .at(point) }
    }

    static func text(_ text: String) -> Input {
        .with { $0.text = text }
    }

    static func releaseAll() -> Input {
        .with { $0.releaseAll = Google_Protobuf_Empty() }
    }
}

extension SurfacePoint {
    static func at(_ point: CGPoint) -> SurfacePoint {
        .with {
            $0.x = Float(point.x)
            $0.y = Float(point.y)
        }
    }
}

enum InputCollector {
    static func pixels(_ point: CGPoint, scale: CGFloat) -> CGPoint {
        CGPoint(x: point.x * scale, y: point.y * scale)
    }

    static func button(number: Int) -> Openremote_Wire_V1_ButtonKind {
        switch number {
        case 0: .left
        case 1: .right
        case 2: .middle
        case 3: .back
        case 4: .forward
        default: .unspecified
        }
    }
}
