import Foundation

extension AppState {
    func session(_ id: UInt64) -> Session? {
        sessions.first { $0.id == id }
    }

    var approvals: [(key: Data, approval: HostApproval)] {
        zip(host.approvalRequests, hosting.approvals).map { (key: $0.keySha256, approval: $1) }
    }
}
