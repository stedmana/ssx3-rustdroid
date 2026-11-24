package io.github.stedmana.ssx3rustdroid

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.util.Log
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.util.zip.ZipInputStream

/**
 * Texture packs: replacement images the game loads instead of its own
 * textures (`docs/m7-texture-packs.md`).
 *
 * Packs live in the external files folder, one folder each, so they can also
 * be copied there over USB:
 * `/sdcard/Android/data/<package>/files/textures/packs/<name>/` (any layout
 * inside: the game searches the subfolders). The engine's own folder
 * `textures/replace/` is listed as a pack too ("Loose files").
 *
 * Both formats are read by the game directly, so importing only copies the
 * images (`.png`, `.dds`):
 * - **PCSX2** packs for SSX 3 (`textures/SLUS-20772/replacements/…`, files
 *   named `<hash>-<clut hash>-<bits>.png|dds`), as zips or folders;
 * - **ssx3-decomp** packs (`<16 hex digits>.png`, `SSX3_TEX_DUMP`).
 *
 * The order and which packs are on are kept in the `texpacks` preferences;
 * [sync] turns them into `SSX3_TEX_REPLACE` (the enabled folders, the first
 * wins) in `settings.cfg`, which the game reads at start.
 */
object TexturePacks {
    private const val PREFS = "texpacks"
    private const val KEY_ORDER = "order"
    private const val KEY_DISABLED = "disabled"
    private const val KEY_ENABLED = "enabled"
    const val LOOSE = "textures/replace"
    const val TAG = "ssx3-texpacks"
    private const val SERIAL = "SLUS-20772"

    data class Pack(val id: String, val dir: File, val enabled: Boolean) {
        val loose get() = id == LOOSE
        val title get() = if (loose) "Loose files (textures/replace)" else id
    }

    /** What a pack folder holds (counted off the UI thread). */
    data class Stats(val pcsx2: Int, val ssx3: Int, val other: Int, val bytes: Long) {
        val images get() = pcsx2 + ssx3
        fun describe(): String {
            val kinds = buildList {
                if (pcsx2 > 0) add("$pcsx2 PCSX2")
                if (ssx3 > 0) add("$ssx3 ssx3")
            }
            val size = if (bytes >= 1_000_000) "%.1f MB".format(bytes / 1e6) else "%.0f kB".format(bytes / 1e3)
            return if (kinds.isEmpty()) "no replacement images found ($size)" else
                "${kinds.joinToString(" + ")} images, $size" + if (other > 0) " ($other other files)" else ""
        }
    }

    fun root(context: Context): File? = context.getExternalFilesDir(null)?.let { File(it, "textures") }
    fun packsDir(context: Context): File? = root(context)?.let { File(it, "packs") }
    fun dumpDir(context: Context): File? = root(context)?.let { File(it, "dump") }
    private fun looseDir(context: Context): File? = context.getExternalFilesDir(null)?.let { File(it, LOOSE) }

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** Whether texture packs are used at all. */
    fun enabled(context: Context) = prefs(context).getBoolean(KEY_ENABLED, true)

    fun setEnabled(context: Context, on: Boolean) {
        prefs(context).edit().putBoolean(KEY_ENABLED, on).apply()
        sync(context)
    }

    /** The packs in priority order (first wins): the saved order, then new folders by name. */
    fun list(context: Context): List<Pack> {
        val p = prefs(context)
        val disabled = p.getStringSet(KEY_DISABLED, emptySet()).orEmpty()
        val order = p.getString(KEY_ORDER, "").orEmpty().split('\n').filter { it.isNotEmpty() }
        val found = LinkedHashMap<String, File>()
        packsDir(context)?.listFiles()?.filter { it.isDirectory && !it.name.startsWith(".") }
            ?.sortedBy { it.name.lowercase() }?.forEach { found[it.name] = it }
        looseDir(context)?.takeIf { it.isDirectory && (it.list()?.isNotEmpty() == true) }?.let { found[LOOSE] = it }
        val ids = order.filter { it in found } + found.keys.filter { it !in order }
        return ids.map { Pack(it, found.getValue(it), it !in disabled) }
    }

    private fun save(context: Context, packs: List<Pack>) {
        prefs(context).edit()
            .putString(KEY_ORDER, packs.joinToString("\n") { it.id })
            .putStringSet(KEY_DISABLED, packs.filter { !it.enabled }.map { it.id }.toSet())
            .apply()
        sync(context)
    }

    fun setPackEnabled(context: Context, id: String, on: Boolean) =
        save(context, list(context).map { if (it.id == id) it.copy(enabled = on) else it })

    /** Move a pack up (-1) or down (+1) in priority. */
    fun move(context: Context, id: String, by: Int) {
        val l = list(context).toMutableList()
        val i = l.indexOfFirst { it.id == id }
        val j = i + by
        if (i < 0 || j !in l.indices) return
        l.add(j, l.removeAt(i))
        save(context, l)
    }

    fun delete(context: Context, id: String) {
        val pack = list(context).firstOrNull { it.id == id } ?: return
        if (pack.loose) pack.dir.listFiles()?.forEach { it.deleteRecursively() } else pack.dir.deleteRecursively()
        save(context, list(context))
    }

    /**
     * Write `SSX3_TEX_REPLACE` for the game: the enabled packs' folders in
     * priority order (`:`-separated), or `0` when none is on.
     */
    fun sync(context: Context) {
        val dirs = if (enabled(context)) list(context).filter { it.enabled }.map { it.dir.path } else emptyList()
        val value = if (dirs.isEmpty()) "0" else dirs.joinToString(":")
        runCatching {
            if (SettingsFile.read(context)["SSX3_TEX_REPLACE"] != value) {
                SettingsFile.write(context, mapOf("SSX3_TEX_REPLACE" to value))
            }
        }.onFailure { Log.w(TAG, "cannot write settings: $it") }
    }

    /** What kind of file `name` is to the game. */
    private fun kind(name: String): Int {
        val dot = name.lastIndexOf('.')
        if (dot < 0) return 0
        val ext = name.substring(dot + 1).lowercase()
        if (ext != "png" && ext != "dds") return 0
        val stem = name.substring(0, dot)
        if (stem.length == 16 && stem.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }) return 2
        return if (PCSX2_NAME.matches(stem)) 1 else 0
    }

    // <tex hash>[-<clut hash>][-r<w>x<h>]-<8 hex bits>
    private val PCSX2_NAME = Regex("(?i)[0-9a-f]{1,16}(-[0-9a-f]{1,16})?(-r[0-9a-fx]+)?-[0-9a-f]{8}")

    fun stats(dir: File): Stats {
        var p = 0
        var s = 0
        var o = 0
        var bytes = 0L
        dir.walkTopDown().filter { it.isFile }.forEach {
            bytes += it.length()
            when (kind(it.name)) {
                1 -> p++
                2 -> s++
                else -> o++
            }
        }
        return Stats(p, s, o, bytes)
    }

    /** Remove what an import cut short (the process ended) left behind. */
    fun cleanUp(context: Context) {
        packsDir(context)?.listFiles()?.filter { it.name.startsWith(".import-") }?.forEach { it.deleteRecursively() }
    }

    // --- Import --------------------------------------------------------------------------

    class Cancelled : Exception()

    /** Progress callback: files copied, bytes copied, current file. Return false to cancel. */
    fun interface Progress {
        fun update(files: Int, bytes: Long, current: String): Boolean
    }

    /** A free pack folder name from [wanted] (a file or folder name). */
    private fun uniqueName(context: Context, wanted: String): String {
        val base = wanted.substringBeforeLast('.').ifBlank { "pack" }
            .replace(Regex("[^A-Za-z0-9 ._()+\\-]"), "_").trim().take(60).ifEmpty { "pack" }
        val dir = packsDir(context) ?: return base
        var name = base
        var n = 2
        while (File(dir, name).exists() || name == LOOSE) name = "$base ($n)".also { n++ }
        return name
    }

    /**
     * Whether an archive or folder entry at [path] is a replacement image
     * for this game: PNG/DDS, not in a dump folder, and not under another
     * game's serial folder (PCSX2 texture folders hold every game's).
     */
    private fun wanted(path: String): Boolean {
        if (kind(path.substringAfterLast('/')) == 0) return false
        val parts = path.split('/').dropLast(1)
        if (parts.any { it.equals("dumps", true) || it.equals("dump", true) }) return false
        return parts.none { SERIAL_DIR.matches(it) && !it.equals(SERIAL, true) }
    }

    private val SERIAL_DIR = Regex("(?i)[A-Z]{4}[-_][0-9]{3}\\.?[0-9]{2}")

    /** A safe relative path inside a pack (no `..`, no absolute paths). */
    private fun safe(path: String): String? {
        val parts = path.replace('\\', '/').split('/').filter { it.isNotEmpty() && it != "." }
        if (parts.isEmpty() || parts.any { it == ".." }) return null
        return parts.joinToString("/")
    }

    /** Import the zip at [uri] as a new pack. Returns a message. */
    fun importZip(context: Context, uri: Uri, progress: Progress): String {
        val name = displayName(context, uri) ?: "pack.zip"
        val stream = context.contentResolver.openInputStream(uri) ?: return "Cannot open $name."
        return importInto(context, name) { dest, count ->
            stream.use { unzip(it, dest, "", count, progress) }
        }
    }

    /** Import the folder [tree] (`ACTION_OPEN_DOCUMENT_TREE`) as a new pack; zips in it are unpacked. */
    fun importFolder(context: Context, tree: Uri, progress: Progress): String {
        val rootId = DocumentsContract.getTreeDocumentId(tree)
        val name = rootId.substringAfterLast(':').substringAfterLast('/').ifEmpty { "pack" }
        return importInto(context, name) { dest, count ->
            copyTree(context, tree, rootId, "", dest, count, progress)
        }
    }

    private class Count {
        var files = 0
        var bytes = 0L
    }

    private fun importInto(context: Context, wantedName: String, body: (File, Count) -> Unit): String {
        val packs = packsDir(context) ?: return "No app storage folder."
        packs.mkdirs()
        val name = uniqueName(context, wantedName)
        val tmp = File(packs, ".import-$name")
        tmp.deleteRecursively()
        val count = Count()
        try {
            body(tmp, count)
        } catch (e: Cancelled) {
            tmp.deleteRecursively()
            return "Import cancelled."
        } catch (e: Exception) {
            tmp.deleteRecursively()
            Log.w(TAG, "import failed", e)
            return "Import failed: ${e.message}"
        }
        if (count.files == 0) {
            tmp.deleteRecursively()
            return "$wantedName has no replacement images for SSX 3 (PNG or DDS files named like a " +
                "PCSX2 pack for SLUS-20772, or like ssx3-decomp's dumps)."
        }
        val dest = File(packs, name)
        if (!tmp.renameTo(dest)) {
            tmp.deleteRecursively()
            return "Cannot create the pack folder $name."
        }
        save(context, list(context))
        val st = stats(dest)
        return "Imported \"$name\": ${st.describe()}."
    }

    private fun unzip(input: InputStream, dest: File, prefix: String, count: Count, progress: Progress) {
        val zip = ZipInputStream(input.buffered(1 shl 16))
        val buf = ByteArray(1 shl 16)
        while (true) {
            val e = zip.nextEntry ?: break
            if (e.isDirectory) continue
            val path = safe(prefix + e.name) ?: continue
            if (path.endsWith(".zip", ignoreCase = true)) {
                // A zip in the zip (PCSX2's textures/SLUS-20772.zip inside a download).
                unzip(NonClosing(zip), dest, path.substringBeforeLast('.') + "/", count, progress)
                continue
            }
            if (!wanted(path)) continue
            copyStream(zip, File(dest, path), buf, path, count, progress)
        }
    }

    private class NonClosing(val inner: InputStream) : InputStream() {
        override fun read() = inner.read()
        override fun read(b: ByteArray, off: Int, len: Int) = inner.read(b, off, len)
        override fun close() {}
    }

    private fun copyStream(input: InputStream, out: File, buf: ByteArray, path: String, count: Count, progress: Progress) {
        out.parentFile?.mkdirs()
        FileOutputStream(out).use { o ->
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                o.write(buf, 0, n)
                count.bytes += n
            }
        }
        count.files++
        if (!progress.update(count.files, count.bytes, path)) throw Cancelled()
    }

    private fun copyTree(
        context: Context, tree: Uri, docId: String, prefix: String, dest: File, count: Count, progress: Progress,
    ) {
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, docId)
        val cols = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        val entries = ArrayList<Triple<String, String, String>>()
        context.contentResolver.query(children, cols, null, null, null)?.use { c ->
            while (c.moveToNext()) entries += Triple(c.getString(0), c.getString(1) ?: "", c.getString(2) ?: "")
        }
        val buf = ByteArray(1 shl 16)
        for ((id, name, mime) in entries) {
            val path = safe(prefix + name) ?: continue
            if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                if (!name.equals("dumps", true) && !(SERIAL_DIR.matches(name) && !name.equals(SERIAL, true))) {
                    copyTree(context, tree, id, "$path/", dest, count, progress)
                }
                continue
            }
            val uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)
            if (name.endsWith(".zip", ignoreCase = true)) {
                context.contentResolver.openInputStream(uri)?.use {
                    unzip(it, dest, path.substringBeforeLast('.') + "/", count, progress)
                }
                continue
            }
            if (!wanted(path)) continue
            context.contentResolver.openInputStream(uri)?.use { copyStream(it, File(dest, path), buf, path, count, progress) }
        }
    }

    private fun displayName(context: Context, uri: Uri): String? = runCatching {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
    }.getOrNull()
}
