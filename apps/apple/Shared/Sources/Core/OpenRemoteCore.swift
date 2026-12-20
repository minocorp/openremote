import COpenRemote
import Foundation
import QuartzCore
import SwiftProtobuf

@MainActor
final class OpenRemoteCore: CoreChannel {
    private let handle: CoreHandle

    init?() {
        let mailbox = Unmanaged.passRetained(Mailbox())
        let core = openremote_new(receiveFromCore, mailbox.toOpaque())
        guard let core else {
            mailbox.release()
            return nil
        }
        handle = CoreHandle(core: core, mailbox: mailbox)
    }

    deinit {
        openremote_free(handle.core)
        handle.mailbox.release()
    }

    func start(receiving receive: @escaping @MainActor (FromCore) -> Void) {
        handle.mailbox.takeUnretainedValue().open(receive)
    }

    func send(_ intent: Intent) {
        guard let bytes: [UInt8] = try? intent.serializedBytes() else { return }
        bytes.withUnsafeBufferPointer { openremote_send(handle.core, $0.baseAddress, $0.count) }
    }

    func send(_ input: Input, to session: UInt64) {
        guard let bytes: [UInt8] = try? input.serializedBytes() else { return }
        bytes.withUnsafeBufferPointer { openremote_input(handle.core, session, $0.baseAddress, $0.count) }
    }

    func attachSurface(_ layer: CAMetalLayer, to session: UInt64, size: SurfaceSize) -> Bool {
        let surface = Unmanaged.passUnretained(layer).toOpaque()
        return openremote_attach_surface(handle.core, session, surface, size.width, size.height, size.scaleMilli) == 0
    }

    func resizeSurface(of session: UInt64, to size: SurfaceSize) {
        openremote_resize_surface(handle.core, session, size.width, size.height, size.scaleMilli)
    }

    func detachSurface(of session: UInt64) {
        openremote_detach_surface(handle.core, session)
    }
}

private func receiveFromCore(_ context: UnsafeMutableRawPointer?, _ bytes: UnsafePointer<UInt8>?, _ length: Int) {
    guard let context, let bytes else { return }
    let data = Data(bytes: bytes, count: length)
    Unmanaged<Mailbox>.fromOpaque(context).takeUnretainedValue().post(data)
}

private struct CoreHandle: @unchecked Sendable {
    let core: OpaquePointer
    let mailbox: Unmanaged<Mailbox>
}

private final class Mailbox: Sendable {
    private let receiver = Receiver()

    func post(_ data: Data) {
        guard let message = try? FromCore(serializedBytes: data) else { return }
        let receiver = receiver
        DispatchQueue.main.async {
            MainActor.assumeIsolated { receiver.deliver(message) }
        }
    }

    @MainActor
    func open(_ receive: @escaping @MainActor (FromCore) -> Void) {
        receiver.open(receive)
    }
}

@MainActor
private final class Receiver {
    private var pending: [FromCore] = []
    private var receive: (@MainActor (FromCore) -> Void)?

    nonisolated init() {}

    func open(_ receive: @escaping @MainActor (FromCore) -> Void) {
        self.receive = receive
        let pending = pending
        self.pending = []
        pending.forEach(receive)
    }

    func deliver(_ message: FromCore) {
        guard let receive else {
            pending.append(message)
            return
        }
        receive(message)
    }
}
