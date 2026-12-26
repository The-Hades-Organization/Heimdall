# Heimdall

[Português (Brasil)](README.pt-BR.md)

Android app to sync Terraria and Stardew Valley saves between two Android devices, without root.

**Status:** planning. There is no app to install yet.

## Planned design

- **Save access:** recent Android versions hide `Android/data` from other apps. Heimdall will reach it through [Shizuku](https://github.com/RikkaApps/Shizuku), which grants ADB-level access without root.
- **Transfer:** directly between the devices over Wi-Fi, paired by QR code, with no server.
- **Safety:** a backup before every overwrite, and the game closed during the copy.
- **Conflicts:** when a save changed on both devices, Heimdall asks which one to keep. It does not merge saves.

## Save locations

| Game | Folder in `Android/data` | What to sync | Checked on a device |
|---|---|---|---|
| Terraria | `com.and.games505.TerrariaPaid/` | `Players/` (including the map folder of each character) and `Worlds/` | Reading: yes. Writing: not yet |
| Stardew Valley | `com.chucklefish.stardewvalley/files/Saves/` | The folder of each farm | Not yet |

## Device script

`scripts/saves-adb.sh` needs `adb` and a device with USB debugging enabled.

```sh
scripts/saves-adb.sh recon [serial]   # device, games and save folders; read-only
scripts/saves-adb.sh monitor          # one line per connection or disconnection
```

## License

[MIT](LICENSE)
