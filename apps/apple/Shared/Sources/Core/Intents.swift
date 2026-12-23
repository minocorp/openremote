import Foundation
import SwiftProtobuf

extension Intent {
    static func visibility(appActive: Bool, homeVisible: Bool) -> Intent {
        .with {
            $0.visibility = .with {
                $0.appActive = appActive
                $0.homeVisible = homeVisible
            }
        }
    }

    static func focus(_ machine: String) -> Intent {
        .with { $0.focusMachine = machine }
    }

    static func connect(_ machine: String) -> Intent {
        .with { $0.connect = machine }
    }

    static func connectViewOnly(_ machine: String) -> Intent {
        .with { $0.connectViewOnly = machine }
    }

    static func takeOver(_ session: UInt64) -> Intent {
        .with { $0.takeOver = session }
    }

    static func switchDisplay(_ session: UInt64, to display: UInt32) -> Intent {
        .with {
            $0.switchDisplay = .with {
                $0.session = session
                $0.display = display
            }
        }
    }

    static func fullKeyboard(_ session: UInt64, on: Bool) -> Intent {
        .with {
            $0.setFullKeyboard = .with {
                $0.session = session
                $0.on = on
            }
        }
    }

    static func keyboardPrefs(_ machine: String, _ prefs: KeyboardPrefs) -> Intent {
        .with {
            $0.setKeyboardPrefs = .with {
                $0.machine = machine
                $0.prefs = prefs
            }
        }
    }

    static func ctrlAltDel(_ session: UInt64) -> Intent {
        .with { $0.sendCtrlAltDel = session }
    }

    static func sendFiles(_ session: UInt64, paths: [String]) -> Intent {
        .with {
            $0.sendFiles = .with {
                $0.session = session
                $0.paths = paths
            }
        }
    }

    static func receiveFiles(_ session: UInt64, into folder: String) -> Intent {
        .with {
            $0.receiveFiles = .with {
                $0.session = session
                $0.folder = folder
            }
        }
    }

    static func paste(_ session: UInt64, text: String) -> Intent {
        .with {
            $0.pasteToRemote = .with {
                $0.session = session
                $0.items = [
                    .with {
                        $0.format = .text
                        $0.data = Data(text.utf8)
                    }
                ]
            }
        }
    }

    static func copyGrant(_ machine: String) -> Intent {
        .with { $0.copyGrant = machine }
    }

    static func forgetHostKey(_ machine: String) -> Intent {
        .with { $0.forgetHostKey = machine }
    }

    static func hostEnabled(_ on: Bool) -> Intent {
        .with { $0.setHostEnabled = on }
    }

    static func decideApproval(_ key: Data, approve: Bool) -> Intent {
        .with {
            $0.decideApproval = .with {
                $0.keySha256 = key
                $0.approve = approve
            }
        }
    }

    static func removeApprovedDevice(_ key: Data) -> Intent {
        .with { $0.removeApprovedDevice = key }
    }

    static func settings(_ settings: ViewerSettings) -> Intent {
        .with { $0.setSettings = settings }
    }

    static func hostSettings(_ settings: HostSettings) -> Intent {
        .with { $0.setHostSettings = settings }
    }

    static func openHelp(_ key: String) -> Intent {
        .with { $0.openHelp = key }
    }

    static func dismissSession(_ session: UInt64) -> Intent {
        .with { $0.dismissSession = session }
    }

    static func answerHostQuestion(_ enable: Bool) -> Intent {
        .with { $0.answerHostQuestion = enable }
    }

    static func pair(_ link: String) -> Intent {
        .with { $0.pair = link }
    }

    static func addMachine(named name: String) -> Intent {
        .with { $0.addMachineByName = name }
    }

    static func forgetMachine(_ machine: String) -> Intent {
        .with { $0.forgetMachine = machine }
    }

    static let stopRemoteSession = Intent.with { $0.endRemoteSession = Google_Protobuf_Empty() }

    static let rediscover = Intent.with { $0.retryDiscovery = Google_Protobuf_Empty() }

    static let closeGuide = Intent.with { $0.closeGuide = Google_Protobuf_Empty() }

    static let diagnostics = Intent.with { $0.copyDiagnostics = Google_Protobuf_Empty() }
}
