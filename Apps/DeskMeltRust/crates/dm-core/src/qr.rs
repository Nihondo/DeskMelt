//! The server's pairing QR code (`PairingQRView` on the Mac): error correction level M, drawn by the caller as black
//! modules on a white square with a quiet zone, which scanners expect whatever the theme.

use qrcode::{Color, EcLevel, QrCode};

/// Width of the white border around the modules, in modules (the QR specification asks for four).
pub const QUIET_ZONE: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrModules {
    /// Modules per side, without the quiet zone.
    pub size: usize,
    /// Row-major, true for a dark module.
    pub dark: Vec<bool>,
}

impl QrModules {
    pub fn encode(text: &str) -> Result<Self, qrcode::types::QrError> {
        let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M)?;
        Ok(Self { size: code.width(), dark: code.to_colors().into_iter().map(|color| color == Color::Dark).collect() })
    }

    pub fn is_dark(&self, column: usize, row: usize) -> bool {
        column < self.size && row < self.size && self.dark[row * self.size + column]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pairing_link::PairingLink;

    #[test]
    fn encodes_a_pairing_link_as_a_square_with_finder_patterns() {
        let url = PairingLink {
            host: "desktop.tail1234.ts.net".into(),
            port: 47800,
            code: "7KQ2-M9XD-4R1F-ZB0C".into(),
            name: Some("Office PC".into()),
        }
        .url();
        let qr = QrModules::encode(&url).unwrap();
        assert_eq!(qr.dark.len(), qr.size * qr.size);
        assert!(qr.size >= 21 && (qr.size - 21).is_multiple_of(4), "QR sizes are 21 + 4n");
        // The three finder patterns: a dark 7x7 ring in each corner except the bottom right.
        for (column, row) in [(0, 0), (qr.size - 7, 0), (0, qr.size - 7)] {
            for offset in 0..7 {
                assert!(qr.is_dark(column + offset, row), "top edge");
                assert!(qr.is_dark(column, row + offset), "left edge");
                assert!(qr.is_dark(column + 6, row + offset), "right edge");
                assert!(qr.is_dark(column + offset, row + 6), "bottom edge");
            }
            assert!(!qr.is_dark(column + 1, row + 1), "inner light ring");
        }
        assert!(!qr.is_dark(qr.size, 0));
    }

    #[test]
    fn rejects_text_that_does_not_fit() {
        assert!(QrModules::encode(&"x".repeat(5000)).is_err());
    }
}
