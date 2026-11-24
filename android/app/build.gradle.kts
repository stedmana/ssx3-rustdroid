// SSX 3 Rustdroid: the launcher (LauncherActivity) and the game
// (SsxActivity, a NativeActivity running libssx3_rustdroid.so in a `:game`
// process). Build the native library first: scripts/build-native.sh.

plugins {
    alias(libs.plugins.androidApplication)
}

android {
    namespace = "io.github.stedmana.ssx3rustdroid"
    compileSdk = 36
    buildToolsVersion = "36.0.0"
    // The NDK the native library is built with (scripts/build-native.sh).
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "io.github.stedmana.ssx3rustdroid"
        minSdk = 29
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk {
            // `-Pabis=arm64-v8a` packs one ABI (half the APK, for a slow adb link).
            val abis = (findProperty("abis") as String?)?.split(',')?.map { it.trim() }
            abiFilters += abis ?: listOf("arm64-v8a", "x86_64")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // Personal sideload only: release builds are signed with the
            // debug key (never publish an APK of this app).
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs {
            // Stored uncompressed and page-aligned: loaded straight from the APK.
            useLegacyPackaging = false
            // Keep the symbol table (about 7 MB): panics then log readable
            // backtraces. Debug info is not built (the `game` profile).
            keepDebugSymbols += "**/libssx3_rustdroid.so"
        }
    }

    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

// Fail early with a clear message when the native library is missing.
val checkNativeLibs = tasks.register("checkNativeLibs") {
    val dir = layout.projectDirectory.dir("src/main/jniLibs")
    doLast {
        val libs = dir.asFileTree.matching { include("*/libssx3_rustdroid.so") }.files
        if (libs.isEmpty()) {
            throw GradleException(
                "No libssx3_rustdroid.so in app/src/main/jniLibs: run scripts/build-native.sh first."
            )
        }
    }
}
tasks.named("preBuild") { dependsOn(checkNativeLibs) }
