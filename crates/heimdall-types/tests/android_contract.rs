//! Kotlin only compiles in the `apk` workflow; these tests catch a name changed
//! on one side before that. They live here so they run without Tauri.

use std::collections::BTreeSet;

use heimdall_types::{Action, Game, Reply, Snapshot};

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
    for command in commands.iter().chain(&["status", "readSaves", "colors"]) {
        let signature = format!("@Command\n    fun {command}(invoke: Invoke)");
        assert!(PLUGIN.contains(&signature), "missing {command}");
    }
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
}
