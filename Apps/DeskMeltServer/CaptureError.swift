import DMLocalization
import Foundation
@preconcurrency import ScreenCaptureKit

extension Error {
    /// The text clients show for a failure. macOS words a missing Screen Recording permission as the user having
    /// declined TCC (`SCStreamError.userDeclined`), which says neither what to allow nor where.
    var clientDescription: String {
        let error = self as NSError
        if error.domain == SCStreamErrorDomain, error.code == SCStreamError.userDeclined.rawValue {
            return L10n.text("Screen Recording permission is needed. On the server, allow DeskMelt Server in System Settings › Privacy & Security › Screen & System Audio Recording.")
        }
        return localizedDescription
    }
}
