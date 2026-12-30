# Contributing to DeskMelt

Thank you for your interest. DeskMelt is a small project with one maintainer, so please open an issue before starting a large change. Issues and pull requests may be written in English or Japanese.

## What you need

| To build | You need |
|---|---|
| Mac and iOS apps | A recent Xcode supporting the Icon Composer `.icon` asset, [XcodeGen](https://github.com/yonaskolb/XcodeGen) (`brew install xcodegen`) |
| Windows server and client | Rust (rustup) and, to cross-build from a Mac, MinGW-w64 (`brew install mingw-w64`) and `rustup target add x86_64-pc-windows-gnu`; or Rust on Windows. The installers also need NSIS (`brew install makensis`) |
| Android app | A Mac with JDK 21 (`brew install openjdk@21`), the Android command-line tools (`brew install --cask android-commandlinetools`) with `platform-tools`, `platforms;android-37.0`, `build-tools;36.1.0` and `ndk;29.0.14206865`, Rust (rustup) with `rustup target add aarch64-linux-android`, and `cargo install cargo-ndk` |
| Running it | [Tailscale](https://tailscale.com) on both machines |

## Building

```sh
xcodegen generate                      # the .xcodeproj is generated and git-ignored
xcodebuild -project DeskMelt.xcodeproj -scheme DeskMeltServer CODE_SIGNING_ALLOWED=NO build
xcodebuild -project DeskMelt.xcodeproj -scheme DeskMeltClient CODE_SIGNING_ALLOWED=NO build
xcodebuild -project DeskMelt.xcodeproj -scheme DeskMeltiOS -destination 'generic/platform=iOS Simulator' build
scripts/build-windows.sh release server   # deskmelt-server.exe into dist/ (needs MinGW-w64)
scripts/build-windows.sh release client   # deskmelt.exe
scripts/build-windows.sh release mcp      # deskmelt-mcp.exe, which the client's installer includes
scripts/build-windows.sh release input-service   # deskmelt-input-service.exe, which the server's installer includes
scripts/build-windows-installer.sh server dist dist/DeskMelt-Server-setup.exe
scripts/build-windows-installer.sh client dist dist/DeskMelt-setup.exe
scripts/build-android.sh debug            # prints the path of the APK
```

`scripts/build-android.sh` expects the tools in Homebrew's folders; set `JAVA_HOME`, `ANDROID_HOME` and `ANDROID_NDK_HOME` if yours are elsewhere. An executable that was not installed by an installer has no **Updates** page. A `DeskMelt.app` built this way does not contain the MCP server; `scripts/build-mcp-mac.sh` explains how to add it.

**Signing.** The project does not carry a team ID. To sign the apps for your own devices, copy `Config/Local.xcconfig.example` to `Config/Local.xcconfig` (ignored by Git) and set `DEVELOPMENT_TEAM`, then run `xcodegen generate` again and leave `CODE_SIGNING_ALLOWED=NO` out of the build commands. Without a team the Mac apps build only with that setting, unsigned, and the server and client then cannot get Screen Recording and Accessibility permission in a way that survives rebuilds: sign with a stable identity to keep those grants.

Keep build output outside any folder that a sync service watches (for example `--scratch-path ~/Library/Caches/DeskMelt/DeskMeltKit-build` for SwiftPM and `CARGO_TARGET_DIR=~/Library/Caches/DeskMelt/cargo` for Cargo).

The Rust workspace is in `Apps/DeskMeltRust`. It contains shared crates and the cross-platform `deskmelt-mcp`, alongside the Windows-only `deskmelt-client-win`, `deskmelt-server-win` and `deskmelt-input-service` packages. The executables of the first two are `deskmelt.exe` and `deskmelt-server.exe`; the third is the optional service that lets the server control administrator windows.

## Tests

```sh
swift test --package-path Packages/DeskMeltKit
xcodebuild -project DeskMelt.xcodeproj -scheme DeskMeltServer -destination 'platform=macOS' CODE_SIGNING_ALLOWED=NO test
xcodebuild -project DeskMelt.xcodeproj -scheme DeskMeltClient -destination 'platform=macOS' CODE_SIGNING_ALLOWED=NO test
(cd Apps/DeskMeltRust && cargo test --locked && cargo clippy --all-targets)
```

The Windows code is behind `cfg(windows)`, so most of it only compiles on Windows; to type-check it from a Mac, add the `x86_64-pc-windows-msvc` target with rustup and run `cargo clippy --all-targets --target x86_64-pc-windows-msvc`. The regular tests do not capture a screen or inject input; `scripts/run-macos-desktop-smoke.sh` is an opt-in test against an installed, signed server.

GitHub Actions is optional. Both `Automated tests` and `Windows apps` run only when explicitly started with `workflow_dispatch`; pushes, pull requests and tags do not start them. Building and testing locally does not require a workflow run. The maintainer may run the workflows manually when hosted checks or Windows release artifacts are needed.

## Changing the protocol

Client and server are always deployed together, so there is no negotiation with older builds. When a change would make a mixed pair misread each other, bump `ProtocolVersion.current` (`Packages/DeskMeltKit/Sources/DMProtocol`), add a sample for every new message or field to `ProtocolSamples`, regenerate the golden files with `DM_UPDATE_FIXTURES=1 swift test --package-path Packages/DeskMeltKit --filter ProtocolFixtureTests`, and make `Apps/DeskMeltRust/crates/dm-protocol` match them (`cargo test`). Clean before building after the version changes.

## Pull requests

- Keep a change to one topic, and say how you tested it (which platforms, whether a real remote machine was involved).
- Add or update tests for behaviour you change. User-visible strings go through `DMLocalization` (English and Japanese) on Apple platforms and the catalogs in `crates/deskmelt-server-win/resources/locales` on Windows.
- `README.md` and `README_ja.md` carry the same content; update both.
- Run the applicable tests above before you open the pull request and report the results. A GitHub Actions run is optional.

By contributing you agree that your contribution is licensed under the [MIT License](LICENSE).
