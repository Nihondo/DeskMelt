import SwiftUI

/// The picture of the drawn keyboard: keys with a trackpad under them (the stage's button and its explanation).
public struct KeyboardTrackpadShape: Shape {
    public init() {}

    public func path(in rect: CGRect) -> Path {
        let line = StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round)
        var path = Path(roundedRect: CGRect(x: 3, y: 3, width: 18, height: 18), cornerRadius: 3).strokedPath(line)
        for x in [7, 10.33, 13.67, 17] { path.addEllipse(in: CGRect(x: x - 1.1, y: 6, width: 2.2, height: 2.2)) }
        path.addPath(Path { $0.move(to: CGPoint(x: 7, y: 11)); $0.addLine(to: CGPoint(x: 17, y: 11)) }.strokedPath(line))
        path.addPath(Path(roundedRect: CGRect(x: 8, y: 14, width: 8, height: 4), cornerRadius: 1).strokedPath(line))
        let scale = min(rect.width, rect.height) / 24
        return path.applying(CGAffineTransform(translationX: rect.midX - 12 * scale, y: rect.midY - 12 * scale).scaledBy(x: scale, y: scale))
    }
}

/// A button's picture in the tutorial and in the list of gestures and buttons: an SF Symbol, or the stage's own one.
struct ButtonPicture: View {
    /// Names `KeyboardTrackpadShape` where an SF Symbol's name is expected.
    static let keyboardTrackpad = "deskmelt.keyboard.trackpad"

    let symbol: String

    var body: some View {
        if symbol == Self.keyboardTrackpad { KeyboardTrackpadShape().frame(width: 24, height: 24) } else { Image(systemName: symbol) }
    }
}
