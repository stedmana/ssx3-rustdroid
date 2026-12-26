package io.github.stedmana.ssx3rustdroid

/**
 * Calls into `libssx3_rustdroid.so` (`crates/ssx3-rustdroid/src/bridge.rs`).
 *
 * NativeActivity loads the library for the game by itself, but JNI only binds
 * `external` functions of libraries loaded through [System.loadLibrary], so
 * this object loads it (again: the same handle) before the first call. The
 * launcher loads it too, for [validateDisc] only; nothing else runs there.
 */
object NativeBridge {
    init {
        System.loadLibrary("ssx3_rustdroid")
    }

    /**
     * Hand the picked disc image to the game (call before the native code
     * starts: `SsxActivity.onCreate`, before `super.onCreate`). Takes
     * ownership of [fd] (a detached `ParcelFileDescriptor`). False when it
     * cannot be read in place (it is closed then); the game then looks for an
     * image file.
     */
    @JvmStatic external fun setDiscFd(fd: Int): Boolean

    /** The in-game menu panel is open: the game stops running and showing (like the background) until it closes. */
    @JvmStatic external fun setPaused(paused: Boolean)

    /** Whether the game holds the audio focus (false: its sound is suspended). */
    @JvmStatic external fun setAudioFocus(has: Boolean)

    /** The refresh rate of the display the game is on, whenever it changes. */
    @JvmStatic external fun setDisplayHz(hz: Float)

    /**
     * The fastest refresh rate the game's display can be switched to (call
     * before the native code starts): a frame rate above it falls back to 60.
     */
    @JvmStatic external fun setDisplayMaxHz(hz: Float)

    /**
     * The frame rate the game runs at, decided before boot (0: not yet): the
     * requested one, or 60 when the display did not switch.
     */
    @JvmStatic external fun frameRate(): Int

    /**
     * Check the disc image behind [fd] (borrowed: the caller closes it):
     * `key=value` lines (`code`, `ok`, `seekable`, `size`, `message`, and
     * `volume`, `boot`, `sha256` when found). Slow-ish (reads the executable):
     * call it off the UI thread.
     */
    @JvmStatic external fun validateDisc(fd: Int): String

    /**
     * Pack the disc image behind [fd] (borrowed) into the file [out]: the
     * image without its padding, checked after writing. Empty on success, else
     * why it failed. Takes a minute or more: call it off the UI thread.
     */
    @JvmStatic external fun packDisc(fd: Int, out: String): String

    /** The running [packDisc]'s progress, 0 to 1000. */
    @JvmStatic external fun packProgress(): Int

    /** Stop the running [packDisc] (set false before starting one). */
    @JvmStatic external fun setPackCancel(cancel: Boolean)
}
