import SwiftUI
import VisionKit

struct ScanButton: View {
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @State private var scanning = false

    var body: some View {
        Button(labels("pairing.scan"), systemImage: "qrcode.viewfinder") { scanning = true }
            .buttonStyle(.borderedProminent)
            .disabled(!CodeScanner.isAvailable)
            .fullScreenCover(isPresented: $scanning) {
                    CodeScanner { link in
                        scanning = false
                        store.send(.pair(link))
                    }
                    .ignoresSafeArea()
                    .overlay(alignment: .topTrailing) {
                        Button(labels("common.close"), systemImage: "xmark") { scanning = false }
                            .labelStyle(.iconOnly)
                            .buttonStyle(.borderedProminent)
                            .padding(Tokens.Space.xl)
                    }
            }
    }
}

struct CodeScanner: UIViewControllerRepresentable {
    let found: (String) -> Void

    static var isAvailable: Bool {
        DataScannerViewController.isSupported && DataScannerViewController.isAvailable
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(found: found)
    }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        try? scanner.startScanning()
    }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let found: (String) -> Void

        init(found: @escaping (String) -> Void) {
            self.found = found
        }

        func dataScanner(_ scanner: DataScannerViewController, didAdd added: [RecognizedItem], allItems: [RecognizedItem]) {
            for item in added {
                if case .barcode(let code) = item, let link = code.payloadStringValue {
                    scanner.stopScanning()
                    found(link)
                    return
                }
            }
        }
    }
}
