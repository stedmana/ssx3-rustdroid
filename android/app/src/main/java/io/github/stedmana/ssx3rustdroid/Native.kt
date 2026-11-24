package io.github.stedmana.ssx3rustdroid

import android.view.Surface

/**
 * Calls into `libssx3_rustdroid.so` (crates/ssx3-rustdroid/src/companion.rs).
 *
 * NativeActivity loads the library with `dlopen` for its own entry point;
 * loading it here as well (same file, same handle) lets the JVM resolve these
 * `external` functions by their `Java_..._Native_*` names.
 */
object Native {
    init {
        System.loadLibrary("ssx3_rustdroid")
    }

    /** The companion screen's surface: created or changed, or `null` while it is being destroyed (blocks until Rust let go of it). */
    @JvmStatic external fun companionSurface(surface: Surface?)

    /** One touch event on the companion screen: begin, each pointer that is down, end. */
    @JvmStatic external fun companionTouchBegin()

    @JvmStatic external fun companionTouch(id: Int, x: Float, y: Float)

    @JvmStatic external fun companionTouchEnd()
}
