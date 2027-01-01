# Heimdall

[Português (Brasil)](README.pt-BR.md) · [Website](https://heimdall-hades.vercel.app)

Android app that copies game saves from one phone to another and keeps backups of them, without root.

**Games today:** Terraria, Stardew Valley and TheoTown. More are planned: see [What comes next](#what-comes-next).

**Status:** version 3.1.0 is the first public release: [download it](https://github.com/The-Hades-Organization/Heimdall/releases/latest) and see [Install](#install). It was checked on real phones: reading and restoring saves of the three games, syncing between two phones, and sending to and bringing back from Google Drive.

**Requires:** Android 11 or newer, for Wireless debugging. The app is in Brazilian Portuguese.

If this tool is useful to you, consider leaving a ⭐: it helps other people find it.

## Install

You need a phone with Android 11 or newer, 64-bit (`arm64-v8a`), on a Wi-Fi network. To copy between two phones, install and prepare Heimdall on both.

**Before the first use, keep a copy of the saves that matter to you.** Heimdall makes a backup before it replaces a save, but a copy somewhere else does not depend on it. With a USB cable, a computer usually shows the folders listed in [Supported games](#supported-games).

1. On the phone, open the [Releases page](https://github.com/The-Hades-Organization/Heimdall/releases/latest) and download the file that ends in `.apk`.
2. Open the downloaded file. Android asks whether the browser may install apps: allow it and go back. You can take this permission away afterwards.
3. Android may warn that it does not know the app or its developer, because it does not come from the Play Store. Go on only if you got the file from the page above. On Samsung phones, Auto Blocker may refuse the installation until you turn it off.
4. Open each game once. Create a save if it has none: without it, there is nothing for Heimdall to show.
5. Open Heimdall. It shows three steps, done once on each phone:
   1. **"Ativar as Opções do desenvolvedor":** tap "Abrir Sobre o telefone" and tap the build number ("Número de compilação") 7 times. On some phones it is inside "Informações do software".
   2. **"Ligar a Depuração por Wi-Fi":** tap "Abrir a Depuração", turn Wireless debugging on and go back to Heimdall. If Android asks, allow it on this network.
   3. **"Parear com código":** tap "Parear" and allow the notifications. Tap "Abrir a Depuração" and choose to pair with a code. Leave the window with the 6 numbers open, pull the notifications down over it, tap "Digitar código" in the one from Heimdall and type the numbers. The window closes if you leave it.
6. When the phone is ready, tap "Ver os saves". To copy to another phone, tap "Parear com o outro celular" and read the QR code of one with the other.

**Update:** download the new APK and install it over the old one. Saves, backups and settings stay.

**Uninstall:** as any other app. Your saves stay in the games and the backups stay in `Documents/Heimdall`. If you use Wireless debugging for nothing else, turn it off too.

<details>
<summary>Check the file (optional)</summary>

On a computer, compare the SHA-256 of the APK with the one in `SHA256SUMS`, on the same page:

```sh
sha256sum -c SHA256SUMS                         # Linux
shasum -a 256 -c SHA256SUMS                     # macOS
Get-FileHash heimdall-*.apk -Algorithm SHA256   # Windows, in PowerShell
```

Every version is signed with the same certificate. `apksigner verify --print-certs`, from the Android SDK, has to show this SHA-256:

```
6977b1449acaed8f8fc2925326fd8d47bb05a30ce3957c5d52b6bb1154ba2ffd
```

</details>

## How it works

- **Save access:** recent Android versions hide `Android/data` from other apps. Heimdall pairs with the phone it runs on through Wireless debugging, as a computer would, and runs a small program of its own with ADB permissions. No other app is needed. After pairing, it turns Wireless debugging on by itself when it needs to; that requires Wi-Fi. The program only touches the folders of the supported games and Heimdall's own folders. It accepts no paths, only ids (of a save, a listed backup, a received save or a supported game) and fingerprints of versions. It can also close a supported game, when the person asks.
- **Save details:** farm, character, world and region details come from inside the files. For game versions it does not know, Heimdall shows only the name and date, plus the size of Stardew Valley farms and TheoTown regions.
- **Restoring a backup:** the game must be closed. The current version becomes a backup before it is replaced, and an interrupted replacement is finished or undone when the app reads the saves again. Heimdall keeps 10 backups per save in `Documents/Heimdall`, where they outlive the app. Other apps with access to all files can read them.
- **Transfer:** directly between the two phones over the local network, encrypted and with no server. Saves travel compressed, and a large one sends only what changed. If it does not arrive equal to the original, all of it is sent again, once. Phones are paired by a QR code that works once and for 5 minutes. The app must be open on both to start.
- **Safety:** the game must be closed on both phones. An arriving save is checked whole, and the version it replaces becomes a backup first.
- **Conflicts:** when a save changed on both phones, Heimdall asks which one to keep. It also asks when the version that changed has less progress, such as a restored backup. It does not merge saves. Deleting a save on one phone does not delete it on the other.
- **Google Drive (optional):** keeps a copy of the saves in the Google account of the person, to bring to another phone even when the first one is off. Heimdall uses a folder of its own there and has no access to the other files. The saves are not encrypted by Heimdall: whoever gets into the account can read them. At least the last 3 versions of each save from each phone stay. Disconnecting Heimdall in the settings of Drive deletes these copies. For now, Google only accepts the accounts registered as testers.
- **Sending to Drive after playing (off by default):** about once an hour, on unmetered Wi-Fi, with the battery not low and the game closed. Saves over 32 MB only go by hand. It leaves Wireless debugging on. Bringing a save always needs a tap.
- **Outside the app:** a Quick Settings tile and widgets show the last known state and open the app. Their button compares both phones and, when nothing needs an answer, copies. Once started, the copy goes on with the app in the background, with its progress in a notification.
- **With the app closed (off by default):** about once an hour, with Wi-Fi on and the battery not low, Heimdall copies, checks and compresses the saves that changed, so that sending them later is faster. It turns Wireless debugging on if needed and leaves it on, never replaces a save, and sends nothing unless one of the options for that is on. The copies stay on the phone, 128 MB at most, and one is only sent if the save is still the same.
- **Leaving versions on the other phone (off by default):** when a save changes and stays the same for a minute with the game closed, that work also leaves the new version on the other phone. This only works while Heimdall is open there, so what does not arrive waits in a queue and is tried again later. On the other phone the version waits in a private folder until the person uses or discards it.

## Supported games

| Game | Folder in `Android/data` | What is one save |
|---|---|---|
| Terraria | `com.and.games505.TerrariaPaid/` | A character of `Players/`, with its map folder, or a world of `Worlds/` |
| Stardew Valley | `com.chucklefish.stardewvalley/files/Saves/` | The folder of a farm |
| TheoTown | `info.flowersoft.theotown.theotown/files/regions/` | A region with its cities. Loose cities, settings and plugins are left out |

Reading and writing were checked on a phone for the three. Supported save versions: Terraria 1.4.0.1 to 1.4.6.2 and Stardew Valley 1.6. Only Terraria 1.4.6.2 and Stardew Valley 1.6.15 were checked with real saves.

## What comes next

Plans, with no dates and in no fixed order. A game is only added after its saves are read and written on a real phone.

**Games being studied**

| Game | What is still open |
|---|---|
| Minecraft | Only worlds kept in the "External" storage of the game could be reached; not checked yet |
| Spaceflight Simulator | Which folder a new installation uses |
| Mindustry | Whether the campaign opens without copying the settings file |
| Unciv | Whether the game accepts a replaced automatic save |
| PPSSPP | How to find the folder that the person chose |

**App**

- Google Drive open to any Google account.
- Deleting chosen versions from Google Drive.

**Out of reach:** games that keep their saves only in Android's internal storage, which cannot be read without root. Peace, Death! is one of them. Balatro probably is too, but that was not confirmed.

To suggest a game, [open an issue](https://github.com/The-Hades-Organization/Heimdall/issues/new/choose).

## Code

| Path | Contents |
|---|---|
| `crates/heimdall-core` | Finds and reads the saves; keeps and restores the backups; prepares and installs copied saves |
| `crates/heimdall-sync` | Pairing, comparison and copy between the phones |
| `crates/heimdall-types` | Types shared by the core, the Kotlin layer and the interface |
| `crates/heimdall-engine` | What the app does on the phone, whatever draws it |
| `crates/heimdall-view` | Texts and decisions of the screens, whatever draws them |
| `crates/heimdall-cloud` | What is kept on Google Drive: versions, history and cleanup |
| `crates/heimdall-drive` | The requests to Google Drive |
| `crates/heimdall-adb` | ADB client: pairs with the phone, connects and runs the program below |
| `crates/heimdall-privileged` | Program that reads and replaces the saves, run through ADB |
| `crates/heimdall-bridge` | The Kotlin layer, and the Tauri plugin of 1.x |
| `nsh` | The app since 2.0: the interface, in Rust, drawn by [Native Shell](https://nsh.dev) |
| `src-tauri`, `frontend` | Heimdall 1.x, with Tauri and Leptos. No longer developed, and to be removed |

The `nsh-apk` workflow builds the APK, and `nsh-screens` draws each screen with sample data. `[prototype]` in a commit message makes `nsh-apk` build an app with its own id and folders, to try beside the installed one. The `apk` workflow builds 1.x.

## Device script

`scripts/saves-adb.sh` needs `adb` and a device with USB debugging enabled.

```sh
scripts/saves-adb.sh recon [serial]   # device, games and save folders; read-only
scripts/saves-adb.sh monitor          # one line per connection or disconnection
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems as [SECURITY.md](SECURITY.md) says, never in a public issue.

## License

[MIT](LICENSE). The software of others inside the APK is in [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt).

Unofficial project, not affiliated with the companies behind the games.
