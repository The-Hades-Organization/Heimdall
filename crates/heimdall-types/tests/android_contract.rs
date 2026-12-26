//! Kotlin only compiles in the `apk` workflow; these tests catch a name changed
//! on one side before that. They live here so they run without Tauri.

use std::collections::BTreeSet;

use heimdall_types::{
    Action, Backups, Catalog, CopyGlance, Game, Glance, GlanceTone, Parcel, Reply, RestoreFailure,
    Restored, Shortcuts, Snapshot,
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
const ACCESS: &str = kotlin!("ShizukuAccess.kt");
const SERVICE: &str = kotlin!("PrivilegedService.kt");
const AIDL: &str = include_str!(
    "../../heimdall-bridge/android/src/main/aidl/dev/hades/heimdall/bridge/IPrivilegedService.aidl"
);
const JNI: &str = include_str!("../../heimdall-privileged/src/lib.rs");
const APP: &str = include_str!("../../../src-tauri/src/lib.rs");
const PHONE: &str = include_str!("../../../src-tauri/src/phone.rs");
const CONNECTION: &str = include_str!("../../../src-tauri/src/connection.rs");
const SHORTCUTS: &str = include_str!("../../../src-tauri/src/shortcuts.rs");
const CAPABILITY: &str = include_str!("../../../src-tauri/capabilities/main.json");
const APP_CONFIG: &str = include_str!("../../../src-tauri/tauri.conf.json");
const BACKUP: &str = include_str!("../../heimdall-core/src/backup.rs");
const TRANSFER: &str = include_str!("../../heimdall-core/src/transfer.rs");
const SCAN: &str = kotlin!("ScanActivity.kt");
const GLANCE: &str = kotlin!("Glance.kt");
const GAMES: &str = kotlin!("InstalledGames.kt");
const COLORS: &str = kotlin!("SystemColors.kt");

#[test]
fn every_command_exists_in_the_plugin() {
    let actions = [
        Action::InstallShizuku,
        Action::OpenAboutPhone,
        Action::OpenDeveloperOptions,
        Action::OpenShizuku,
        Action::RequestShizukuPermission,
    ];
    let commands = actions.map(Action::command);
    let others = [
        "status",
        "readSaves",
        "backups",
        "restore",
        "colors",
        "catalog",
        "stage",
        "install",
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
        "allowNotifications",
    ];
    for command in commands.iter().chain(&others) {
        let signature = format!("@Command\n    fun {command}(invoke: Invoke)");
        assert!(PLUGIN.contains(&signature), "missing {command}");
    }
    let app = [APP, PHONE, CONNECTION, SHORTCUTS].concat();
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
        ("ActivityCallback", "onScanned"),
    ] {
        assert!(PLUGIN.contains(&format!(", \"{name}\")")), "unused {name}");
        assert!(PLUGIN.contains(&format!("@{annotation}\n    fun {name}(invoke: Invoke")));
    }
}

/// `(AIDL signature, app call, JNI name)` of each privileged operation.
const PRIVILEGED: [(&str, &str, &str); 6] = [
    ("String readSaves() = 1;", "readSaves()", "read"),
    ("String backups() = 2;", "backups()", "backups"),
    (
        "String restore(String backupId) = 3;",
        "restore(backupId)",
        "restore",
    ),
    ("String catalog() = 4;", "catalog()", "catalog"),
    ("String stage(String saveId) = 5;", "stage(saveId)", "stage"),
    (
        "String install(String saveId, String parcelId, String expected) = 6;",
        "install(saveId, parcelId, expected)",
        "install",
    ),
];

#[test]
fn every_privileged_operation_reaches_the_core() {
    for (signature, call, native) in PRIVILEGED {
        assert!(AIDL.contains(signature), "AIDL lacks {signature}");
        assert!(ACCESS.contains(&format!("service.{call}")), "app: {call}");
        let method = call.split('(').next().unwrap();
        assert!(
            SERVICE.contains(&format!("override fun {method}(")),
            "service: {method}"
        );
        assert!(
            SERVICE.contains(&format!("    @JvmStatic\n    external fun {native}(")),
            "Kotlin side of JNI: {native}"
        );
        assert!(
            JNI.contains(&format!(
                "fn Java_dev_hades_heimdall_bridge_PrivilegedCore_{native}<"
            )),
            "Rust side of JNI: {native}"
        );
    }
    assert_eq!(AIDL.matches("    String ").count(), PRIVILEGED.len());
}

#[test]
fn restore_id_has_one_name_on_both_sides() {
    assert!(APP.contains(r#"json!({ "id": id })"#));
    assert!(PLUGIN.contains(r#"invoke.getArgs().getString("id")"#));
}

#[test]
fn sync_arguments_have_one_name_on_both_sides() {
    for (rust, kotlin) in [
        (
            r#""id": save_id"#,
            r#"val saveId = invoke.getArgs().getString("id")"#,
        ),
        (
            r#""saveId": save_id"#,
            r#"val saveId = args.getString("saveId")"#,
        ),
        (
            r#""id": parcel_id"#,
            r#"val parcelId = args.getString("id")"#,
        ),
        (r#""expected": expected"#, r#"args.getString("expected")"#),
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
fn shortcut_arguments_have_one_name_on_both_sides() {
    for (rust, kotlin) in [
        (r#"json!({ "copy": copy })"#, r#"getJSONObject("copy")"#),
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
        "FOREGROUND_SERVICE",
        "FOREGROUND_SERVICE_CONNECTED_DEVICE",
    ] {
        let line = format!("<uses-permission android:name=\"android.permission.{permission}\" />");
        assert!(MANIFEST.contains(&line), "missing {permission}");
    }
    for component in ["ShortcutActivity", "CopyService", "SyncTile", "SyncWidget"] {
        let line = format!("android:name=\".{component}\"");
        assert!(MANIFEST.contains(&line), "missing {component}");
    }
}

#[test]
fn an_interrupted_write_is_never_reported_as_not_started() {
    assert!(ACCESS.contains(r#"JSObject().put("unsure", "#));
    for operation in ["restore", "stage", "install"] {
        let guarded = format!("synchronized(writing) {{ text {{ PrivilegedCore.{operation}(");
        assert!(SERVICE.contains(&guarded), "{operation} can be cut short");
    }
    assert!(SERVICE.contains("synchronized(writing) { exitProcess(0) }"));
}

#[test]
fn parcels_live_in_folders_the_app_creates() {
    let config: serde_json::Value = serde_json::from_str(APP_CONFIG).unwrap();
    let id = config["identifier"].as_str().unwrap();
    for (constant, name) in [("OUTBOX", "outbox"), ("INBOX", "inbox")] {
        let folder =
            format!("const {constant}: &str = \"/sdcard/Android/data/{id}/files/{name}\";");
        assert!(TRANSFER.contains(&folder), "missing {folder}");
    }
    assert!(ACCESS.contains(r#"listOf("outbox", "inbox")"#));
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
fn backups_live_in_the_folder_the_app_creates() {
    let config: serde_json::Value = serde_json::from_str(APP_CONFIG).unwrap();
    let id = config["identifier"].as_str().unwrap();
    let store = format!("const STORE: &str = \"/sdcard/Android/data/{id}/files/backups\";");
    assert!(BACKUP.contains(&store), "missing {store}");
    // `/sdcard` is `/storage/emulated/0` for the privileged process.
    assert!(ACCESS.contains("context.getExternalFilesDir(null)"));
    assert!(ACCESS.contains("\"/storage/emulated/0/Android/data/${context.packageName}/files\""));
}

#[test]
fn every_game_is_visible_and_queried() {
    for game in Game::ALL {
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
    assert!(ACCESS.contains(r#"JSObject().put("unsure", "#));
    for (failure, json) in [
        (
            RestoreFailure::Unchanged("reason".into()),
            r#"{"unchanged":"reason"}"#,
        ),
        (
            RestoreFailure::Unsure("reason".into()),
            r#"{"unsure":"reason"}"#,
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
}
