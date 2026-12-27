//! Kotlin only compiles in the `apk` workflow; these tests catch a name changed
//! on one side before that. They live here so they run without Tauri.

use std::collections::BTreeSet;

use heimdall_types::{
    Action, Backups, Catalog, CopyGlance, Game, Glance, GlanceGame, GlanceSave, GlanceSide,
    GlanceTone, Parcel, Reply, RestoreFailure, Restored, SaveKind, Shortcuts, Snapshot, Status,
    WidgetKind,
};

const MANIFEST: &str = include_str!("../../heimdall-bridge/android/src/main/AndroidManifest.xml");
const STYLE: &str = include_str!("../../../frontend/style.css");

macro_rules! kotlin {
    ($file:literal) => {
        include_str!(concat!(
            "../../heimdall-bridge/android/src/main/java/dev/hades/heimdall/bridge/",
            $file
        ))
    };
}

const PLUGIN: &str = kotlin!("BridgePlugin.kt");
const SHARED_FOLDERS: &str = kotlin!("PrivilegedSide.kt");
const WORKFLOW: &str = include_str!("../../../.github/workflows/apk.yml");
const ADB: &str = include_str!("../../heimdall-engine/src/android.rs");
const APP: &str = include_str!("../../heimdall-engine/src/commands.rs");
const ENGINE: &str = include_str!("../../heimdall-engine/src/lib.rs");
const PHONE: &str = include_str!("../../heimdall-engine/src/phone.rs");
const CONNECTION: &str = include_str!("../../heimdall-engine/src/connection.rs");
const SHORTCUTS: &str = include_str!("../../heimdall-engine/src/shortcuts.rs");
const CAPABILITY: &str = include_str!("../../../src-tauri/capabilities/main.json");
const APP_CONFIG: &str = include_str!("../../../src-tauri/tauri.conf.json");
const BACKUP: &str = include_str!("../../heimdall-core/src/backup.rs");
const TRANSFER: &str = include_str!("../../heimdall-core/src/transfer.rs");
const JOB: &str = kotlin!("Background.kt");
const LIBRARY: &str = kotlin!("Library.kt");
const WORK_AHEAD: &str = include_str!("../../heimdall-engine/src/background.rs");
const APP_PACKAGE: &str = include_str!("../../../src-tauri/Cargo.toml");
const SCAN: &str = kotlin!("ScanActivity.kt");
const GLANCE: &str = kotlin!("Glance.kt");
const WIDGETS: &str = kotlin!("Widgets.kt");
const SCENE: &str = kotlin!("Scene.kt");
const OUTLOOK: &str = include_str!("../../heimdall-view/src/outlook.rs");
const SENTENCES: &str = include_str!("../../heimdall-engine/src/sentences.rs");
const GAMES: &str = kotlin!("InstalledGames.kt");
const COLORS: &str = kotlin!("SystemColors.kt");

#[test]
fn every_command_exists_in_the_plugin() {
    let actions = [
        Action::OpenAboutPhone,
        Action::OpenWirelessDebugging,
        Action::OpenGameInfo(Game::Terraria),
    ];
    let commands = actions.map(Action::command);
    let others = [
        "status",
        "privilegedProgram",
        "findAdb",
        "turnOnWirelessDebugging",
        "awaitPairingCode",
        "endPairing",
        "colors",
        "createBoxes",
        "scan",
        "phone",
        "allowLocalNetwork",
        "announce",
        "find",
        "stopNetwork",
        "keepScreenOn",
        "showGlance",
        "showCopy",
        "endCopy",
        "shortcuts",
        "addTile",
        "addWidget",
        "takeShortcut",
        "worksAhead",
        "setWorksAhead",
        "allowNotifications",
    ];
    for command in commands.iter().chain(&others) {
        let signature = format!("@Command\n    fun {command}(invoke: Invoke)");
        assert!(PLUGIN.contains(&signature), "missing {command}");
        let listed = format!("`{command}`");
        assert!(ENGINE.contains(&listed), "not in the contract: {command}");
    }
    let app = [APP, PHONE, CONNECTION, SHORTCUTS, ADB].concat();
    for command in others {
        assert!(app.contains(&format!("\"{command}\"")), "unused {command}");
    }
}

#[test]
fn callbacks_named_by_text_exist() {
    for (annotation, name) in [
        ("PermissionCallback", "onCameraAnswer"),
        ("PermissionCallback", "onLocalNetworkAnswer"),
        ("PermissionCallback", "onNotificationsAnswer"),
        ("PermissionCallback", "onPairingAnswer"),
        ("ActivityCallback", "onScanned"),
    ] {
        assert!(PLUGIN.contains(&format!(", \"{name}\")")), "unused {name}");
        assert!(PLUGIN.contains(&format!("@{annotation}\n    fun {name}(invoke: Invoke")));
    }
}

#[test]
fn access_arguments_have_one_name_on_both_sides() {
    for (rust, kotlin) in [
        (
            r#"json!({ "problem": problem })"#,
            r#"invoke.getArgs().textOrNull("problem")"#,
        ),
        (
            r#"json!({ "paired": is_paired })"#,
            r#"getBoolean("paired")"#,
        ),
    ] {
        assert!(ADB.contains(rust), "Rust lacks {rust}");
        assert!(PLUGIN.contains(kotlin), "Kotlin lacks {kotlin}");
    }
    for field in ["path", "port", "on", "code"] {
        assert!(PLUGIN.contains(&format!(".put(\"{field}\", ")), "{field}");
    }
}

#[test]
fn kotlin_fills_the_status_except_the_access() {
    for field in fields(Status::default()) {
        let sent = PLUGIN.contains(&format!(".put(\"{field}\", "));
        assert_eq!(sent, field != "access", "{field}");
    }
}

#[test]
fn the_program_has_one_name_in_the_build_and_in_the_app() {
    let name = "libheimdall_privileged.so";
    assert!(SHARED_FOLDERS.contains(&format!("const val PROGRAM = \"{name}\"")));
    assert!(WORKFLOW.contains(&format!("jniLibs/arm64-v8a/{name}")));
}

#[test]
fn sync_arguments_have_one_name_on_both_sides() {
    for (rust, kotlin) in [
        (
            r#""id": id, "port": port"#,
            r#"args.getString("id"), args.getInt("port")"#,
        ),
        (
            r#"json!({ "id": id })"#,
            r#"network.find(invoke.getArgs().getString("id"))"#,
        ),
        (r#"json!({ "on": on })"#, r#"getBoolean("on")"#),
    ] {
        assert!(PHONE.contains(rust), "Rust lacks {rust}");
        assert!(PLUGIN.contains(kotlin), "Kotlin lacks {kotlin}");
    }
    for field in ["text", "name", "addresses"] {
        assert!(PLUGIN.contains(&format!(".put(\"{field}\", ")), "{field}");
    }
}

/// Names of the fields in the JSON of `value`.
fn fields(value: impl serde::Serialize) -> Vec<String> {
    let json = serde_json::to_value(value).unwrap();
    json.as_object().unwrap().keys().cloned().collect()
}

#[test]
fn kotlin_reads_every_field_of_what_it_shows() {
    let shown = fields(Glance::default())
        .into_iter()
        .chain(fields(CopyGlance::default()));
    for field in shown {
        assert!(GLANCE.contains(&format!("(\"{field}\")")), "{field}");
    }
    for tone in [
        GlanceTone::Action,
        GlanceTone::Attention,
        GlanceTone::Failure,
    ] {
        let name = serde_json::to_string(&tone).unwrap();
        assert!(GLANCE.contains(&format!("{name} -> ")), "{name}");
    }
}

#[test]
fn kotlin_reads_the_list_of_saves() {
    let save = GlanceSave {
        id: "a".into(),
        name: "b".into(),
        kind: SaveKind::Farm,
        side: GlanceSide::Same,
        here: None,
        there: None,
    };
    let game = GlanceGame {
        game: Game::Stardew,
        name: "c".into(),
        package: "d".into(),
        saves: vec![],
    };
    // The kind of a save is not shown.
    for field in fields(save).iter().chain(&fields(game)) {
        let is_read = GLANCE.contains(&format!("(\"{field}\")"));
        assert_eq!(is_read, field != "kind", "{field}");
    }
    for side in [
        GlanceSide::Same,
        GlanceSide::Here,
        GlanceSide::There,
        GlanceSide::Question,
    ] {
        let name = serde_json::to_string(&side).unwrap();
        assert!(GLANCE.contains(&format!("{name} -> ")), "{name}");
    }
}

/// Kotlin adds the time to one sentence and takes the direction of a copy from another.
#[test]
fn kotlin_knows_the_sentences_it_depends_on() {
    assert!(OUTLOOK.contains("const ALL_SAME: &str = \"Tudo igual\";"));
    assert!(SCENE.contains("const val ALL_SAME = \"Tudo igual\""));
    for (name, verb) in [("SENDING", "Enviando"), ("RECEIVING", "Recebendo")] {
        assert!(
            SENTENCES.contains(&format!("\"{verb} {{name}}\"")),
            "{verb}"
        );
        assert!(GLANCE.contains(&format!("const val {name} = \"{verb}\"")));
    }
}

#[test]
fn every_kind_of_widget_has_its_provider() {
    for (kind, provider) in [
        (WidgetKind::Adaptive, "SyncWidget"),
        (WidgetKind::Sync, "SyncButtonWidget"),
        (WidgetKind::Game, "GameWidget"),
        (WidgetKind::Games, "GamesWidget"),
        (WidgetKind::Saves, "SavesWidget"),
        (WidgetKind::Save, "SaveWidget"),
    ] {
        let id = serde_json::to_string(&kind).unwrap();
        assert!(WIDGETS.contains(&format!("({id}, {provider}())")), "{id}");
        assert!(MANIFEST.contains(&format!("android:name=\".{provider}\"")));
    }
    assert!(PLUGIN.contains(r#"getString("kind")"#));
}

#[test]
fn shortcut_arguments_have_one_name_on_both_sides() {
    for (rust, kotlin) in [
        (r#""copy": copy,"#, r#"getJSONObject("copy")"#),
        (r#""shown": shown,"#, r#"getJSONObject("shown")"#),
        (r#""kept": kept,"#, r#"optJSONObject("kept")"#),
        (r#""reached": reached }"#, r#"getJSONArray("reached")"#),
        (
            r#"json!({ "glance": glance })"#,
            r#"getJSONObject("glance")"#,
        ),
        (
            r#"json!({ "glance": result })"#,
            r#"optJSONObject("glance")"#,
        ),
        ("added: bool", r#".put("added", "#),
        ("asked: bool", r#".put("asked", "#),
        ("pressed: bool", r#".put("pressed", "#),
    ] {
        assert!(SHORTCUTS.contains(rust), "Rust lacks {rust}");
        assert!(PLUGIN.contains(kotlin), "Kotlin lacks {kotlin}");
    }
    for field in fields(Shortcuts::default()) {
        assert!(PLUGIN.contains(&format!(".put(\"{field}\", ")), "{field}");
    }
}

#[test]
fn what_shows_outside_the_app_is_declared() {
    for permission in [
        "POST_NOTIFICATIONS",
        "WAKE_LOCK",
        "RECEIVE_BOOT_COMPLETED",
        "FOREGROUND_SERVICE",
        "FOREGROUND_SERVICE_CONNECTED_DEVICE",
    ] {
        let line = format!("<uses-permission android:name=\"android.permission.{permission}\" />");
        assert!(MANIFEST.contains(&line), "missing {permission}");
    }
    for component in [
        "ShortcutActivity",
        "CopyService",
        "PairingService",
        "SyncTile",
        "AheadJob",
        "ChoiceActivity",
        "SyncWidget",
        "SyncButtonWidget",
        "GameWidget",
        "GamesWidget",
        "SavesWidget",
        "SaveWidget",
    ] {
        let line = format!("android:name=\".{component}\"");
        assert!(MANIFEST.contains(&line), "missing {component}");
    }
}

#[test]
fn parcels_live_in_folders_the_app_creates() {
    let config: serde_json::Value = serde_json::from_str(APP_CONFIG).unwrap();
    let id = config["identifier"].as_str().unwrap();
    for (constant, name) in [("OUTBOX", "outbox"), ("INBOX", "inbox"), ("AHEAD", "ahead")] {
        let folder =
            format!("const {constant}: &str = \"/sdcard/Android/data/{id}/files/{name}\";");
        assert!(TRANSFER.contains(&folder), "missing {folder}");
    }
    assert!(SHARED_FOLDERS.contains(r#"listOf("outbox", "inbox", "ahead")"#));
}

/// A wrong name here is only noticed by a phone, with the app closed.
#[test]
fn the_job_finds_the_library_and_its_functions() {
    let library = "heimdall_app_lib";
    assert!(APP_PACKAGE.contains(&format!("name = \"{library}\"")));
    assert!(JOB.contains("System.loadLibrary(LIBRARY)"));
    assert!(LIBRARY.contains(&format!("const val LIBRARY = \"{library}\"")));
    for function in ["isWorthwhile", "prepare", "stop"] {
        assert!(JOB.contains(&format!("external fun {function}(")));
        let native = format!("fn Java_dev_hades_heimdall_bridge_Native_{function}(");
        assert!(WORK_AHEAD.contains(&native), "missing {native}");
    }
    for field in ["folder", "program", "port", "name", "sends"] {
        assert!(JOB.contains(&format!(".put(\"{field}\", ")), "{field}");
        assert!(WORK_AHEAD.contains(&format!("    {field}: ")), "{field}");
    }
}

#[test]
fn the_camera_and_the_network_are_declared() {
    for permission in [
        "INTERNET",
        "ACCESS_NETWORK_STATE",
        "CHANGE_WIFI_MULTICAST_STATE",
        "ACCESS_LOCAL_NETWORK",
        "CAMERA",
    ] {
        let line = format!("<uses-permission android:name=\"android.permission.{permission}\" />");
        assert!(MANIFEST.contains(&line), "missing {permission}");
    }
    assert!(MANIFEST.contains("android:name=\"android.permission.WRITE_SECURE_SETTINGS\""));
    assert!(MANIFEST.contains("android:name=\".ScanActivity\""));
    assert!(SCAN.contains("class ScanActivity : AppCompatActivity()"));
}

#[test]
fn the_window_may_only_listen_to_events() {
    let capability: serde_json::Value = serde_json::from_str(CAPABILITY).unwrap();
    let allowed = serde_json::json!(["core:event:allow-listen", "core:event:allow-unlisten"]);
    assert_eq!(capability["permissions"], allowed);
}

#[test]
fn backups_outlive_the_app() {
    let config: serde_json::Value = serde_json::from_str(APP_CONFIG).unwrap();
    let id = config["identifier"].as_str().unwrap();
    assert!(BACKUP.contains("pub const STORE: &str = \"/sdcard/Documents/Heimdall/backups\";"));
    let old = format!("const OLD_STORE: &str = \"/sdcard/Android/data/{id}/files/backups\";");
    assert!(BACKUP.contains(&old), "missing {old}");
    // `/sdcard` is `/storage/emulated/0` for the program.
    assert!(
        SHARED_FOLDERS
            .contains("\"/storage/emulated/0/Android/data/${context.packageName}/files\"")
    );
}

#[test]
fn every_game_is_visible_and_queried() {
    // Another crate may turn on the one that only tests have.
    let real = Game::ALL.into_iter().filter(|game| game.id() != "invented");
    for game in real {
        let package = game.package();
        assert!(MANIFEST.contains(&format!("<package android:name=\"{package}\" />")));
        let name = serde_json::to_string(&game).unwrap();
        assert!(GAMES.contains(&format!("{name} to \"{package}\"")));
    }
}

/// Role names used by the CSS for one theme.
fn css_roles(theme: &str) -> BTreeSet<&'static str> {
    STYLE
        .split(&format!("var(--{theme}-"))
        .skip(1)
        .filter_map(|rest| rest.split(',').next())
        .collect()
}

/// Role names declared in a piece of `SystemColors.kt`.
fn kotlin_roles(source: &'static str) -> BTreeSet<&'static str> {
    ["Role(", "Neutral(", "Fixed("]
        .into_iter()
        .flat_map(|kind| source.split(kind).skip(1))
        .filter_map(|rest| rest.trim_start().strip_prefix('"')?.split('"').next())
        .collect()
}

#[test]
fn android_sends_exactly_the_colors_the_interface_uses() {
    let (android_14, android_12) = COLORS
        .split_once("private fun paletteThemes")
        .expect("the palette fallback exists");
    // Both paths add the inverse roles, which are declared once.
    let (_, inverse) = android_12
        .split_once("private val INVERSE")
        .and_then(|(_, rest)| Some(("", rest.split_once("\n        )")?.0)))
        .expect("the inverse roles exist");
    assert_eq!(COLORS.matches(") + INVERSE").count(), 2);

    let mut system = kotlin_roles(android_14);
    system.extend(kotlin_roles(inverse));
    let used = css_roles("light");
    assert!(!used.is_empty());
    assert_eq!(css_roles("dark"), used);
    assert_eq!(system, used);
    assert_eq!(kotlin_roles(android_12), used);
}

#[test]
fn reply_from_the_privileged_process_has_a_fixed_shape() {
    let good: Reply<Snapshot> = serde_json::from_str(r#"{"ok":{"takenAt":7,"games":[]}}"#).unwrap();
    assert!(matches!(good, Reply::Ok(snapshot) if snapshot.taken_at == 7));
    let bad: Reply<Snapshot> = serde_json::from_str(r#"{"error":"reason"}"#).unwrap();
    assert_eq!(bad, Reply::Error("reason".into()));

    let backups: Reply<Backups> = serde_json::from_str(r#"{"ok":{"backups":[]}}"#).unwrap();
    assert_eq!(backups, Reply::Ok(Backups::default()));
    let restored: Reply<Restored> = serde_json::from_str(r#"{"ok":{"replaced":null}}"#).unwrap();
    assert_eq!(restored, Reply::Ok(Restored::default()));

    let catalog: Reply<Catalog> =
        serde_json::from_str(r#"{"ok":{"versions":[],"complete":["terraria"]}}"#).unwrap();
    assert!(matches!(catalog, Reply::Ok(it) if it.complete == [Game::Terraria]));
    let parcel: Reply<Parcel> =
        serde_json::from_str(r#"{"ok":{"id":"a","fingerprint":"b","size":1}}"#).unwrap();
    assert!(matches!(parcel, Reply::Ok(it) if it.id == "a" && it.size == 1));
}

#[test]
fn an_uncertain_restore_has_one_shape_everywhere() {
    let unsure: Reply<Restored> = serde_json::from_str(r#"{"unsure":"reason"}"#).unwrap();
    assert_eq!(unsure, Reply::Unsure("reason".into()));
    for (failure, json) in [
        (
            RestoreFailure::Unchanged("reason".into()),
            r#"{"unchanged":"reason"}"#,
        ),
        (
            RestoreFailure::Unsure("reason".into()),
            r#"{"unsure":"reason"}"#,
        ),
        (
            RestoreFailure::GameOpen {
                game: Game::Terraria,
                reason: "reason".into(),
            },
            r#"{"gameOpen":{"game":"terraria","reason":"reason"}}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&failure).unwrap(), json);
    }
}

#[test]
fn a_list_saved_by_an_older_version_still_opens() {
    let json = r#"{"games":[{"game":"terraria","folder":"read","saves":[]}]}"#;
    let snapshot: Snapshot = serde_json::from_str(json).unwrap();
    assert!(!snapshot.games[0].interrupted);
    assert!(snapshot.games[0].interrupted_saves.is_empty());
}

#[test]
fn kotlin_takes_the_game_by_its_name_and_not_by_its_package() {
    assert!(PLUGIN.contains(r#"packageOf(invoke.getArgs().getString("game"))"#));
    assert!(PLUGIN.contains("Settings.ACTION_APPLICATION_DETAILS_SETTINGS"));
}
