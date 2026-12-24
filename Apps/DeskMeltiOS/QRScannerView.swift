import DMClientUI
import DMLocalization
import SwiftUI
import UIKit
import VisionKit

extension QRScanner {
    /// The camera scanner of this device, or nil without a usable camera (the Simulator has none). DEBUG builds started
    /// with `-DMQRPayload <text>` read that text at once instead, for the UI tests.
    @MainActor static var forThisDevice: QRScanner? {
        #if DEBUG
        if let payload = UserDefaults.standard.string(forKey: "DMQRPayload") {
            return QRScanner { onScan in AnyView(FakeQRScanner(payload: payload, onScan: onScan)) }
        }
        #endif
        guard DataScannerViewController.isSupported else { return nil }
        return QRScanner { onScan in AnyView(CameraQRScanner(onScan: onScan)) }
    }
}

/// VisionKit's scanner for QR codes. Without camera access it explains where to allow it instead of showing a black view.
private struct CameraQRScanner: View {
    let onScan: (String) -> Void

    var body: some View {
        if DataScannerViewController.isAvailable {
            ScannerRepresentable(onScan: onScan)
        } else {
            VStack(spacing: 12) {
                Image(systemName: "camera.fill").font(.largeTitle)
                Text(L10n.text("Allow camera access for DeskMelt in Settings to scan QR codes."))
                    .multilineTextAlignment(.center)
                Button(L10n.text("Open Settings")) {
                    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                }
            }
            .padding(32)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(.systemBackground))
        }
    }
}

private struct ScannerRepresentable: UIViewControllerRepresentable {
    let onScan: (String) -> Void

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])],
                                                qualityLevel: .balanced, recognizesMultipleItems: false,
                                                isHighFrameRateTrackingEnabled: false, isPinchToZoomEnabled: true,
                                                isGuidanceEnabled: true, isHighlightingEnabled: true)
        scanner.delegate = context.coordinator
        try? scanner.startScanning()
        return scanner
    }

    func updateUIViewController(_ controller: DataScannerViewController, context: Context) {
        context.coordinator.onScan = onScan
    }

    func makeCoordinator() -> Coordinator { Coordinator(onScan: onScan) }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        var onScan: (String) -> Void

        init(onScan: @escaping (String) -> Void) {
            self.onScan = onScan
        }

        func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem],
                         allItems: [RecognizedItem]) {
            for case .barcode(let barcode) in addedItems {
                if let text = barcode.payloadStringValue { onScan(text) }
            }
        }
    }
}

#if DEBUG
/// Stands in for the camera in UI tests: "reads" its payload as soon as it appears.
private struct FakeQRScanner: View {
    let payload: String
    let onScan: (String) -> Void

    var body: some View {
        Color.black
            .accessibilityIdentifier("fakeQRScanner")
            .task {
                try? await Task.sleep(for: .milliseconds(300))
                onScan(payload)
            }
    }
}
#endif
