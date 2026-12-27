# Heimdall

[Português (Brasil)](README.pt-BR.md) · [Website](https://heimdall-hades.vercel.app)

Android app to sync Terraria, Stardew Valley and TheoTown saves between two Android devices, without root.

**Status:** in development, with no release yet. The app shows the saves, restores backups and syncs the saves with another phone. Restoring was checked on one device, with both games. Syncing was only tested with simulated phones.

**Requires:** Android 11 or newer, for Wireless debugging.

## How it works

- **Save access:** recent Android versions hide `Android/data` from other apps. Heimdall pairs with the phone it runs on through Wireless debugging, as a computer would, and runs a small program of its own with ADB permissions. No other app is needed. After pairing, it turns Wireless debugging on by itself when it needs to; that requires Wi-Fi. The program only touches the two games' folders and Heimdall's own folders. It accepts no paths, only the id of a save, of a listed backup or of a received save.
- **Save details:** farm, character and world details come from inside the files. For game versions it does not know, Heimdall shows only the name and date, plus the size of Stardew Valley farms.
- **Restoring a backup:** the game must be closed. The current version becomes a backup before it is replaced, and an interrupted replacement is finished or undone when the app reads the saves again. Heimdall keeps 10 backups per save in `Documents/Heimdall`, where they outlive the app. Other apps with access to all files can read them.
- **Transfer:** directly between the two phones over the local network, encrypted and with no server. Saves travel compressed, and a large one sends only what changed. If it does not arrive equal to the original, all of it is sent again, once. Phones are paired by a QR code that works once and for 5 minutes. The app must be open on both to start.
- **Safety:** the game must be closed on both phones. An arriving save is checked whole, and the version it replaces becomes a backup first.
- **Conflicts:** when a save changed on both phones, Heimdall asks which one to keep. It also asks when the version that changed has less progress, such as a restored backup. It does not merge saves. Deleting a save on one phone does not delete it on the other.
- **Outside the app:** a Quick Settings tile and a widget show the last known state and open the app. Their button compares both phones and, when nothing needs an answer, copies. Once started, the copy goes on with the app in the background, with its progress in a notification.
- **With the app closed (off by default):** about once an hour, with Wi-Fi on and the battery not low, Heimdall copies, checks and compresses the saves that changed, so that sending them later is faster. It turns Wireless debugging on if needed and leaves it on, never replaces a save, and by itself sends nothing. The copies stay on the phone, 128 MB at most, and one is only sent if the save is still the same.
- **Leaving versions on the other phone (off by default):** when a save changes and stays the same for a minute with the game closed, that work also leaves the new version on the other phone. This only works while Heimdall is open there, so what does not arrive waits in a queue and is tried again later. On the other phone the version waits in a private folder until the person uses or discards it.

## Save locations

| Game | Folder in `Android/data` | What to sync | Checked on a device |
|---|---|---|---|
| Terraria | `com.and.games505.TerrariaPaid/` | `Players/` (including the map folder of each character) and `Worlds/` | Reading and writing, over ADB |
| TheoTown | `info.flowersoft.theotown.theotown/` | `files/regions/`, one save per region (without loose cities, settings or plugins) | Only reading, over ADB |
| Stardew Valley | `com.chucklefish.stardewvalley/files/Saves/` | The folder of each farm | Reading and writing, over ADB |

Supported save versions: Terraria 1.4.0.1 to 1.4.6.2 and Stardew Valley 1.6. Only Terraria 1.4.6.2 and Stardew Valley 1.6.15 were checked with real saves.

## Code

| Path | Contents |
|---|---|
| `crates/heimdall-core` | Finds and reads the saves; keeps and restores the backups; prepares and installs copied saves |
| `crates/heimdall-sync` | Pairing, comparison and copy between the phones |
| `crates/heimdall-types` | Types shared by the core, the Kotlin layer and the interface |
| `crates/heimdall-engine` | What the app does on the phone, whatever draws it |
| `crates/heimdall-view` | Texts and decisions of the screens, whatever draws them |
| `crates/heimdall-adb` | ADB client: pairs with the phone, connects and runs the program below |
| `crates/heimdall-privileged` | Program that reads and replaces the saves, run through ADB |
| `crates/heimdall-bridge` | The Kotlin layer, and the Tauri plugin of 1.x |
| `nsh` | Heimdall 2: the interface, in Rust, drawn by [Native Shell](https://nsh.dev) |
| `src-tauri`, `frontend` | Heimdall 1.x, with Tauri and Leptos. Kept until 2.0 is checked on a device |

The `nsh-apk` workflow builds the APK of Heimdall 2, and `nsh-screens` draws each screen with sample data. `[prototype]` in a commit message makes `nsh-apk` build an app with its own id and folders, to try beside the installed one. The `apk` workflow builds 1.x.

## Device script

`scripts/saves-adb.sh` needs `adb` and a device with USB debugging enabled.

```sh
scripts/saves-adb.sh recon [serial]   # device, games and save folders; read-only
scripts/saves-adb.sh monitor          # one line per connection or disconnection
```

## License

[MIT](LICENSE)
