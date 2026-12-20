import ServiceManagement

@MainActor
enum LoginItem {
    static func follow(hosting: Bool) {
        let service = SMAppService.mainApp
        if hosting {
            try? service.register()
        } else if service.status == .enabled {
            try? service.unregister()
        }
    }
}
