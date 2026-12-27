import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.tasks.KotlinCompile

plugins {
    id("com.android.library") version "9.5.2"
    id("org.jetbrains.kotlin.android") version "2.2.10"
}

val app = "../../crates/heimdall-bridge/android/src/main"

android {
    namespace = "dev.hades.heimdall.bridge"
    compileSdk = 37

    defaultConfig {
        minSdk = 30
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }

    // The Kotlin layer of the app as it is. `app.tauri` here stands in for Tauri.
    sourceSets.getByName("main") {
        manifest.srcFile("$app/AndroidManifest.xml")
        res.srcDir("$app/res")
        java.srcDir("$app/java")
        jniLibs.srcDir("jniLibs")
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

tasks.withType<KotlinCompile>().configureEach {
    // The name of the library, which is another here.
    exclude { it.name == "Library.kt" && it.file.path.contains("heimdall-bridge") }
}

dependencies {
    // Those of the app.
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.camera:camera-camera2:1.5.3")
    implementation("androidx.camera:camera-lifecycle:1.5.3")
    implementation("androidx.camera:camera-view:1.5.3")
    implementation("com.google.zxing:core:3.5.4")
    // Sign-in to the Google Drive of the person.
    implementation("com.google.android.gms:play-services-auth:22.0.0")
}

// Native Shell takes files and resolves nothing, so it gets every library of the tree.
tasks.register<Sync>("libs") {
    into("libs")
    from(tasks.named("bundleReleaseAar"))
    from(configurations.named("releaseRuntimeClasspath"))
    // Two groups may publish a file of the same name.
    duplicatesStrategy = DuplicatesStrategy.FAIL
}
