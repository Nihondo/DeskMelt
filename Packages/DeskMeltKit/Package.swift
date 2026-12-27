// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "DeskMeltKit",
    defaultLocalization: "en",
    platforms: [.macOS(.v15), .iOS(.v18)],
    products: [
        .library(name: "DMLocalization", targets: ["DMLocalization"]),
        .library(name: "DMProtocol", targets: ["DMProtocol"]),
        .library(name: "DMTransport", targets: ["DMTransport"]),
        .library(name: "DMVideo", targets: ["DMVideo"]),
        .library(name: "DMAudio", targets: ["DMAudio"]),
        .library(name: "DMInput", targets: ["DMInput"]),
        .library(name: "DMGamepad", targets: ["DMGamepad"]),
        .library(name: "DMTheme", targets: ["DMTheme"]),
        .library(name: "DMFileTransfer", targets: ["DMFileTransfer"]),
        .library(name: "DMClient", targets: ["DMClient"]),
        .library(name: "DMClientUI", targets: ["DMClientUI"]),
        .library(name: "DMSettingsPictures", targets: ["DMSettingsPictures"]),
    ],
    targets: [
        .target(name: "DMLocalization", resources: [.process("Resources")]),
        .target(name: "DMProtocol", dependencies: ["DMInput"]),
        .target(name: "DMTransport", dependencies: ["DMProtocol"]),
        .target(name: "DMVideo", dependencies: ["DMProtocol"]),
        .target(name: "DMAudio", dependencies: ["DMProtocol"]),
        .target(name: "DMInput"),
        // Game controllers through the GameController framework (iPadOS and macOS clients); no AppKit or UIKit.
        .target(name: "DMGamepad", dependencies: ["DMInput"]),
        .target(name: "DMFileTransfer", dependencies: ["DMProtocol"]),
        // The one call that needs Objective-C exception handling; used by DMClient only.
        .target(name: "DMAudioObjC"),
        // Shared client (macOS now, iPadOS later): no AppKit or UIKit. The platform comes in through `ClientPlatform`.
        .target(name: "DMClient", dependencies: ["DMProtocol", "DMTransport", "DMVideo", "DMAudio", "DMAudioObjC", "DMInput", "DMGamepad", "DMFileTransfer", "DMLocalization"]),
        .target(name: "DMTheme", resources: [.process("Resources")]),
        // The small pictures of the settings (SwiftUI only, no client code), so that the server can use them too.
        .target(name: "DMSettingsPictures", dependencies: ["DMInput"]),
        .target(name: "DMClientUI", dependencies: ["DMClient", "DMInput", "DMFileTransfer", "DMTheme", "DMLocalization", "DMSettingsPictures", "DMVideo"]),
        .testTarget(name: "DMLocalizationTests", dependencies: ["DMLocalization"]),
        .testTarget(name: "DMProtocolTests", dependencies: ["DMProtocol"]),
        .testTarget(name: "DMTransportTests", dependencies: ["DMTransport"]),
        .testTarget(name: "DMVideoTests", dependencies: ["DMVideo"]),
        .testTarget(name: "DMAudioTests", dependencies: ["DMAudio"]),
        .testTarget(name: "DMInputTests", dependencies: ["DMInput", "DMProtocol"]),
        .testTarget(name: "DMGamepadTests", dependencies: ["DMGamepad", "DMInput"]),
        .testTarget(name: "DMFileTransferTests", dependencies: ["DMFileTransfer", "DMProtocol", "DMInput"]),
        .testTarget(name: "DMClientTests", dependencies: ["DMClient", "DMAudio", "DMAudioObjC", "DMFileTransfer", "DMProtocol"]),
        .testTarget(name: "DMThemeTests", dependencies: ["DMTheme"]),
    ]
)
