// SSX 3 Rustdroid: the launcher (LauncherActivity) and the game
// (SsxActivity, a NativeActivity running libssx3_rustdroid.so in a `:game`
// process). Build the native library first: scripts/build-native.sh, or the
// whole thing with scripts/build-apk.sh.
//
// Properties (-P...):
//   abis=arm64-v8a[,x86_64]  ABIs to pack (default both).
//   ssx3.signing=FILE        release signing properties (default
//                            ~/.ssx3-rustdroid/signing.properties, or
//                            $SSX3_SIGNING_PROPERTIES); scripts/build-apk.sh
//                            creates it with a personal key on first run.
//   ssx3.noNative=true       build without the native library (CI only: the
//                            APK cannot run).

import java.util.Properties

plugins {
    alias(libs.plugins.androidApplication)
}

// The version number is set in one place: `version` under [workspace.package]
// in the top Cargo.toml. A build of the commit tagged v<version> is named just
// that; any other commit gets <version>-g<commit>. versionCode = number of
// commits (1 outside a git checkout). Releasing: docs/releasing.md.
fun git(vararg args: String): String? = try {
    providers.exec {
        commandLine("git", *args)
        workingDir = rootDir
        isIgnoreExitValue = true
    }.standardOutput.asText.get().trim().ifEmpty { null }
} catch (e: Exception) {
    null
}

val gitCommits = git("rev-list", "--count", "HEAD")?.toIntOrNull()
val baseVersion = rootDir.resolve("../Cargo.toml").readLines()
    .dropWhile { it.trim() != "[workspace.package]" }
    .firstNotNullOfOrNull { Regex("""^version\s*=\s*"([^"]+)"""").find(it)?.groupValues?.get(1) }
    ?: error("no [workspace.package] version in Cargo.toml")
val gitCommit = git("rev-parse", "--short", "HEAD")
val tagged = git("tag", "--points-at", "HEAD")?.lines()?.contains("v$baseVersion") == true
val appVersionName = if (gitCommit == null || tagged) baseVersion else "$baseVersion-g$gitCommit"

// Release signing: a key of your own. The file holds storeFile (relative to the file),
// storePassword, keyAlias and keyPassword.
val signingFile: File = ((findProperty("ssx3.signing") as String?)
    ?: System.getenv("SSX3_SIGNING_PROPERTIES")
    ?: "${System.getProperty("user.home")}/.ssx3-rustdroid/signing.properties").let { file(it) }
val signingProps: Properties? = signingFile.takeIf { it.isFile }?.let { f ->
    Properties().apply { f.inputStream().use { load(it) } }
}

android {
    namespace = "io.github.stedmana.ssx3rustdroid"
    compileSdk = 36
    buildToolsVersion = "36.0.0"
    // The NDK the native library is built with (scripts/build-native.sh;
    // scripts/build-apk.sh reads this line). AGP uses it to strip the
    // release library.
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "io.github.stedmana.ssx3rustdroid"
        minSdk = 29
        targetSdk = 36
        versionCode = gitCommits ?: 1
        versionName = appVersionName
        ndk {
            // `-Pabis=arm64-v8a` packs one ABI (half the APK, for a slow adb link).
            val abis = (findProperty("abis") as String?)?.split(',')?.map { it.trim() }
            abiFilters += abis ?: listOf("arm64-v8a", "x86_64")
        }
    }

    signingConfigs {
        if (signingProps != null) {
            create("personal") {
                storeFile = signingFile.parentFile.resolve(signingProps.getProperty("storeFile"))
                storePassword = signingProps.getProperty("storePassword")
                keyAlias = signingProps.getProperty("keyAlias")
                keyPassword = signingProps.getProperty("keyPassword")
            }
        }
    }

    // Your own launcher icon, made by scripts/build-apk.sh from
    // ~/.ssx3-rustdroid/icon.png (never committed).
    val personalRes = file("personal-res")
    if (personalRes.isDirectory) {
        sourceSets.getByName("debug").res.srcDir(personalRes)
        sourceSets.getByName("release").res.srcDir(personalRes)
    }

    buildTypes {
        release {

            // R8 would gain little: the app is a few small Activities; the
            // weight is the native library.
            isMinifyEnabled = false
            isShrinkResources = false
            // Without a personal key the debug key signs it, as before.
            signingConfig = if (signingProps != null) {
                signingConfigs.getByName("personal")
            } else {
                logger.warn("ssx3: no $signingFile: the release APK is signed with the debug key")
                signingConfigs.getByName("debug")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs {
            // Stored uncompressed and 16 KB page-aligned: loaded straight
            // from the APK.
            useLegacyPackaging = false
        }
    }

    lint {
        // SsxActivity.onBackPressed is only the path before Android 13; from
        // 13 on an OnBackInvokedCallback handles Back (predictive back).
        disable += "GestureBackNavigation"
        // SDK and AGP bumps are deliberate, not lint's call.
        disable += listOf("OldTargetApi", "GradleDependency", "AndroidGradlePluginVersion")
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

androidComponents {
    onVariants(selector().withBuildType("debug")) { variant ->
        // Debug builds keep the library's symbol table (about 7 MB; no debug
        // info is built, see the `game` profile), so panics log readable
        // backtraces. Release builds are stripped: scripts/build-apk.sh keeps
        // the unstripped library next to the APK for ndk-stack.
        variant.packaging.jniLibs.keepDebugSymbols.add("**/libssx3_rustdroid.so")
    }
}

// Fail early with a clear message when the native library is missing.
val noNative = (findProperty("ssx3.noNative") as String?) == "true"
val checkNativeLibs = tasks.register("checkNativeLibs") {
    val dir = layout.projectDirectory.dir("src/main/jniLibs")
    val abis = android.defaultConfig.ndk.abiFilters.toList()
    onlyIf { !noNative }
    doLast {
        val missing = abis.filter { !dir.file("$it/libssx3_rustdroid.so").asFile.isFile }
        if (missing.size == abis.size) {
            throw GradleException(
                "No libssx3_rustdroid.so in app/src/main/jniLibs: run scripts/build-native.sh first " +
                    "(or scripts/build-apk.sh)."
            )
        }
        if (missing.isNotEmpty()) {
            logger.warn("ssx3: no libssx3_rustdroid.so for ${missing.joinToString()}: the APK will not run there")
        }
    }
}
tasks.named("preBuild") { dependsOn(checkNativeLibs) }
