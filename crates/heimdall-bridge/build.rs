fn main() {
    // No commands of its own: the interface talks to the app, which talks to the bridge.
    tauri_plugin::Builder::new(&[])
        .android_path("android")
        .build();
}
