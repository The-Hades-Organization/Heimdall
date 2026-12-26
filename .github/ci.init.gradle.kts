// CI only. Tauri compiles the Rust code before calling Gradle and already puts
// the library in jniLibs; compiling it again doubled the build time. The test
// APK also skips the release lint.
allprojects {
    tasks.matching { it.name.startsWith("rustBuild") || it.name.startsWith("lintVital") }
        .configureEach { enabled = false }
}
