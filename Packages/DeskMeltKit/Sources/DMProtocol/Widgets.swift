import CoreGraphics
import Foundation

/// The widgets on a Mac server's desktop (`listWidgets`, protocol 29, G-102). `generation` grows with every list; pictures
/// are asked for and answered with it, so that an answer to an older list is recognised.
public struct WidgetList: Codable, Sendable, Equatable {
    public var generation: UInt32
    public var widgets: [WidgetInfo]

    public init(generation: UInt32, widgets: [WidgetInfo]) {
        self.generation = generation
        self.widgets = widgets
    }
}

/// One desktop widget. `windowID` holds only while the server keeps the widget; `key` stays across lists, reconnections
/// and restarts (`<identifier>#<width>x<height>#<n>`, n counting widgets of the same kind and size from the top, then from
/// the left), so a client stores its choice by `key`. `size` is the widget's visible content in points, which is what
/// its pictures show.
public struct WidgetInfo: Codable, Sendable, Equatable, Identifiable {
    public var windowID: UInt32
    public var key: String
    public var title: String
    public var appName: String
    public var bundleID: String
    public var size: CGSize

    public var id: UInt32 { windowID }

    public init(windowID: UInt32, key: String, title: String, appName: String, bundleID: String, size: CGSize) {
        self.windowID = windowID
        self.key = key
        self.title = title
        self.appName = appName
        self.bundleID = bundleID
        self.size = size
    }
}

/// Pictures of widgets of the list `generation`, at most `scale` pixels per point (the server's display caps it).
public struct WidgetPictureRequest: Codable, Sendable, Equatable {
    /// The most windows one request names: a server answers the first this many only, so a client asks for the rest in
    /// further requests (review c31532d..09b174a, Codex R10). `dm_protocol::WidgetPictureRequest::MOST_WINDOW_IDS` too.
    public static let mostWindowIDs = 64

    public var generation: UInt32
    public var windowIDs: [UInt32]
    public var scale: Double

    public init(generation: UInt32, windowIDs: [UInt32], scale: Double) {
        self.generation = generation
        self.windowIDs = windowIDs
        self.scale = scale
    }
}

/// The answer to one `requestWidgetPictures`, in the request's order. `generation` is the server's current list: when it
/// differs from the request's, every picture is missing and the client lists the widgets again.
public struct WidgetPictures: Codable, Sendable, Equatable {
    public var generation: UInt32
    public var pictures: [WidgetPicture]

    public init(generation: UInt32, pictures: [WidgetPicture]) {
        self.generation = generation
        self.pictures = pictures
    }
}

/// A JPEG of the widget's content, or nil when it could not be taken (the widget is gone, or capture failed).
public struct WidgetPicture: Codable, Sendable, Equatable {
    public var windowID: UInt32
    public var jpeg: Data?

    public init(windowID: UInt32, jpeg: Data?) {
        self.windowID = windowID
        self.jpeg = jpeg
    }
}
