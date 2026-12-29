# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [3.1.0] - 2026-12-29

First public version. Earlier ones were private.

### Added

- Reads the saves of Terraria, Stardew Valley and TheoTown without root, through the Wireless debugging of the phone itself.
- Backups in `Documents/Heimdall`, 10 for each save. Restoring one first makes a backup of the version in place.
- Encrypted copy between two phones on the same network, paired by a QR code and with no server. When both sides changed, it asks which one to keep.
- Optional copy on Google Drive, in a folder that only Heimdall uses, and bringing it back to any of your phones.
- Optional work with the app closed, off by default: sending to Drive after playing, preparing copies, and leaving new versions on the other phone.
- Quick Settings tile and home screen widgets.

### Known limits

- Android 11 or newer, on 64-bit ARM phones. The app is only in Brazilian Portuguese.
- It needs Wi-Fi and Wireless debugging to reach the saves.
- For now, Google only accepts accounts registered as testers for the Google Drive part.
- Saves on Google Drive are not encrypted by Heimdall. Sending after playing leaves out saves over 32 MB.
- It does not merge saves, and cannot reach games that keep them in internal storage.
- Only Terraria 1.4.6.2 and Stardew Valley 1.6.15 were checked with real saves.

[3.1.0]: https://github.com/The-Hades-Organization/Heimdall/releases/tag/v3.1.0
