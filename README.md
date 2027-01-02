# DeskMelt

[English](README.md) | [日本語](README_ja.md)

**[Download the latest release](https://github.com/Nihondo/DeskMelt/releases/latest)** for Mac, Windows, iPad, iPhone and Android.

> **iPad and iPhone**: Install the public beta with [TestFlight](https://testflight.apple.com/join/x8j59gMD).
>
> **Android**: The app is not on Google Play, so for now you have to sideload the `.apk` file from the release. See [Download](#download) for the steps.

<p align="center">
  <a href="images/deskmelt/hero-demo-en.mp4"><img src="images/deskmelt/readme-demo-en.gif" alt="DeskMelt demo: remote windows side by side with local apps" width="720"></a><br>
  <a href="images/deskmelt/hero-demo-en.mp4">Watch the full video (66 seconds, with sound)</a>
</p>

DeskMelt is a remote desktop application that brings individual windows from another computer (a Mac or a Windows PC) onto your local Mac, Windows PC, iPad, iPhone, or Android device as if they were native local windows. Instead of mirroring and monopolizing an entire remote desktop, you can selectively open only the windows you need and place them side by side with your local applications.

---

## System Requirements

**[Tailscale](https://tailscale.com) is required.** Install it on both the server and the client, and sign both in to the same Tailscale network (tailnet). Encoding and decoding the video have these requirements:

| Platform | OS | Video hardware |
|---|---|---|
| **Mac Server** | macOS 15 or later (Apple silicon or Intel) | Nothing more |
| **Windows Server** | Windows 11 version 24H2 or later (x64) | **An H.264 hardware encoder is required.** Sending HEVC also needs an HEVC hardware encoder |
| **Mac Client** | macOS 15 or later (Apple silicon or Intel) | Nothing more |
| **Windows Client** | Windows 11 version 22H2 or later (x64) | **A GPU with Direct3D 11 is required.** Hardware decoding of H.264 or HEVC is recommended |
| **iPad and iPhone Client** | iPadOS or iOS 18 or later | Nothing more |
| **Android Client** | Android 13 or later (arm64) | Nothing more |

On Windows, DeskMelt has been tested with these CPUs and GPUs. Other PCs that meet the requirements above should also work.

- **Windows Server** (H.264 and HEVC): Intel Core i7-1165G7 (Iris Xe Graphics), Intel Core i5-6300U (HD Graphics 520)
- **Windows Client**: Intel Core i7-1165G7 (Iris Xe Graphics)

A client that cannot decode HEVC receives H.264. **Settings › About** on a Windows server shows the state of its encoders.

---

## Features

### Key Features

- **Individual Windows on Your Local Desktop**: View and control individual remote windows on your local desktop. They sit side by side with your local applications instead of being trapped inside a full-screen mirror, with dialogs and popups tracking naturally.
- **Deep Desktop Integration (Dock, Taskbar & Menus)**: Every running remote app receives its own icon with a distinctive DeskMelt badge in your macOS Dock and ⌘Tab switcher, or a dedicated grouped button on the Windows taskbar. Remote menus appear directly in the Mac menu bar, or in a menu bar inside the window on Windows.
- **JIS Keyboard & Local IME Support**: Works with Japanese JIS keyboards (Kana/Eisu on Mac, Muhenkan/Henkan/Zenkaku-Hankaku on Windows). Convert text directly with the remote IME, or use your local machine's IME (such as macOS Live Conversion) to compose text right at the remote caret.
- **Drag-and-Drop File Transfer & Shared Clipboard**: Freely copy and paste text, rich text, and images between machines. Drag files and folders from Finder or Windows Explorer into remote windows to send them, or drag files out of remote windows onto your local desktop.
- **Secure Connections via Tailscale**: Finding remote machines and encrypting the connection are left to [Tailscale](https://tailscale.com), so there is no port forwarding and no VPN server to set up.
- **Low-Latency, High-Quality Video & Audio**: Hardware HEVC / H.264 encoding at up to 60 fps with Retina resolution, adjusted to your network. While the picture does not change, less video is sent, which saves data and power. You can also hear the apps of your open windows or the entire remote machine.

### Additional Features & Utilities

- **Entire Screen**: View and control a whole remote display in one window. With several monitors, each one opens in a window of its own.
- **Visual Organization & Window Tools**: Distinguish remote windows with colored inner borders (Accent Color or unique color per server), pin windows on top, or make them semi-transparent when inactive.
- **Lossless Window Screenshots**: Capture uncompressed, full-resolution PNG screenshots of any remote window directly from the server to your clipboard or Pictures folder.
- **Remote Notifications**: Notifications that arrive on the remote Mac or Windows PC appear as notifications on your device; click or tap one to open the app.
- **Game Controllers**: Use a controller connected to your device with remote apps. Its buttons can send keys, and Windows games can receive it as a virtual Xbox 360 controller. On iPad, iPhone and Android you can also use the on-screen game pad.
- **Made for iPad, iPhone and Android**: Pair by scanning a QR code, choose between two touch modes (Touch and Trackpad), and use key palettes chosen per app.
- **Handheld Mode**: On an iPad or an Android tablet, tap the button of the keyboard with the trackpad in the toolbar. The remote window stays in the upper half; the lower half has the same buttons, the key palette and a keyboard (JIS, US or ISO, with a Mac's keys or a PC's) with a trackpad, mouse buttons and a wheel, the on-screen game pad, or this device's own keyboard. A half-folded iPhone Duo (iOS 27.1 or later) shows them by itself.
- **Picture in Picture**: On an iPad, an iPhone or an Android device, keep watching a remote window in a small floating window while you use other apps.
- **Headless Mode**: Turn an iPad, an iPhone or an Android device into a keyboard, trackpad and game pad for the remote machine, without a picture. Use it by itself in front of the remote screen, or beside a second device that shows the picture.

---

## Download

Download the apps from the [latest release](https://github.com/Nihondo/DeskMelt/releases/latest). Install **DeskMelt Server** on the computer whose windows you want to use, and **DeskMelt** on the device in front of you. Take all of them from the same release.

| Platform | File | How to install |
|---|---|---|
| **Mac Server** | `DeskMelt-Server-<version>-macos-universal-notarized.zip` | Unzip it and move `DeskMeltServer.app` to the Applications folder before you open it. |
| **Mac Client** | `DeskMelt-<version>-macos-universal-notarized.zip` | Unzip it and move `DeskMelt.app` to the Applications folder before you open it. |
| **Windows Server** | `DeskMelt-Server-<version>-windows-x64-setup.exe` | Run the installer (see the note below). |
| **Windows Client** | `DeskMelt-<version>-windows-x64-setup.exe` | Run the installer (see the note below). |
| **Android Client** | `DeskMelt-<version>-android-arm64.apk` | Open the file on the device and allow the app you opened it with to install apps. To update, install the newer file over it. |
| **iPad and iPhone Client** | [TestFlight](https://testflight.apple.com/join/x8j59gMD) or `DeskMelt-<version>-ios-ipados-unsigned.ipa` | Install it with TestFlight (recommended), or sideload the file (see the note below). |

- **Windows**: The installers are not code-signed yet (see [Code signing policy](#code-signing-policy)), so Windows may show "Windows protected your PC". Choose **More info › Run anyway** if you downloaded the file from the release above. Your browser may also warn you when you download the file; choose to keep it. If Smart App Control is on, Windows can block the installer altogether.
- **iPad and iPhone (TestFlight)**: DeskMelt is not on the App Store; the public beta is on TestFlight. Install Apple's TestFlight app from the App Store, then open [the invitation link](https://testflight.apple.com/join/x8j59gMD) on the iPad or iPhone and follow the steps to install DeskMelt. Each beta version works for up to 90 days; install the next one from TestFlight.
- **iPad and iPhone (`.ipa` file)**: If you do not use TestFlight, you can sideload the file from the release. It is unsigned, so it has to be signed with your own Apple Account by a sideloading tool such as [AltStore Classic](https://altstore.io/). Do not use an account that is in the Apple Developer Program: AltStore may revoke its development certificate. With a free Apple Account the app stops opening after 7 days until you sign it again. You can also build it with Xcode ([CONTRIBUTING.md](CONTRIBUTING.md)).
- **Checking a download**: `SHA256SUMS` in the release lists the SHA-256 of every file.

---

## Quick Start

Get up and running in three simple steps.

### Step 1: Start the Server (Remote Mac or Windows PC)

- **On a Mac:**
  1. Open `DeskMeltServer.app`. A TV icon appears in the menu bar (filled while a client is connected), and on the first launch the **Set Up DeskMelt Server** guide opens.
  2. In the guide (or the menu bar panel), click **Allow…** for **Screen Recording** and **Accessibility**, and grant them in System Settings › Privacy & Security. The guide shows a check mark for each permission once it is granted. On macOS 27.3 or later, Accessibility is called **System & App Protection Override** and you add the app yourself: see [Allow Accessibility on macOS 27.3 or Later](#allow-accessibility-on-macos-273-or-later).
  3. Quit and reopen `DeskMeltServer.app`.
  4. To add a client, click **Pair with Code…** in the guide or the server panel: it shows a six-digit code that changes every minute and works once. You can also note the **Pairing Code** or click the **QR Code** button. You can open the guide again at any time with **Setup Guide…** in the menu bar panel.
- **On a Windows PC:**
  1. On your Windows 11 PC, signed in with the user account whose windows you want to share, run the DeskMelt Server installer (`DeskMelt-Server-<version>-windows-x64-setup.exe`). It installs for that account only and needs no administrator, unless you add **Control of administrator windows** (see [Control Administrator Windows on a Windows PC](#control-administrator-windows-on-a-windows-pc)). Start **DeskMelt Server** from its last page or from the Start menu.
  2. When prompted by Windows Defender Firewall, allow communication.
  3. On the first start, the **Set Up DeskMelt Server** guide opens. It shows whether screen capture is available, the **Pairing Code** with **Pair with Code…** and **Show QR Code** buttons, and **Launch at Login**. Later, click the DeskMelt icon in the taskbar notification area (system tray) to open the server's panel, which also shows the **Pairing Code** with **Pair with Code** and **QR Code** buttons. You can open the guide again at any time with **Setup Guide…** in the panel.

### Step 2: Connect from the Client (Local Mac, Windows PC, iPad, iPhone, or Android)

On the first launch, every client shows a short tutorial: what DeskMelt does, how to install and add a server, and how to open windows. On iPad, iPhone and Android a last page shows the stage's toolbar buttons with their names. The last page has **Add Server…**. Check **Don't show this again** to stop it from opening at launch. You can open it again with **Show Tutorial…** (the DeskMelt menu of a remote window on the Mac and Windows, the window options (⋯, or ⋮ on Android) on iPad, iPhone and Android, and Settings › General).

![On Mac and Windows, enter the six-digit code shown on the server and connect. On iPad, iPhone and Android, scan the server's QR code.](images/deskmelt/fig-pairing-en.jpg)

- **On a Mac or Windows PC:**
  1. On a Mac, open `DeskMelt.app`. On a Windows PC, run the DeskMelt installer (`DeskMelt-<version>-windows-x64-setup.exe`), then start **DeskMelt** from its last page or from the Start menu.
  2. In the sidebar under **Tailnet**, computers running DeskMelt Server appear automatically with a green indicator dot. Select your computer (or click **Add Server**).
  3. Enter the six-digit code that **Pair with Code…** shows on the server, and click **Connect**. To use the pairing code instead, choose **Enter the Pairing Code (16 Characters)**.
  4. The server hands over its pairing code for future reconnections. It is stored in the Keychain on a Mac and in Windows Credential Manager on Windows.
- **On an iPad, iPhone, or Android device:**
  1. Open `DeskMelt`, tap **Add Server**, and select **Scan QR Code**.
  2. Scan the QR code displayed on the server screen. The server is added and connected. Without a QR code, enter the server's host name and the six-digit code that **Pair with Code…** shows.

### Step 3: Open and Use Remote Windows

![A server's screen: select a server on the left to see the apps and windows you can open.](images/deskmelt/shot-01-server-list-en.jpg)

- Once connected, available remote windows appear as cards in the main view.
- **Sort Cards**: Use the menu above the cards to sort by **App Name** (default), **Window Name**, or **Last Opened**. Entire-screen cards stay first. The selection applies to all servers on the client and is remembered across restarts.
- **Resize Cards**: Drag the slider to the left of the sort menu to resize cards from **50% to 200%** (default **100%**). Columns adjust to the window width while text remains readable.
- **Sort Apps**: Use the menu next to the **Apps** heading to sort apps by **Registered Order** (default; Dock or taskbar order), **App Name**, or **Last Opened**.
- **Search**: Type in the **Search Apps and Windows** box on the server's screen to filter by app name and window title.
- Click any window card or app icon to open that window on your desktop.
- **Hints and Shortcuts**: The first time a server's screen lists windows and apps (every client), a remote window opens (Mac and Windows), or the stage or the key palette appears (iPad, iPhone and Android), a short hint explains it. **Shortcuts** in the DeskMelt menu (Mac and Windows) lists DeskMelt's keyboard shortcuts; on iPad, iPhone and Android, **Gestures & Buttons** in the window options (⋯, or ⋮ on Android) lists the touch and trackpad gestures, the toolbar's buttons and the key palette's parts. The list is as tall as its rows need; on the Mac, iPad, iPhone and Android it scrolls past a maximum height. **Show Hints Again** in Settings › General shows the hints once more.

---

## Status

DeskMelt is an early release (version 0.9.4). The client and the server speak a protocol that is not kept compatible between builds, so use a client and a server from the same build, and update every machine together. The apps are in [Download](#download); to build them yourself, see [CONTRIBUTING.md](CONTRIBUTING.md). DeskMelt is an independent project, not affiliated with or endorsed by Tailscale, Apple or Microsoft; their names only say what DeskMelt works with.

---

## User Guide

### 1. Connecting and Server Discovery

The Mac and Windows clients automatically detect machines on your Tailscale network (tailnet) running DeskMelt Server. On iPad, iPhone and Android, add a server with its QR code or host name.

- **Status Indicators**: In the **Tailnet** list, a green dot indicates the device is reachable on the default DeskMelt port (**47800**); yellow means checking; gray means unavailable or offline.
- **Adding Servers**: Select a discovered device and choose **Connect…** to enter the six-digit code from **Pair with Code…** on the server, or its pairing code. You can also click **Add Server** to manually enter any reachable hostname/IP and port.
- **Credential Storage**: Pairing codes are saved securely on your device upon successful connection.
- **Platform Specifics**:
  - **On Mac Client**: Credentials are stored in the macOS Keychain. Discovered devices appear in the sidebar under **Tailnet**.
  - **On Windows Client**: Credentials are stored in Windows Credential Manager (`DeskMeltClient/<host:port>`). You can navigate the server list, search box, app list, slider, and window cards using the keyboard (Tab, Shift+Tab, Arrow keys, Enter, and Shift+F10 / Menu key for context menus). The window supports Mica on Windows 11, light, dark, and high-contrast themes, and per-monitor DPI scaling.
  - **On iPad, iPhone and Android Clients**: Credentials are stored in the Keychain on iPad and iPhone, and encrypted with an Android Keystore key on Android.

### 2. Window Management & Display

Remote windows appear on your screen with their familiar visual appearance and can be moved and resized just like local windows.

- **Move**: Drag the title bar. Windows with custom tab bars (such as Google Chrome) can also be dragged normally. Moving a window locally does not alter its position on the remote machine.
- **Windows Past the Screen Edge (Mac server)**: A Mac server cannot show or click the part of a window that lies beyond the edge of its screen. When you open such a window, or click that part of it, the server moves the window back onto its screen.
- **Resize**: Drag any window border or corner. The remote window resizes in real time to match. Resizing the window on the server also updates your local view.
- **Odd Window Sizes (Windows server)**: Video needs an even number of pixels on each side. When a window is shown at its own size and is an odd number of pixels wide or high, the Windows server makes it one pixel smaller (or larger, if it cannot shrink) once it stops changing, so the picture stays sharp. Maximized, snapped and full-screen windows are left as they are.
- **Minimize**: Minimizing a window minimizes it both locally and on the remote machine. Restoring it from your local taskbar or Dock restores the remote window. Minimized windows are badged as **Minimized** in the server list and can be restored via **Restore and Open**.
- **Close (Stop Viewing vs. Remote Close)**: Clicking the close button stops viewing the window locally by default while keeping it open on the remote machine. To close the window on the remote machine, hold the Option key on Mac or the Alt key on Windows while you click the close button (or select **Close Window on Remote Machine**), or touch and hold the close button on iPad, iPhone and Android. On iPad, iPhone and Android the × at the right end of the toolbar always stops viewing only; the list of windows and the cards on the server's screen have the same ×. To always close it there with the close button, change **Settings › General › Close Button**.
- **Window Border**: Enable **Settings › Display › Window Border** (**Accent Color** or **Color per Server**) to draw a colored inner border around remote windows so you never confuse them with local windows.
- **Sub-windows & Dialogs**: Open/save sheets, confirmation dialogs, popup menus, and IME candidate lists automatically follow their parent window in their exact relative positions as native sub-windows.
  - On Mac and Windows clients, Windows IME candidate windows retain the correct scale as the list grows or shrinks, showing only the visible content.
- **Windows You Bring Up**: When something you do in a remote window opens another window (a new document with ⌘N, for example), that window also opens by itself on the device you used.
- **Entire Screen**: Select the **Entire Screen** card at the top of the window list to view and control a whole remote display in one window. With several monitors, each one has its own card. Closing or minimizing an entire-screen window only affects your local view.
- **Platform Specifics**:
  - **On Mac Client**: Uses native macOS window controls (traffic light buttons). Press ⌘M to minimize and ⌘W (or Option-click the red button) to close the window on the remote machine.
  - **On Windows Client**:
    - Windows from a Mac server appear inside a standard Windows window frame with an attached remote menu bar.
    - **Video Compatibility**: If Windows cannot initialize HEVC decoding, DeskMelt automatically requests H.264 for new windows and reconnections while retaining the server's resolution, low-latency and maximum frame-rate settings. This does not change the server's saved settings. Restart the Windows client after installing HEVC support so it can check again.
    - Windows from a Windows server appear borderless by default, using the remote application's native title bar, tabs, and window controls. You can switch to a standard local title bar in **Settings › Display › Windows Title Bar**.
    - When clicking the remote close button (×) on Windows apps, DeskMelt detects the button click (including custom title bars in Explorer, Edge, and Chrome) and applies your **Close Button** preference (stopping the local view by default, or requesting remote close).
    - Windows snapping (Win+Left / Win+Right) works natively when the viewer window is focused.
  - **On iPad, iPhone and Android Clients**:
    - **Fit to Screen**: Resizes the remote window to your device's screen while you view it, and puts it back afterwards.
    - **Keep Remote Size**: Leaves the remote window's size alone and scales the picture down to fit. Pinch to zoom in; a small map in the corner shows which part you see.
    - **Hide Toolbar**: To use the whole screen, hide the toolbar with the ⌃ button beside the × (on a screen with room for it) or from the window options (⋯, or ⋮ on Android); tap the handle at the top edge to bring it back.

### 3. Desktop & System Integration

DeskMelt integrates remote applications directly into your local desktop environment so you can manage them just like local applications.

![Where a remote app's menus and icons appear: the menu bar at the top of the screen and the Dock on a Mac, inside the window and in the taskbar on Windows.](images/deskmelt/shot-02-menubar-dock-en.jpg)

- **Launch from a Pinned App**: Open a remote app once, then keep its icon in the Mac Dock or pin its Windows taskbar button. Opening that pinned app starts DeskMelt if needed, connects to its saved server, and does the same as opening the app from the Apps list. The window returned by the server is shown in front; if that same window is already displayed locally, it is brought forward. Some apps create a new window when launched, just as they do from the Apps list. If the server list is not open yet, it may also open; an existing list stays in the background.
  - After updating from an older version, open the remote app again and recreate its Dock/taskbar pin. Old pins are not migrated.
  - On Mac, turning off Dock integration stops the running proxy icons but keeps generated apps, so pinned apps can still launch. **Forget Server** disables its saved app launchers; add the server and pin the app again to use them.

- **Platform Specifics**:
  - **On Mac Client**:
    - **Dynamic Menu Bar**: When a remote window is focused, its actual application menu appears directly in your local Mac menu bar. For Windows apps, missing application menus are supplemented with native items like **About**, **Close Window on Remote Machine**, and **Quit App on Remote Machine**.
    - **Dock & ⌘Tab App Switcher**: Every running remote app receives its own icon in your local Dock and ⌘Tab switcher, labeled with the remote app name, server name, and a DeskMelt badge. Quitting an app from the Dock or ⌘Tab closes its local windows while keeping it running on the server.
    - **Menu Bar Pointer Tracking**: Moving your cursor into the menu bar immediately activates the remote app proxy so menus respond without delay.
  - **On Windows Client**:
    - **Taskbar Grouping & Badges**: Each remote app gets its own taskbar button with the app's name and a badged icon.
    - **Mac Server Menus**: Windows from a Mac server have a menu bar with the Mac application's menu items, submenus, and keyboard shortcuts.
    - **Windows Server Menus**: Windows from a Windows server include a compact floating **DeskMelt** button over the viewer (movable to any of the four corners), an extended system menu (Alt+Space), and the **Ctrl+Alt+Shift+D** shortcut to access window commands and settings.
  - **On iOS / iPadOS Client**:
    - In iPadOS 26 or later, an additional **DeskMelt** menu appears in the system menu bar while viewing a remote window.
    - The window options menu (⋯) groups its commands by topic: **Window Actions** (stop viewing, window picture, send files, minimize and close on remote), **Display** (keep remote size, show whole window, Handheld Mode, Picture in Picture), **Keyboard** (use this device's input method, the drawn keyboard's layout), **Touch**, **Key Palette**, **Game Controller**, **Headless Mode** and **Help**, and **Show Servers** and **Settings…**. The in-app window switcher picks another remote window.

- **On Android Client**: The window options (⋮) are arranged as on iPad. On Mac windows, the yellow button minimizes the window on the remote machine and the green button switches between **Fit to Screen** and **Keep Remote Size**. Dialogs a remote window opens appear over it and take your touches and typing.
- **Controls for Each App (iPad, iPhone and Android)**: **App Controls…** gathers the touch mode, the key preset, the game controller settings and **Show On-Screen Game Pad** for one app. Open it from the key palette's menu or from **Settings › App Settings**.

- **Desktop Widgets of a Mac Server**: Widgets placed on the remote Mac's desktop (Calendar, Weather and so on) can be shown over your local window. They are pictures, refreshed about every two seconds while shown; taps and clicks are not sent to them.
  - Choose them first in the server's screen: **Widgets › Choose…** lists the widgets on the server's desktop. Tick the ones to show; they appear in the order you chose them (drag them on Mac and iPad, or use **Move Up** / **Move Down** on Android and Windows). The choice is kept for that server; a widget that is gone from the server stays chosen until you choose **Forget Them**.
  - Show them with **Show Widgets** (Mac: DeskMelt menu or ⌃⌥⌘G; Windows: DeskMelt menu or Ctrl+Alt+Shift+G; iPad and iPhone: swipe up with three fingers, ⌃⌥⌘G or the window options ⋯; Android: swipe up with three fingers or the window options ⋮). With none chosen yet, the list to choose them opens first.
  - Close them by tapping or clicking anywhere, with Esc, or (iPad and iPhone) by swiping with three fingers; on Android, Back closes them too.
  - Only a Mac server offers widgets. Its DeskMelt Server needs Accessibility permission for them.

### 4. Keyboard Input & Shortcuts

DeskMelt supports Japanese JIS keyboards, and both the remote and the local input method.

- **JIS Keyboards**: The input switching keys of Japanese JIS keyboards work. Switching between Japanese and alphanumeric input operates smoothly without disrupting your local input source:
  - **On Mac Client**: Uses the Kana (かな) and Eisu (英数) keys.
  - **On Windows Client**: Uses the Muhenkan (無変換 → 英数), Henkan/Hiragana (変換 / ひらがな → かな), and Zenkaku/Hankaku (半角/全角 toggle) keys.
- **Local vs. Remote Shortcuts**: System shortcuts such as app switching and system search run locally by default. You can forward system shortcuts to the remote machine in **Settings › Keyboard › Shortcuts**: for each one choose **This Mac** (**This PC** on Windows), **Remote in Entire Screens**, or **Always Remote**. On a Mac, the group **⌃ Arrow Keys and ⌃1–9** (Mission Control and Spaces; Win+arrows and Win+1–9 on a Windows server) is one of them. On an iPad, ⌘Tab and ⌘Space stay on the iPad and every other shortcut, including ⌃ with arrow keys and ⌃ with 1–9, goes to the remote machine.
- **Typing with the Local Input Method**: Enable **Use This Mac's Input Method** (**Use This PC's Input Method** on Windows, **Use This Device's Input Method** on iPad and Android; per window or globally in Settings) to compose text using *this* machine's input method (macOS Live Conversion or the Windows IME, user dictionary, and dictation) instead of the remote IME. Composed text appears at the remote caret position, and finalized text is typed directly into the remote application.
- **Key Mapping**: Send a key of this device's keyboard as another key, or as a key with modifiers (for example 無変換 as 英数, or a key as ⌘A), separately for Mac servers and Windows servers, in **Settings › Keyboard › Key Mapping** (Mac, iPad, Android and Windows). Press the key to map, then press the key to send or choose one from the list. Caps Lock and the modifier keys cannot be mapped, and while a window types with the local input method the keys that type are left to it.
- **Platform Specifics**:
  - **On Mac Client**:
    - Grant Accessibility permission ([**System & App Protection Override** on macOS 27.3 or later](#allow-accessibility-on-macos-273-or-later)) when prompted to allow forwarding special shortcuts (like Kana/Eisu and ⌘W).
    - Control+Option+Command combinations (⌃⌥⌘) are reserved for local DeskMelt actions (e.g., ⌃⌥⌘J for Local Input Method, ⌃⌥⌘I for statistics).
  - **On Windows Client**:
    - Keys go directly to the remote machine while a viewer is active.
    - **Modifier Key Mapping (Mac Server)**: Choose **Ctrl is Command, Win is Control** (default; Ctrl works like ⌘) or **Ctrl is Control, Win is Command** in **Settings › Keyboard › Ctrl and Win on a Mac**.
    - **Modifier Key Mapping (Windows Server)**: Left Ctrl maps to Ctrl and Win maps to the Windows key.
    - **System Shortcut Forwarding**: For the Windows Key (Win, Win+..., Ctrl+Esc), App Switcher (Alt+Tab), and Input Source (Ctrl+Space), choose **This PC**, **Remote in Entire Screens**, or **Always Remote** in **Settings › Keyboard › Shortcuts**.
    - Ctrl+Alt+Shift combinations are reserved for local DeskMelt actions (**Ctrl+Alt+Shift+W** to Stop Viewing, **C** to Copy Picture, **S** to Save Picture, **T** to Keep Window on Top, **J** for Use Local Input Method, **I** for Statistics, and **D** to open the DeskMelt popup menu).
  - **On iPad, iPhone and Android Clients**:
    - **Software Keyboard**: An interactive input bar floats above the software keyboard for composing text and sending it to the remote app.
    - **Key Palette**: A scrolling row of essential keys not found on mobile keyboards: Escape, Tab, arrow keys, function keys, and modifier keys (⌃ ⌥ ⌘ ⇧). Tap a modifier once for the next key, or double-tap to lock it on. Choose or customize presets (Standard, Terminal, Novel Game, Code Editor) in **Settings › Touch › Key Palette**.
    - **Floating Key Palette**: Turn on **Float Key Palette** (in **Key Palette** of the window options: ⋯, or ⋮ on Android) to place the palette anywhere on the screen and use shortcuts and mouse actions without the keyboard.
    - **Hardware Keyboards**: External hardware keyboards are transmitted directly; choose **Automatic**, **JIS**, **ANSI** or **ISO** in **Settings › Keyboard › Keyboard Layout**. **Automatic** recognizes a Japanese keyboard by a key only it has, and otherwise uses the result of **Identify Keyboard…**.
- **Connecting to a Windows Server**: When connecting to a Windows server from any client, the server's **General › Command Key (⌘)** setting controls whether local ⌘ keys map to Control (Ctrl+C, Ctrl+V), the Windows key, or split left/right. Windows of apps that run as administrator can be seen but not controlled; when you open one, DeskMelt says so in the middle of the window (press **OK** to hide the message). While Windows shows a User Account Control prompt, every window says so until someone answers it at the PC. To control these windows and answer the prompts from your device, see [Control Administrator Windows on a Windows PC](#control-administrator-windows-on-a-windows-pc).

### 5. Mouse, Touch & Game Controller

You can use a mouse or trackpad, touch, and game controllers. On iPad, iPhone and Android, choose one of two touch modes.

![Touch and Trackpad compared. Click: tap in both. Scroll: move one finger in Touch, two fingers in Trackpad. Right-click: tap with two fingers, or hold and lift, in both. Drag: hold, then move in Touch; in Trackpad, tap, then move at once, or hold, then move.](images/deskmelt/fig-touch-modes-en.jpg)

An iPad, an iPhone or an Android device can also keep the window in a small window over other apps, or become the controls alone. An iPad or an Android tablet can split its screen, with the window above and the controls below. Each is described below.

![Three ways to use a window on a tablet or a phone. Handheld Mode: the window in the upper half, and a keyboard with a trackpad in the lower half, on a tablet and on a half-folded phone that stands like a laptop. Picture in Picture: the remote window in a small window over another app. Headless Mode: a tablet with no picture, used as the keyboard and trackpad in front of the remote Mac's own screen, or as a game pad beside another device that shows the picture.](images/deskmelt/fig-tablet-modes-en.jpg)

- **Platform Specifics**:
  - **On Mac and Windows Clients**:
    - Clicks, dragging, secondary clicks, and scrolling work with full responsiveness.
    - Remote cursor shapes (pointers, text carets, resize arrows, hand cursors) are mirrored in real time.
    - Game controllers connected to your Mac (Xbox, PlayStation, Switch Pro) can control remote windows using customizable profiles. On Windows, XInput-compatible controllers control the active remote window; choose a profile or **Send as Game Controller** (when the server supports it) in the **Game Controller** menu. App choices are remembered. Make and edit your own profiles in **Settings › Game Controller**. Switching focus or opening a local menu releases held inputs.
  - **On iPad, iPhone and Android Clients**: Choose the touch mode for each app with the toolbar's touch button, and the default one in **Settings › Touch**.
    - **Touch** (default): Your finger points where it touches. Two fingers move a zoomed-in view.
    - **Trackpad**: The whole screen is a trackpad that moves the pointer. While the window is zoomed in, the view scrolls by itself when the pointer nears the edge; turn this off with **Scroll at the Edges in Trackpad Mode** in **Settings › Touch**.
    - **External Mouse or Trackpad**: Clicks, right-clicks, drags and scrolls where it points, in either touch mode.
    - **Long Press Time**: How long a finger must rest before it counts as a long press (the ring around the finger closes). If long presses fire by mistake while your finger rests, make it longer; if you find yourself waiting, make it shorter. Set it in **Settings › Touch** (0.3–1.2 seconds, 0.5 by default); open windows change at once.
    - **Game Controllers**: Connect an Xbox, PlayStation, or Switch Pro controller to control remote windows via profiles: **Arrow Keys and Z/X** (default), **WASD**, or **Novel Game**. Manage profiles in **Settings › Game Controller**, which also lists the connected controllers; choose one for the current app from **Game Controller** in the window options (⋯, or ⋮ on Android). **Settings › App Settings** lists the apps that have settings of their own.
    - **On-Screen Game Pad**: Turn on **Show On-Screen Game Pad** (in **Game Controller** of the window options: ⋯, or ⋮ on Android; or in the app controls) to overlay a virtual D-pad, action buttons and left and right analog sticks directly over the window. A stick follows the finger that started on it until you lift it. To press a stick in (L3 / R3), tap the small button above it, or tap the stick twice quickly and keep your finger down on the second tap: the stick stays pressed in until you lift that finger, and you can push it at the same time.
- **Handheld Mode (iPad and Android Tablets)**: The window in the upper half of the screen, and what you type and point with in the lower half.
    - **Open and Close**: Tap the button of the keyboard with the trackpad in the toolbar, and tap it again to go back to one screen. **Handheld Mode** is also under **Display** in the window options (⋯, or ⋮ on Android). The toolbar's buttons move to the lower half and keep their order.
    - **Panels**: Three buttons side by side choose what is in the lower half: this device's own keyboard, the keyboard with the trackpad, or the game pad. The lit one is what is shown; tap it again to go back to one screen.
    - **Layout of the Keyboard**: Choose its layout and its key arrangement (**Mac** or **Windows**) under **Keyboard** in the window options, or in **Settings › Touch**.
    - **On One Screen**: The keyboard button shows and hides this device's own keyboard, and the game pad button the game pad over the window. On a phone held upright the game pad is under **Game Controller** in the window options.
    - **Touch Mode**: The touch button is dimmed while the trackpad of the lower half is shown.
    - **Modifier Keys**: Hold one while you press another key, tap it for the next key only, or tap it twice to keep it down.
    - **Mouse Buttons**: Hold one down and move a finger on the trackpad to drag.
    - **Size of the Halves**: Drag the grip between them. Tap it twice for equal halves.
    - **Room Needed**: The screen must be at least 600 points wide, with 240 points for each half. Smaller screens do not have the button.
- **Picture in Picture (iPad, iPhone and Android)**:
    - **Start**: Choose **Display › Picture in Picture** in the window options (⋯, or ⋮ on Android), then switch to another app. To start it whenever you leave DeskMelt with a window open, turn on **Start When Leaving the App** in **Settings › Display**.
    - **Go Back**: Open DeskMelt again, or use the button in the small window.
    - **View Only**: It shows the whole window, and you cannot control the window from there. Dialogs are not shown, and small text in a large window is hard to read. The remote window keeps its size.
    - **Sound**: Remote sound plays only while the small window is shown.
    - **Pause and Close**: On an iPad or iPhone, pausing the small window stops both the picture and the sound. When the remote window closes, the small window closes too. On Android it stays and says that the window was closed.
- **Headless Mode (iPad, iPhone and Android)**: The device becomes the remote machine's keyboard, trackpad and game pad, and shows no picture. Use it where you can see the remote machine's own screen, or beside another device that shows the picture.
    - **Open and Close**: Choose **Headless Mode** on the server's screen or in the window options (⋯, or ⋮ on Android). The button at the top left goes back.
    - **By Itself**: The controls work the server's entire screen: keys go to the window in front, and the pointer moves on to the next monitor. The device shows no picture and plays no sound.
    - **With a Second Device**: Open a window or the entire screen in DeskMelt on the other device (iPad, iPhone, Android, Mac or Windows). The controls work the window it shows, change with it when it shows another one, and what you open from the controls appears there. The pointer is drawn there too, until you use that device's own mouse or touch its screen.
    - **Choosing the Window**: Tap the title to keep the controls on one window or one monitor instead of **Automatic**.
    - **Panels**: The keyboard with the trackpad, the game pad, and this device's own keyboard. On a narrow screen, such as an iPhone held upright, the trackpad is large and you type with the device's own keyboard.
    - **Older Servers**: With a server that does not have **Headless Mode** yet, **Automatic** is always the entire screen, and the pointer is not drawn on the other device. Update the server and both devices to use the two together.
- **Sending as a Game Controller (Windows Servers)**: By default, a connected controller or the on-screen game pad is sent as the keys of the chosen profile. For Windows games that expect a controller, turn on **Send as Game Controller** in the **Game Controller** menu: the remote PC then sees a virtual Xbox 360 controller. This works from every client, including the on-screen game pad on iPad, iPhone and Android, and is remembered for each app.
  - The Windows PC running the server needs the [ViGEmBus](https://github.com/nefarius/ViGEmBus/releases) driver. It is not included with DeskMelt, and its development has ended. After installing it, reconnect from the client. **Settings › About** on the Windows server shows whether it is installed (**Virtual Controller (ViGEmBus)**).
  - Without the driver, and on Mac servers, this option is not available and controllers are sent as keys.

### 6. Clipboard, File Transfer & Audio

Share text and files between machines, and hear remote audio on your device.

- **Bidirectional Clipboard**: Copying text, rich text, or images on either machine makes them immediately available on the other. Passwords and sensitive data marked private by password managers are not shared. Toggle clipboard sharing in **Settings › General › Share Clipboard**.
- **Sending Files via Drag-and-Drop**: Drag files or folders from your local file manager and drop them onto a remote window. A progress badge appears over the window with a cancel button. Files are delivered to the remote application under the drop point (or saved to the remote Downloads / configured folder).
- **Taking Files Out of a Remote Window**: Drag files or folders out of a remote window (such as remote Finder or File Explorer) past the window edge and drop them onto your local desktop or file manager. The files are copied locally with a progress badge (press Esc to cancel).
- **Platform Specifics**:
  - **On Mac Client**: Send and receive files by drag and drop with Finder.
  - **On Windows Client**: Send and receive files by drag and drop with File Explorer.
  - **On iOS / iPadOS Client**: Supports sending files by dragging and dropping onto a remote window or choosing **Window Actions › Send Files…** in the window options (⋯) (with progress badge and cancel button); dragging files out of a remote window is not yet supported. Clipboard sharing is fully available.
  - **On Android Client**: Clipboard sharing carries text and images: the remote clipboard is copied to the device while DeskMelt is in front, and the **Paste** button in a window's bar sends the device's clipboard to the remote machine and pastes it there. Choose **Window Actions › Send Files…** in the window options (⋮) to pick files and send them to the window, with a progress badge and cancel button; dragging files out of a remote window is not supported.
- **Audio Output Modes**: Select audio playback behavior in **Settings › General › Sound**:
  - **Apps of Open Windows** (default): Plays only the apps of windows you have open.
  - **Entire Remote Machine**: Plays everything the remote machine plays, including system sounds.
  - **No Sound**: Plays no remote audio.

### 7. Remote Notifications

Notifications that appear on a remote Mac or Windows PC are forwarded to your local device, complete with the sender application name and remote machine name.

- **Interaction**: Clicking a forwarded notification brings the corresponding remote window forward or activates the remote notification banner so the application opens the relevant content.
- **Configuration**: Toggle in the client with **Settings › General › Show Remote Notifications** and on the server with **Settings › Security › Forward Notifications**. Notifications silenced by Do Not Disturb or Focus modes are not forwarded.
- **Platform Specifics**:
  - **On Mac Client**: Delivered as native macOS Notification Center banners.
  - **On Windows Client**: Delivered as native Windows 11 toast notifications.
  - **On iOS / iPadOS Client**: Delivered as in-app notifications while DeskMelt is active and connected.
  - **On Android Client**: Delivered as Android notifications, one channel per server, while DeskMelt is connected to the server; Android asks once for permission to show notifications. Tapping one opens the window of the app that sent it.

### 8. Window Utilities: Pinning, Fading, Screenshots & Diagnostics

DeskMelt provides practical productivity utilities accessible from each window's menu or shortcuts.

- **Keep Window on Top**: Pins the remote window above all other local application windows.
- **Fade Window While Inactive**: Makes the remote window semi-transparent whenever it loses focus. Adjust visibility from 20% to 90% in **Settings › Display › Faded Window Opacity**.
- **Copy / Save Window Picture**: Captures a lossless, full-resolution PNG screenshot of the remote window taken directly before video compression, without borders or overlays. Copy it to your clipboard or save it to your local Pictures folder (its DeskMelt folder on Windows).
  - **On iPad, iPhone and Android**: Choose **Window Actions › Window Picture…** from the window options (⋯, or ⋮ on Android), then **Save to Files…** or **Share…** in the preview. Both use the original server PNG; only the preview is reduced in size. You can cancel while the picture is being fetched.
- **Statistics**: Shows the frame rate (fps), latency, network round trip, video and audio data rates, audio dropouts and more in a corner of the picture, as **Compact** or **Detailed**. While the picture does not change, less video is sent, so the frame rate and the data rate go down.
- **Platform Access & Shortcuts**:
  - **On Mac Client**: Accessible from the **DeskMelt** menu in the menu bar. Shortcuts: **⌃⌥⌘T** (Pin), **⌃⌥⌘C** (Copy Picture), **⌃⌥⌘S** (Save Picture), **⌃⌥⌘I** (Statistics).
  - **On Windows Client**: Accessible from the window's **DeskMelt** menu button, system menu (Alt+Space), or **Ctrl+Alt+Shift+D**. Shortcuts: **Ctrl+Alt+Shift+W** (Stop Viewing), **Ctrl+Alt+Shift+C** (Copy Picture), **Ctrl+Alt+Shift+S** (Save Picture), **Ctrl+Alt+Shift+T** (Pin), **Ctrl+Alt+Shift+J** (Use Local Input Method), **Ctrl+Alt+Shift+I** (Statistics).
  - **On iPad, iPhone and Android Clients**: Window pictures are in the window options (⋯, or ⋮ on Android); the statistics are in **Settings › Statistics**.

### 9. Security, Permissions & Remote Lock

DeskMelt is designed with security and privacy at its core.

- **Protected by Tailscale**: Connections are restricted strictly to authenticated devices on your Tailscale network. To allow another user on your tailnet to connect, enable **Allow Other Tailscale Users** in server security settings.
- **Pairing Authentication**: Only clients possessing the server's pairing code can connect. Pairing codes can be regenerated at any time from the server panel.
- **Six-Digit Codes**: A six-digit code works only while **Pair with Code** is open on the server, changes every minute, lets one device in once, and stops after five wrong tries or five minutes. The server hands that device its pairing code, so later connections use the pairing code.
- **Remote Lock Detection & Remote Unlock**: If a remote Mac locks (due to screensaver, display sleep, or user lock), DeskMelt displays “The remote machine is locked”. Click **Unlock…** to enter your password and unlock the remote session directly from your client. **Open Entire Screen** beside it shows the remote Mac's lock screen itself: you can click and type there, for example to unlock it or to switch users. The entire screen shows the lock screen without the message over it.
- **System Dialogs on a Remote Mac**: Some macOS dialogs belong to no app window, such as a keychain access prompt or the warning shown the first time a downloaded app opens. While one is open, every remote window except an entire screen says so; click **Open Entire Screen** to see and answer it there.
- **Administrator Windows on a Windows PC**: Off unless you install the optional part and turn it on at the PC. Each connection then has to be allowed on the device too. See [Control Administrator Windows on a Windows PC](#control-administrator-windows-on-a-windows-pc).
- **Keep Screen Unlocked**: Connected servers automatically keep the remote system and display awake. Enable **Keep Screen Unlocked** in server settings to maintain this protection even when no clients are currently connected.
- **System Permissions**:
  - **Mac Server**: Requires **Screen Recording** (to capture windows) and **Accessibility** (to inject input).
  - **Mac Client**: Requires **Accessibility** permission to forward system shortcuts and JIS Kana/Eisu keys.
  - **Windows Server & Client**: Requires allowing network communication through Windows Defender Firewall.

---

## Settings Reference

DeskMelt and DeskMelt Server support both English and Japanese, automatically matching your operating system or application language preferences.

### Client Settings (DeskMelt › Settings… / ⌘, / Settings Window)

- **General**: Remote sound output, clipboard sharing, file transfer, **Show Remote Notifications**, close button behavior (**Stop Viewing** or **Close on Remote Machine**), **Video Quality** (**Standard**, **High**, **Low**), **Show Tutorial at Launch**, **Show Tutorial…**, and **Show Hints Again**.
- **Keyboard**: Local input method toggle (**Use This Mac's Input Method**, **Use This PC's Input Method** or **Use This Device's Input Method**), **Keyboard Layout** and **Identify Keyboard** (all but the Mac), key mapping, modifier key mapping (**Ctrl and Win on a Mac** for Mac servers on the Windows client; right ⌘ mapping for Windows servers), and, on Mac and Windows, where each system shortcut goes (**This Mac** / **This PC**, **Remote in Entire Screens**, or **Always Remote**).
- **Touch** (iPad, iPhone and Android): default touch mode, edge scrolling in trackpad mode, **Long Press Time**, the **On-Screen Keyboard** of the lower half, and the **Key Palette** with its presets.
- **Game Controller**: the connected controllers, and the game controller profiles: make a new one, duplicate or delete one, and choose the key each control sends (a key combination, a special key, a modifier, a mouse click or wheel, or text). Built-in profiles cannot be changed; duplicate one to make your own.
- **App Settings** (iPad, iPhone and Android): the apps that have settings of their own.
- **Display**: Window size (**Fit to Screen** or **Keep Remote Size**, iPad, iPhone and Android), **Picture in Picture** when you leave the app (iPad, iPhone and Android), window border (**Off**, **Accent Color**, **Color per Server**), title bar of Windows servers' windows (**Windows Title Bar Only** or with a local title bar), remote apps in the Dock or taskbar, faded window opacity (20–90%), and **Menu Button Position** (Windows client).
- **Statistics**: **Show Statistics Overlay**, detail (**Compact** / **Detailed**), position, and **Show Diagnostics**.
- **Servers**: Inspect saved server connections, view network addresses, and remove saved credentials (**Forget**).
- **MCP** (Mac and Windows): Register the MCP server with AI tools, open its configuration file, and check it. See [Using DeskMelt from AI Tools (MCP)](#using-deskmelt-from-ai-tools-mcp).
- **Updates** (Mac and Windows): the current version, **Check for Updates…**, and **Check for Updates Automatically**. See [Updating the Mac and Windows Apps](#updating-the-mac-and-windows-apps).
- **Permissions** (Mac): The state of the permissions DeskMelt needs.
- **About**: The version and system information.

### Server Settings (DeskMelt Server Panel › Settings…)

- **General**: Server name shown on clients, **Launch at Login**, **Keep Screen Unlocked**, and Command key mapping (Windows server).
- **Security**: Pairing code management (copy, QR code, six-digit code, regeneration), **Allow Other Tailscale Users**, **Allow File Transfer** with custom **Save Folder**, and **Forward Notifications**.
- **Video**: Codec selection (**Automatic / HEVC / H.264**), maximum resolution (**Automatic / Retina / 1x**, Mac server only), and maximum frame rate (60 / 30 fps). On Windows, Automatic prefers HEVC when the server's hardware encoder is available and tries H.264 if starting HEVC fails. Explicit HEVC reports a failure instead. A client's H.264 request is respected. Changes apply to newly opened streams; existing windows keep their codec, and child windows inherit it. Windows shows the reason when its HEVC encoder is unavailable; installing a decoder extension does not establish encoder support.
- **Network**: Listening port configuration (1–65535, default: 47800; servers launched with `--port` show the active port and lock editing).
- **Permissions**: On a Mac, verification of Screen Recording and Accessibility authorizations and links to system privacy settings. On Windows, whether screen capture is available, a **Windows Firewall…** shortcut and, with the optional part installed, **Control Administrator Windows Remotely** ([details](#control-administrator-windows-on-a-windows-pc)).
- **Updates**: the same as in the client.
- **About**: The version and system information. On Windows, it also shows the state of the hardware encoders and the virtual controller (ViGEmBus).

---

## Advanced Usage & Tips

### Updating the Mac and Windows Apps

DeskMelt and DeskMelt Server for the Mac and Windows look for a new version once a day and ask before they install it. To look right away, open **Settings… › Updates** in the client or the server; the Mac client also has **DeskMelt › Check for Updates…**. Turn off **Check for Updates Automatically** on the same page to stop the daily check.

- A client and a server of different versions may be unable to connect, so update all your devices together.
- Installing an update restarts the app: updating the server disconnects its clients for a moment.
- If an AI tool uses DeskMelt's MCP server, restart that tool after updating the client.
- On Windows, the **Updates** page appears only in the apps installed with the installer.
- With **Control of administrator windows** installed, every update of the Windows server asks for an administrator's approval.

To remove a Windows app, quit it and uninstall it in Windows **Settings › Apps › Installed apps**. Your settings and saved servers stay on the PC.

### Control Administrator Windows on a Windows PC

Windows keeps ordinary apps, DeskMelt Server included, from controlling apps that run as administrator and from answering User Account Control prompts. An optional part of DeskMelt Server makes both possible from your devices. It is not installed unless you choose it.

> **Before you turn it on**: a connected device that is allowed can approve changes to the whole PC. Turn it on only on a PC that you alone use, and keep the pairing code to yourself.
>
> While it is on, a malicious program that is already running on the PC could misuse it to get administrator rights without your approval. Turn it on only while you need it, and do not use it on a PC where you run programs you do not trust.

1. **Install the optional part.** Run the DeskMelt Server installer, also when the server is installed already, and select **Control of administrator windows**. An administrator has to approve it. The installer is not code-signed yet, so Windows shows its publisher as unknown and cannot tell you whether the file is genuine: use only an installer from the [latest release](https://github.com/Nihondo/DeskMelt/releases/latest). The server is then installed in Program Files.
2. **Turn it on at the PC.** Disconnect all devices, sit at the PC, open **Settings… › Permissions** in DeskMelt Server and turn on **Control Administrator Windows Remotely**. Windows asks for an administrator's approval, and then for Windows Hello (face, fingerprint or PIN) or your password.
3. **Allow it on your device.** Open an administrator's window: DeskMelt asks whether this device may control administrator windows and User Account Control prompts on that PC. Choose **Allow**. This lasts until the connection ends; the next connection asks again.

- **User Account Control prompts**: while one is open, your windows say so. Choose **Allow** if you have not yet, then **Open Entire Screen**: the prompt appears there and you can answer it.
- **Turning it off**: to stop it for the current connection, open the server's menu in the server list (right-click, or touch and hold) and turn off **Control Administrator Windows**. To stop it for every device, turn off the switch at the PC, which needs no approval. To remove the part, run the installer again and clear it, or uninstall the server.
- **Connecting from the PC itself**: while the switch is on, the server refuses connections from its own PC, so that a program there cannot simply connect and approve its own changes. This does not stop every malicious program (see the note above).
- **AI tools**: the MCP server can neither control administrator windows nor answer User Account Control prompts, even while this is on.
- **What still does not work**: the lock screen and the sign-in screen, Ctrl+Alt+Del, and, for administrator windows, resizing from your device, their menus in DeskMelt's menu bar, and dropping files on them.

### Running a Second Server on a Single Mac

For testing or separating environments, launch an independent server instance with a custom name and port:

```sh
open -n /Applications/DeskMeltServer.app --args --instance test2 --port 47801
```

Each instance maintains its own distinct pairing code, settings, and menu bar icon.

### Windows Server on a PC Without a Monitor

When no display is connected, Windows draws nothing on the desktop, so the Windows server has no windows to show. For a PC that runs without a monitor, connect a display emulator (a dummy HDMI or DisplayPort plug) or install a virtual display driver. Specific products have not been tested with DeskMelt.

### Command-Line Startup (Windows Client)

The Windows client can connect to a server and open a specific window directly from the command line:

```bat
deskmelt.exe --host <hostname-or-ip> [--port 47800] [--code <pairing-code>] [--open "<app-or-window-name>"]
```

If the pairing code is omitted, the saved code in Windows Credential Manager is used automatically.

### Using DeskMelt from AI Tools (MCP)

DeskMelt includes an MCP server, `deskmelt-mcp`, that lets AI tools such as Claude Code or Claude Desktop see and operate the remote windows you allow. The AI tool starts it when it needs it, so nothing has to be running in DeskMelt.

1. **Register it.** Open **Settings › MCP** and choose **Copy Claude Code Command** (then run the copied command in a terminal) or **Copy Claude Desktop JSON** (then add it to Claude Desktop's configuration). On a Mac the program is inside DeskMelt.app; on Windows it is `deskmelt-mcp.exe`, next to `deskmelt.exe`.
2. **Choose what it may use.** **Open Configuration File** creates the file if it does not exist and opens it; **Show in Finder / File Explorer** shows where it is. An existing file is never overwritten. Add each server and the apps or windows the AI tool may use:

```json
{
  "servers": [
    {
      "name": "my-pc",
      "host": "my-pc",
      "code": { "keychain": true },
      "allow": { "apps": ["notepad.exe"] }
    }
  ]
}
```

3. **Check it.** **Check Configuration** reports mistakes and whether each server's pairing code can be found, without connecting.

- **Pairing code**: `"code": { "keychain": true }` uses the code saved when you connected to that server with DeskMelt on this computer (macOS Keychain or Windows Credential Manager). `{ "env": "NAME" }` reads an environment variable and `{ "value": "…" }` takes the code from the file itself. The code never appears in messages or logs. On a Mac, the first time the helper reads a saved code, macOS may ask whether `security` may use it: answer at that Mac (through DeskMelt, a remote window offers **Open Entire Screen** for it) and choose **Always Allow**. If nobody answers within 10 seconds, the AI tool is told that the Mac is waiting for this dialog, and its next request picks up the answer.
- **Allowed windows**: every server needs `allow.apps` (bundle IDs such as `com.apple.TextEdit` for Mac servers, executable names such as `notepad.exe` for Windows servers) and/or `allow.titles` (regular expressions). Nothing else on that server can be seen or operated. `readOnly`, `allowDestructive` (closing windows, quitting apps and unlocking a Mac server's screen), `allowDisplays`, `allowDisplayInput` and `allowServerLogs` (the `server_logs` tool, which reads recent lines of the server's own log) are off unless you turn them on.
- **What the AI tool can do**: list servers, windows and apps; take screenshots; read a window's UI elements as text; click, drag, scroll, type and press keys; use menus; resize windows; wait for changes; read and write the clipboard; send files; and, when allowed, close windows, quit apps and unlock a Mac server's screen. Reading never brings a window to the front, and password fields are not read.
- **Configuration location**: `~/Library/Application Support/DeskMelt/MCP/config.json` on a Mac, `%APPDATA%\DeskMelt\MCP\config.json` on Windows.
- **Full specification**: See [MCP_SPEC.md](MCP_SPEC.md) (Japanese) for the complete `config.json` schema, AI-tool setup JSON examples, and the full reference for all 30 MCP tools.


---

## Troubleshooting

### Cannot Connect

- **The server's dot stays gray, or the server is not listed**: Check that DeskMelt Server is running on the remote machine, and that Tailscale is running on both devices and signed in to the same tailnet. If you changed the server's port, choose **Add Server** and enter the host name and the port.
- **Cannot connect to a Windows server**: Open **Settings › Permissions › Windows Firewall…** on the server and check that `deskmelt-server.exe` is allowed to communicate.
- **The six-digit code or the pairing code is reported as wrong**: A six-digit code changes every minute and stops working after five wrong tries or five minutes. Open **Pair with Code…** on the server again and enter the new code. Do the same after you regenerate the pairing code.
- **Only devices of the same Tailscale user are accepted**: Use the same Tailscale account on both devices, or turn on **Settings › Security › Allow Other Tailscale Users** on the server.
- **The protocol or the version is reported as different**: Update DeskMelt and DeskMelt Server on all the devices you connect to the same [release](#download), and start them again.

### No Window or Picture

- **Windows of a Mac server do not appear**: On the server Mac, allow **Screen Recording** for DeskMelt Server, then restart DeskMelt Server. If it is allowed and still does not work, remove DeskMelt Server from the list in System Settings and add it again. This is needed, for example, after you replace an app you built yourself with a downloaded one.
- **The encoder fails on a Windows server**: A hardware H.264 encoder is required. Check its state in **Settings › About** on the server, and update the graphics driver if it is unavailable. See also [System Requirements](#system-requirements).
- **A Windows server shows no windows at all**: Check that a monitor is connected to the PC. To use it without one, see [Windows Server on a PC Without a Monitor](#windows-server-on-a-pc-without-a-monitor).
- **The picture is coarse or delayed**: Set **Settings › General › Video Quality** to **Low** on the client, or lower the maximum frame rate to 30 fps in **Settings › Video** on the server. If `tailscale ping <host name>` keeps answering `via DERP`, the devices cannot reach each other directly and go through a Tailscale relay server, which can be slower.
- **The statistics show a low frame rate**: This is normal while the picture does not change, because less video is sent.

### Allow Accessibility on macOS 27.3 or Later

macOS 27.3 moved the permission DeskMelt and DeskMelt Server need to **System & App Protection Override**. The **Accessibility** page now lists only assistive apps, so DeskMelt does not appear there. Permissions you granted before updating macOS stay in effect. macOS does not let an app add itself, so this has to be done by hand once for each app.

  1. Click **Allow…** in DeskMelt or DeskMelt Server. System Settings › Privacy & Security › **System & App Protection Override** opens.
  2. Click **+** and choose `DeskMelt` or `DeskMeltServer`.
  3. Choose **Override System Protections**, not the highlighted **Choose Apps**: DeskMelt has to reach every app.
  4. macOS lists what an app with this access is able to do. Click **OK** for every item, then **Allow System & App Protection Override**.
  5. Quit and reopen the app.

If the app is in the list but allowed for some apps only, click **ⓘ** next to it and turn on **Control Your Entire Mac and All Apps**.

### Keyboard or Mouse Does Not Work

On macOS 27.3 or later, **Accessibility** below means [**System & App Protection Override**](#allow-accessibility-on-macos-273-or-later).

- **No window of a Mac server can be controlled**: On the server Mac, allow **Accessibility** for DeskMelt Server.
- **Kana, Eisu or shortcuts do not arrive from the Mac client**: On your local Mac, allow **Accessibility** for DeskMelt.
- **Only some windows of a Windows server cannot be controlled**: Apps that run as administrator can be seen but not controlled, and a User Account Control prompt has to be answered at the PC, unless you set up [control of administrator windows](#control-administrator-windows-on-a-windows-pc).
- **The remote machine is locked**: A Mac can be unlocked from your device with **Unlock…**. Unlock a Windows PC at the PC itself.
- **Symbols come out as other characters** (all clients but the Mac): Choose the layout of your keyboard in **Settings › Keyboard › Keyboard Layout**.

### Installing and Starting

- **Windows blocks the installer, or the app cannot be installed on an iPad or iPhone**: See the notes in [Download](#download).
- **The app no longer opens on an iPad or iPhone**: A TestFlight version expires after up to 90 days. Install the newest version from TestFlight. An app signed with a free Apple Account expires after 7 days. Sign it again with your sideloading tool.
- **An app pinned to the Dock or the taskbar does not open**: Connect to its server, open the remote app, and pin it again.

### If the Problem Remains

Report it in [GitHub Issues](https://github.com/Nihondo/DeskMelt/issues/new/choose). The report form says where to find the logs. Include the DeskMelt version, the operating system of each device and the steps that lead to the problem. Do not include a pairing code or pictures of private windows.

---

## Code signing policy

The Windows apps are not signed yet. An application to the SignPath Foundation is being prepared. Once DeskMelt is accepted, the Windows apps and their installers will be signed under these terms: free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **What is signed**: only the programs and installers that GitHub Actions builds from the source code in this repository. Every release is approved by hand.
- **Committers and reviewers**: [Nihondo](https://github.com/Nihondo)
- **Approvers**: [Nihondo](https://github.com/Nihondo)

### Privacy

DeskMelt has no accounts, no advertising and no usage statistics of its own. The pictures, sound, input, clipboard and files of a session go only between your own devices, over your Tailscale network. The full text is in the [Privacy Policy](PRIVACY.md). Other connections are:

- **Updates** (Mac and Windows): the apps ask `products.desireforwealth.com` for a new version once a day. As with any web request, that site receives your IP address and the name and version of the app. An update you agree to install is downloaded from GitHub. To stop the daily check, turn off **Check for Updates Automatically** in **Settings… › Updates**.
- **TestFlight** (iPad and iPhone beta versions): Apple gives the developer the date you installed the app, how often you used it, crash reports and any feedback you send. If you were invited by email, your name and email address are shown too ([TestFlight and privacy](https://www.apple.com/legal/privacy/data/en/test-flight/)).
- **QR codes** (Android APK files from GitHub, up to version 0.9.1): the app reads pairing QR codes with Google ML Kit. The camera picture stays on the device, but ML Kit sends Google information about the device and app and how well it runs ([ML Kit terms and privacy](https://developers.google.com/ml-kit/terms)).
- **What stays on your device**: the names and addresses of the servers you added, their pairing codes (in the system's credential store) and your settings. **Forget** in **Settings… › Servers** deletes a server and its pairing code. The camera (iPad, iPhone and Android) is used only to read a pairing QR code.
- **Tailscale and GitHub** have their own policies: [Tailscale](https://tailscale.com/privacy-policy), [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).

---

## License

DeskMelt is open-source software licensed under the [MIT License](LICENSE). Third-party components and dependencies are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
