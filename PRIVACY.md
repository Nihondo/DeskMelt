# Privacy Policy

[日本語](PRIVACY_ja.md)

This policy covers the DeskMelt apps for Mac, Windows, iPad, iPhone and Android, and DeskMelt Server for Mac and Windows. DeskMelt is developed by [Nihondo](https://github.com/Nihondo).

Last updated: December 30, 2026

## In short

DeskMelt has no accounts, no advertising and no usage statistics of its own. The developer does not receive the contents of your sessions, the names of your computers or your pairing codes.

## What DeskMelt handles

DeskMelt shows the windows of your own computer on another device of yours. To do that, these go between the two devices:

- the pictures and sound of the windows, and the names of the windows and apps,
- your key presses, pointer movements and touches,
- the clipboard, notifications and files, when you use those features,
- the User Account Control prompts of a Windows PC and your answers to them, if you turned on control of administrator windows on that PC and allowed it on your device.

They go directly between your devices or through Tailscale's relay servers, over your own Tailscale network. Tailscale encrypts them from one device to the other. Neither the developer nor Tailscale can read them.

## What stays on your device

- The names and addresses of the servers you added, and your settings.
- Their pairing codes, in the system's credential store (Keychain, Android Keystore or Windows Credential Manager).
- Files you received and temporary copies of files and pictures you sent.
- Whether control of administrator windows is on (Windows PC). Turning it on asks for Windows Hello or your Windows password. Windows checks it; DeskMelt does not save it or send it anywhere.
- Logs for finding problems. DeskMelt does not send them. You decide whether to attach them to a report.

The camera (iPad, iPhone and Android) is used only to read a pairing QR code. Its picture is processed on the device and is not saved.

## Keeping and deleting data

Data stays on your devices until you delete it. **Forget** in **Settings… › Servers** deletes a server and its pairing code. On Android, uninstalling the app also deletes everything it kept in its own storage. On other systems, forget your servers before you uninstall the app, because the system can keep saved pairing codes.

The developer holds no session data, so there is none to request or delete.

## Other connections

- **Updates** (Mac and Windows): the apps ask `products.desireforwealth.com` for a new version once a day. As with any web request, that site receives your IP address and the name and version of the app. An update you agree to install is downloaded from GitHub. To stop the daily check, turn off **Check for Updates Automatically** in **Settings… › Updates**.
- **App stores**: when you install DeskMelt from a store, the store gives the developer information such as the number of installs, crash reports, ratings and reviews. With TestFlight, this also includes the date you installed the app, how often you used it and any feedback you send, and your name and email address if you were invited by email. See [TestFlight and privacy](https://www.apple.com/legal/privacy/data/en/test-flight/) and the [Google Privacy Policy](https://policies.google.com/privacy).
- **QR codes** (Android APK files from GitHub, up to version 0.9.1): these read pairing QR codes with Google ML Kit. The camera picture stays on the device, but ML Kit sends Google information about the device and app and how well it runs ([ML Kit terms and privacy](https://developers.google.com/ml-kit/terms)). Later builds do not use ML Kit.

[Tailscale](https://tailscale.com/privacy-policy) and [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) have their own policies.

## Children

DeskMelt is a tool for people who manage their own computers. It is not directed to children.

## Contact

For questions about this policy, open an issue in [GitHub Issues](https://github.com/Nihondo/DeskMelt/issues). Issues are public, so do not include personal information. To write privately, use the developer's email address on the app's store page.

## Changes

Changes are published on this page. Its [history](https://github.com/Nihondo/DeskMelt/commits/main/PRIVACY.md) shows every earlier version.
