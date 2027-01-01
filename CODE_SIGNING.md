# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

Releases up to the approval by SignPath Foundation are unsigned, and their release notes say so.
Signed files show **SignPath Foundation** as the publisher.

## What is signed

Only files built from this repository by GitHub Actions ([build.yml](.github/workflows/build.yml)):
`reclip.exe`, `reclip-streamdeck.exe` (the Stream Deck plugin), `ReClip-Setup.exe` and the uninstaller inside it. Each release is approved by hand.

## Team

- Authors, reviewers and approvers: [@Spindeel-dev](https://github.com/Spindeel-dev)

Changes from anyone else are reviewed before they are merged. Everyone on the team uses two-factor sign-in for GitHub and SignPath.

## Privacy

Apart from looking for updates, this program will not transfer any information to other networked systems unless specifically requested
by the user or the person installing or operating it. ReClip gets updates from its GitHub page. This is on by default and can be turned off
in **Settings > General > Updates**. The Discord profile status is off until you turn it on;
ReClip then passes it to the Discord app on your PC. Clips go to a Discord channel only when you add the channel and press **Send**.
The FiveM connection is off until you turn it on; it listens only on your own PC. The same goes for Counter-Strike 2. See the [privacy policy](PRIVACY.md).

## Changes to your system

- The installer copies ReClip to `%LOCALAPPDATA%\Programs\ReClip` and adds a Start menu shortcut. It doesn't need administrator rights.
- ReClip starts with Windows only if you turn that on in **Settings > General**.
- Updates are downloaded to `%LOCALAPPDATA%\Reclip\update`, checked against the SHA-256 that GitHub lists for the release, and installed the same way as the first time.
- If you turn on Counter-Strike 2 in **Settings > Integrations**, ReClip adds `gamestate_integration_reclip.cfg` to the CS2 folder. Turning it off or uninstalling removes it.
- Settings are kept in `%APPDATA%\Reclip`, the replay buffer, thumbnails and log in `%LOCALAPPDATA%\Reclip`.

Uninstall in **Windows Settings > Apps > ReClip**. It removes the program and the startup entry, and asks about your settings. Clips stay.
If you added the Stream Deck plugin, remove it in the Stream Deck app.
Portable version: turn off **Start with Windows**, quit ReClip and delete `reclip.exe` and the two folders above.

## Report a problem

If a signed file does something this page doesn't describe, open an issue here.
