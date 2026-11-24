// The app is one module (:app). The native library is built by Cargo
// (scripts/build-native.sh) into app/src/main/jniLibs before Gradle runs.
plugins {
    alias(libs.plugins.androidApplication) apply false
}
