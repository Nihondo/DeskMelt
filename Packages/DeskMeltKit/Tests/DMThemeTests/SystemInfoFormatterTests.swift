import DMTheme
import Testing

struct SystemInfoFormatterTests {
    @Test func formatsHeaderAndRowsAsPlainText() {
        let rows = [
            SystemInfoRow(label: "OS", value: "macOS 15.4 (Apple Silicon)"),
            SystemInfoRow(label: "HEVC Decode", value: "Hardware", tone: .success),
        ]
        let text = SystemInfoFormatter.plainText(header: "DeskMelt 0.9.0 (Protocol 26)", rows: rows)
        #expect(text == "DeskMelt 0.9.0 (Protocol 26)\nOS: macOS 15.4 (Apple Silicon)\nHEVC Decode: Hardware")
    }

    @Test @MainActor func currentOSDescriptionIsNonEmpty() {
        #expect(!SystemInfoOS.current().isEmpty)
    }
}
