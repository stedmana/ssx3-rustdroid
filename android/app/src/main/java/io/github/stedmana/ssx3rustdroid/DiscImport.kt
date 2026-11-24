package io.github.stedmana.ssx3rustdroid

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.util.Log
import java.io.File
import java.io.FileOutputStream
import java.io.IOException

/**
 * The disc image the user picked with the system file picker, and the two
 * ways the game can use it.
 *
 * - **In place** (the default when the provider gives a seekable
 *   descriptor): the app keeps a persisted read grant on the `content://`
 *   URI. At each start `SsxActivity` opens it, detaches the descriptor and
 *   hands it to Rust (`NativeBridge.setDiscFd`), which reads the disc with
 *   positioned reads. Nothing is copied; no storage permission is needed.
 * - **Copied**: [DiscCopier] copies the image into the app's external files
 *   folder as `SSX 3 (USA).iso`, where the game finds it by itself (as an
 *   `adb push`ed image). For providers that cannot seek (some cloud or
 *   network providers), or to stop depending on the original file.
 *
 * What was picked lives in the `disc` preferences of the launcher's process.
 * Grants can be lost (the file deleted or moved, the provider's app cleared,
 * the user revoking it), so [hasGrant] is checked before every start.
 */
object Disc {
    private const val PREFS = "disc"
    private const val KEY_URI = "uri"
    private const val KEY_NAME = "name"
    private const val KEY_SIZE = "size"
    private const val KEY_SEEKABLE = "seekable"
    private const val KEY_VERIFIED = "verified"
    private const val KEY_MODE = "mode"
    const val TAG = "ssx3-launcher"

    enum class Mode { IN_PLACE, COPY }

    data class Picked(
        val uri: Uri,
        val name: String,
        val size: Long,
        val seekable: Boolean,
        val verified: Boolean,
        val mode: Mode,
    )

    fun load(context: Context): Picked? {
        val p = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val uri = p.getString(KEY_URI, null) ?: return null
        return Picked(
            Uri.parse(uri),
            p.getString(KEY_NAME, null) ?: "disc image",
            p.getLong(KEY_SIZE, 0),
            p.getBoolean(KEY_SEEKABLE, false),
            p.getBoolean(KEY_VERIFIED, false),
            runCatching { Mode.valueOf(p.getString(KEY_MODE, null)!!) }.getOrDefault(Mode.IN_PLACE),
        )
    }

    fun save(context: Context, d: Picked) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString(KEY_URI, d.uri.toString())
            .putString(KEY_NAME, d.name)
            .putLong(KEY_SIZE, d.size)
            .putBoolean(KEY_SEEKABLE, d.seekable)
            .putBoolean(KEY_VERIFIED, d.verified)
            .putString(KEY_MODE, d.mode.name)
            .apply()
    }

    fun setMode(context: Context, mode: Mode) {
        load(context)?.let { save(context, it.copy(mode = mode)) }
    }

    /** Forget the picked image and give its grant back. */
    fun forget(context: Context) {
        load(context)?.let { d ->
            runCatching {
                context.contentResolver.releasePersistableUriPermission(d.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
        }
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().clear().apply()
    }

    /** Whether the app still holds its persisted read grant on [uri]. */
    fun hasGrant(context: Context, uri: Uri): Boolean =
        context.contentResolver.persistedUriPermissions.any { it.uri == uri && it.isReadPermission }

    /**
     * Whether the grant is held and the document still opens (a moved or
     * deleted file keeps its grant but no longer opens). A quick local call.
     */
    fun usable(context: Context, uri: Uri): Boolean =
        hasGrant(context, uri) && runCatching {
            context.contentResolver.openFileDescriptor(uri, "r")?.use { true } ?: false
        }.getOrDefault(false)

    /** Keep read access to [uri] across restarts (ACTION_OPEN_DOCUMENT results). */
    fun takeGrant(context: Context, uri: Uri): Boolean = runCatching {
        context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        true
    }.getOrElse {
        Log.w(TAG, "no persistable grant for $uri: $it")
        false
    }

    /** The copy in app storage (also where `scripts/push-iso.sh` puts it). */
    fun copyFile(context: Context): File? = context.getExternalFilesDir(null)?.let { File(it, LauncherActivity.ISO_NAME) }

    /** The display name and size of a document. */
    fun describe(context: Context, uri: Uri): Pair<String, Long> {
        var name = uri.lastPathSegment ?: "disc image"
        var size = -1L
        runCatching {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
                ?.use { c ->
                    if (c.moveToFirst()) {
                        c.getString(0)?.let { name = it }
                        if (!c.isNull(1)) size = c.getLong(1)
                    }
                }
        }
        return name to size
    }

    /** What `NativeBridge.validateDisc` found. */
    data class Check(val values: Map<String, String>) {
        val code get() = values["code"] ?: "unreadable"
        val ok get() = values["ok"] == "1"
        val seekable get() = values["seekable"] == "1"
        val size get() = values["size"]?.toLongOrNull() ?: 0L
        val message get() = values["message"] ?: "The disc image could not be checked."

        companion object {
            fun error(message: String) = Check(mapOf("code" to "unreadable", "ok" to "0", "message" to message))
        }
    }

    /** Check the document [uri] (blocking: call off the UI thread). */
    fun check(context: Context, uri: Uri): Check = try {
        context.contentResolver.openFileDescriptor(uri, "r")?.use { check(it) }
            ?: Check.error("The file could not be opened.")
    } catch (e: Exception) {
        Log.w(TAG, "check $uri", e)
        Check.error("The file could not be opened (${e.message}).")
    }

    /** Check the image file [file] (blocking). */
    fun check(file: File): Check = try {
        ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { check(it) }
    } catch (e: Exception) {
        Check.error("The file could not be opened (${e.message}).")
    }

    private fun check(pfd: ParcelFileDescriptor): Check =
        Check(SettingsFile.parse(NativeBridge.validateDisc(pfd.fd)))
}

/**
 * Copies the picked image into app storage (`files/SSX 3 (USA).iso`) on a
 * background thread, with progress, a free-space check and cancel.
 *
 * The copy goes to `SSX 3 (USA).iso.partial`, is synced, checked again (the
 * same check as the import) and only then renamed: an interrupted copy never
 * looks like an image. [CopyService] keeps the process in the foreground
 * while it runs, so leaving the launcher does not stop it.
 */
object DiscCopier {
    sealed interface State {
        data object Idle : State
        data class Running(val done: Long, val total: Long) : State
        data class Finished(val ok: Boolean, val message: String) : State
    }

    @Volatile var state: State = State.Idle
        private set

    private val main = Handler(Looper.getMainLooper())
    private val listeners = mutableListOf<(State) -> Unit>()
    @Volatile private var cancelled = false
    private var thread: Thread? = null

    /** Keep at least this much free beyond the image. */
    private const val MARGIN = 256L shl 20

    fun addListener(l: (State) -> Unit) { listeners += l; l(state) }
    fun removeListener(l: (State) -> Unit) { listeners -= l }

    val running get() = state is State.Running

    private fun publish(s: State) {
        state = s
        main.post { listeners.toList().forEach { it(s) } }
    }

    /** Remove a `.partial` left by a copy that was killed. */
    fun cleanUp(context: Context) {
        if (running) return
        Disc.copyFile(context)?.let { File(it.path + ".partial").delete() }
    }

    /** Start copying [uri] ([size] bytes, or -1 if unknown); false with a reason when it cannot start. */
    fun start(context: Context, uri: Uri, size: Long): String? {
        if (running) return "A copy is already running."
        val dest = Disc.copyFile(context) ?: return "No app storage folder is available."
        dest.parentFile?.mkdirs()
        val free = dest.parentFile?.usableSpace ?: 0L
        val have = if (dest.isFile) dest.length() else 0L
        if (size > 0 && free + have < size + MARGIN) {
            return "Not enough free space: the copy needs %.2f GB, %.2f GB is free.".format(
                (size + MARGIN) / 1e9, (free + have) / 1e9,
            )
        }
        cancelled = false
        val app = context.applicationContext
        publish(State.Running(0, size))
        thread = Thread({ run(app, uri, size, dest) }, "disc-copy").apply { start() }
        CopyService.start(app)
        return null
    }

    fun cancel() { cancelled = true }

    private fun run(context: Context, uri: Uri, size: Long, dest: File) {
        val partial = File(dest.path + ".partial")
        val result = try {
            val total = copy(context, uri, size, partial)
            val check = Disc.check(partial)
            if (!check.ok) {
                partial.delete()
                State.Finished(false, "The copy failed the check: ${check.message}")
            } else {
                if (dest.exists() && !dest.delete()) throw IOException("cannot replace ${dest.path}")
                if (!partial.renameTo(dest)) throw IOException("cannot rename the copy")
                Disc.setMode(context, Disc.Mode.COPY)
                State.Finished(true, "Copied into app storage (%.2f GB): verified.".format(total / 1e9))
            }
        } catch (e: CancelledException) {
            partial.delete()
            State.Finished(false, "Copy cancelled.")
        } catch (e: Exception) {
            Log.w(Disc.TAG, "copy", e)
            partial.delete()
            State.Finished(false, "The copy failed: ${e.message}")
        }
        publish(result)
    }

    private class CancelledException : Exception()

    private fun copy(context: Context, uri: Uri, size: Long, partial: File): Long {
        val input = context.contentResolver.openInputStream(uri) ?: throw IOException("cannot open the image")
        var done = 0L
        input.use { inp ->
            FileOutputStream(partial).use { out ->
                val buf = ByteArray(4 shl 20)
                var last = 0L
                while (true) {
                    if (cancelled) throw CancelledException()
                    val n = inp.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                    done += n
                    val now = System.nanoTime()
                    if (now - last > 200_000_000L) {
                        last = now
                        publish(State.Running(done, size))
                    }
                }
                out.flush()
                out.fd.sync()
            }
        }
        if (size > 0 && done != size) throw IOException("copied $done of $size bytes")
        return done
    }
}
