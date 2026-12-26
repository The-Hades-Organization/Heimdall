// Só para a CI. O Tauri compila o Rust antes de chamar o Gradle e já deixa a
// biblioteca em jniLibs; repetir a compilação dobrava o tempo. O lint de
// release também fica fora do APK de teste.
allprojects {
    tasks.matching { it.name.startsWith("rustBuild") || it.name.startsWith("lintVital") }
        .configureEach { enabled = false }
}
