fn main() {
    // Sem comandos próprios: a interface fala com o app, que fala com a ponte.
    tauri_plugin::Builder::new(&[])
        .android_path("android")
        .build();
}
