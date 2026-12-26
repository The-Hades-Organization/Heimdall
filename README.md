# Heimdall

[Português (Brasil)](README.pt-BR.md)

Android app to sync Terraria and Stardew Valley saves between two Android devices, without root.

**Status:** in development, with no release yet. The app finds and shows the saves on one phone, and lists and restores their backups. Nothing makes the first backup yet: that comes with sync, in v0.3. Restoring was checked on one device, with a Stardew Valley farm.

**Requires:** Android 11 or newer, for Wireless debugging.

## How it works

Today:

- **Save access:** recent Android versions hide `Android/data` from other apps. Heimdall reads it through [Shizuku](https://github.com/RikkaApps/Shizuku), which grants ADB-level access without root. The privileged process only touches the two games' folders and Heimdall's own backups. It accepts no paths, only the id of a listed backup.
- **Save details:** farm, character and world details come from inside the files. For game versions it does not know, Heimdall shows only the name and date, plus the size of Stardew Valley farms.
- **Restoring a backup:** the game must be closed. The current version becomes a backup before it is replaced, and an interrupted restore is finished or undone the next time the app reads the saves. Heimdall keeps 10 backups per save, in the app's own folder: uninstalling the app deletes them.

Planned:

- **Transfer:** directly between the devices over Wi-Fi, paired by QR code, with no server.
- **Safety:** the same backup and closed-game rules for saves that arrive from the other device.
- **Conflicts:** when a save changed on both devices, Heimdall asks which one to keep. It does not merge saves.

## Save locations

| Game | Folder in `Android/data` | What to sync | Checked on a device |
|---|---|---|---|
| Terraria | `com.and.games505.TerrariaPaid/` | `Players/` (including the map folder of each character) and `Worlds/` | Reading and writing, over ADB |
| Stardew Valley | `com.chucklefish.stardewvalley/files/Saves/` | The folder of each farm | Reading and writing, over ADB |

Supported save versions: Terraria 1.4.0.1 to 1.4.6.2 and Stardew Valley 1.6. Only Terraria 1.4.6.2 and Stardew Valley 1.6.15 were checked with real saves.

## Code

| Path | Contents |
|---|---|
| `crates/heimdall-core` | Finds and reads the saves; keeps and restores the backups |
| `crates/heimdall-types` | Types shared by the core, the Kotlin layer and the interface |
| `crates/heimdall-privileged` | JNI library loaded by the Shizuku service |
| `crates/heimdall-bridge` | Tauri plugin and the Kotlin layer |
| `src-tauri` | Tauri app |
| `frontend` | Leptos interface |

The `apk` workflow builds a test APK. To see the screens in a browser with sample data, run `trunk serve --features samples` in `frontend/`.

## Device script

`scripts/saves-adb.sh` needs `adb` and a device with USB debugging enabled.

```sh
scripts/saves-adb.sh recon [serial]   # device, games and save folders; read-only
scripts/saves-adb.sh monitor          # one line per connection or disconnection
```

## License

[MIT](LICENSE)
