import QuartzCore

@MainActor
protocol CoreChannel: AnyObject {
    func start(receiving receive: @escaping @MainActor (FromCore) -> Void)
    func send(_ intent: Intent)
    func send(_ input: Input, to session: UInt64)
    func attachSurface(_ layer: CAMetalLayer, to session: UInt64, size: SurfaceSize) -> Bool
    func resizeSurface(of session: UInt64, to size: SurfaceSize)
    func detachSurface(of session: UInt64)
}

struct SurfaceSize: Equatable, Sendable {
    let width: UInt32
    let height: UInt32
    let scaleMilli: UInt32

    init(points: CGSize, scale: CGFloat) {
        width = UInt32(max(0, (points.width * scale).rounded()))
        height = UInt32(max(0, (points.height * scale).rounded()))
        scaleMilli = UInt32(max(0, (scale * 1000).rounded()))
    }
}
