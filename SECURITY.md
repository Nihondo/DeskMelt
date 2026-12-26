# Security Policy

DeskMelt captures windows and types and clicks into them on another computer, so a security problem can matter. Thank you for reporting one carefully.

## Reporting a vulnerability

Please **do not open a public issue** for a security problem. Use GitHub's private report instead:

1. Open the [Security tab](https://github.com/Nihondo/DeskMelt/security) of this repository.
2. Choose **Report a vulnerability** and describe what you found, how to reproduce it, and which build (client and server platform and version) you used.

Do not put a real pairing code, a Tailscale auth key or a screenshot of someone else's windows in the report. I will answer as soon as I can, tell you whether I can reproduce the problem, and credit you in the fix unless you prefer not to be named.

## Supported versions

DeskMelt is an early release (0.9.1). Only the latest commit on `main` and the latest release get fixes.

## What is in scope

- Getting in without the pairing code, or from outside the tailnet / loopback addresses the server accepts (`RemoteAddressPolicy`, the Tailscale user check at `hello`).
- Reading or writing files outside the folders DeskMelt uses (file transfer, drag and drop, screenshots).
- Making the server run input, clipboard or file operations that the connected client was not allowed to.
- Leaking the pairing code, the Keychain / Credential Manager contents, or a window that was not shared.

Out of scope: problems that need physical access to an unlocked machine, a compromised tailnet admin account, or a user who already shares their pairing code.
