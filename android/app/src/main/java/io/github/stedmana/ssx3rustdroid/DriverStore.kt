package io.github.stedmana.ssx3rustdroid

import android.content.Context
import android.net.Uri
import android.os.Build
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.RandomAccessFile
import java.net.HttpURLConnection
import java.net.URL
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import java.util.zip.ZipFile

/**
 * Custom Vulkan drivers (Mesa Turnip builds for Adreno): what is installed,
 * where to download more, installing, choosing and deleting.
 *
 * A driver is an **adrenotools package**: a zip with `meta.json` (name,
 * vendor, driverVersion, minApi, libraryName) and the driver's `.so`, the
 * format Yuzu, Skyline, Winlator and ARMSX2 use. It is unpacked into
 * `files/drivers/<id>/` (internal storage: the linker will not load a library
 * from shared storage). The game (`crates/ssx3-rustdroid/src/vkdriver.rs`)
 * loads the chosen one through libadrenotools when it starts. The choice is
 * `RUSTDROID_VK_DRIVER=<id>` in `settings.cfg`; no key is the system driver.
 *
 * Downloads come from the GitHub releases of [SOURCES] (the public API,
 * unauthenticated: 60 requests an hour; answers are cached with their ETag, and
 * a 304 does not count). Packages are checked before they are installed:
 * a zip, a `meta.json` (one is written for a bare `.so`), the library an
 * AArch64 shared object, and `minApi` not above this phone's.
 *
 * The network is only used here (the INTERNET permission is for this).
 */
object DriverStore {
    private const val TAG = "DriverStore"
    const val KEY = "RUSTDROID_VK_DRIVER"
    const val DIR = "drivers"
    const val MARKER = ".starting"
    const val NOTICE = ".notice"
    const val FAILED = ".failed"
    const val DEFAULT_LIBRARY = "libvulkan_freedreno.so"
    /** Written by the installer next to meta.json: where the package came from. */
    private const val ORIGIN = "origin.json"
    private const val MAX_LIBRARY = 256L shl 20

    /** A GitHub repository whose releases carry driver packages. */
    data class Source(
        val label: String,
        val repo: String,
        /** Folded into the ids of its packages (and how an install is traced back). */
        val prefix: String,
        val note: String,
    )

    /** The download list's sources, in display order. Checked 2026-11-24 (docs/m7-turnip.md). */
    val SOURCES = listOf(
        Source(
            "StevenMXZ · Adreno-Tools-Drivers", "StevenMXZ/Adreno-Tools-Drivers", "stevenmxz",
            "Turnip (Mesa main) builds and Qualcomm driver packages; frequent releases.",
        ),
        Source(
            "K11MCH1 · AdrenoToolsDrivers", "K11MCH1/AdrenoToolsDrivers", "k11mch1",
            "Turnip release candidates (also GMEM/sysmem variants) and Qualcomm driver packages.",
        ),
        Source(
            "nihui · mesa-turnip-android-driver", "nihui/mesa-turnip-android-driver", "nihui",
            "Stable Mesa releases, unmodified (bare library; the app writes the meta.json).",
        ),
        Source(
            "MrPurple666 · purple-turnip", "MrPurple666/purple-turnip", "purple",
            "Turnip with extra patches for games.",
        ),
        Source(
            "bmdhacks · armsx2-turnip", "bmdhacks/armsx2-turnip", "armsx2",
            "ARMSX2's Turnip (Adreno 6xx/7xx), with the emulator's driver patches.",
        ),
        Source(
            "Weab-chan · freedreno_turnip-CI", "Weab-chan/freedreno_turnip-CI", "weab",
            "Mesa main CI builds (last release Oct 2025); has a variant for the 8 Gen 2 UI glitch.",
        ),
        Source(
            "Droid-Deck · Drivers", "Droid-Deck/Drivers", "droiddeck",
            "DD-Turnip (Android and Linux builds in one zip; the Android one is used).",
        ),
    )

    /**
     * The driver to suggest for an Adreno 7xx (tested on the AYN Thor's Adreno 740 with a scripted
     * Metro City race, docs/m9-optimisation.md): StevenMXZ's v39 "Turnip v27.0.0-R2". It stays in
     * the list below even when the release list's newest entries have moved past it.
     */
    val RECOMMENDED = Remote(
        id = "stevenmxz-v39-turnip_v27.0.0-r2",
        source = SOURCES[0],
        release = "Turnip Gen8 V39 / Turnip v27.0.0-R2",
        tag = "v39",
        published = "2026-11-07",
        asset = "Turnip_v27.0.0-R2.zip",
        url = "https://github.com/StevenMXZ/Adreno-Tools-Drivers/releases/download/v39/Turnip_v27.0.0-R2.zip",
        sizeBytes = 2_663_719,
        qualcomm = false,
        forGeneration = 7,
    )

    // --- Installed drivers ----------------------------------------------------------------

    data class Installed(
        val id: String,
        val name: String,
        val vendor: String,
        val author: String,
        val version: String,
        val description: String,
        val library: String,
        val dir: File,
        val sizeBytes: Long,
        val source: String,
        /** Why it failed the last time it was used, or null. */
        val failed: String?,
    )

    fun root(context: Context): File = File(context.filesDir, DIR).apply { mkdirs() }

    fun list(context: Context): List<Installed> =
        root(context).listFiles { f -> f.isDirectory && validId(f.name) }.orEmpty()
            .mapNotNull { read(it) }
            .sortedBy { it.name.lowercase() }

    fun read(dir: File): Installed? {
        val meta = runCatching { JSONObject(File(dir, "meta.json").readText()) }.getOrNull() ?: return null
        val lib = meta.optString("libraryName").ifEmpty { DEFAULT_LIBRARY }
        val so = File(dir, lib)
        if (!so.isFile) return null
        val origin = runCatching { JSONObject(File(dir, ORIGIN).readText()) }.getOrNull()
        return Installed(
            id = dir.name,
            name = meta.optString("name").ifEmpty { dir.name },
            vendor = meta.optString("vendor"),
            author = meta.optString("author"),
            version = meta.optString("driverVersion").ifEmpty { meta.optString("packageVersion") },
            description = meta.optString("description"),
            library = lib,
            dir = dir,
            sizeBytes = so.length(),
            source = origin?.optString("source").orEmpty(),
            failed = File(dir, FAILED).takeIf { it.isFile }?.let { runCatching { it.readText().trim() }.getOrNull() },
        )
    }

    /** The chosen driver's id, or null for the system driver. */
    fun selected(context: Context): String? =
        SettingsFile.read(context)[KEY]?.takeIf { it.isNotEmpty() && it != "system" }

    fun select(context: Context, id: String?) {
        if (id != null) File(root(context), "$id/$FAILED").delete()
        SettingsFile.write(context, mapOf(KEY to id))
    }

    fun delete(context: Context, d: Installed) {
        if (selected(context) == d.id) select(context, null)
        d.dir.deleteRecursively()
    }

    fun validId(id: String) =
        id.isNotEmpty() && id.length <= 128 && !id.startsWith(".") && id.all { it.isLetterOrDigit() || it in "._-" }

    /** A folder-safe id from parts ("stevenmxz", "v40", "Turnip_v27.0.0-R3.zip"). */
    fun makeId(vararg parts: String): String =
        parts.filter { it.isNotEmpty() }.joinToString("-") { it.removeSuffix(".zip").removeSuffix(".ZIP") }
            .replace(Regex("[^A-Za-z0-9._-]"), "_").lowercase().trimStart('.').take(100).ifEmpty { "driver" }

    // --- Crash marker and notices ----------------------------------------------------------

    /**
     * The game writes [MARKER] before it loads a driver and removes it once frames are
     * presenting. Found while the game process is gone: the game died starting with that
     * driver. The choice goes back to the system driver; the message says so. The game
     * does the same check when it starts (for a start that did not come through here).
     */
    fun checkCrash(context: Context, gameRunning: Boolean): String? {
        if (gameRunning) return null
        val marker = File(root(context), MARKER)
        if (!marker.isFile) return null
        val fields = runCatching { marker.readLines() }.getOrDefault(emptyList())
            .mapNotNull { l -> l.indexOf('=').takeIf { it > 0 }?.let { l.substring(0, it) to l.substring(it + 1) } }
            .toMap()
        marker.delete()
        val id = fields["id"]?.takeIf { validId(it) } ?: return null
        val name = fields["name"].orEmpty().ifEmpty { id }
        if (selected(context) == id) select(context, null)
        // Flagged in the driver list until it is chosen again.
        runCatching { File(root(context), "$id/$FAILED").writeText("crashed while starting\n") }
        Log.w(TAG, "the game died while starting with $id")
        return "The game stopped while starting with the GPU driver “$name”. " +
            "The next start uses the system driver (choose the driver again under GPU driver to retry)."
    }

    /** A message the game left for the launcher (a driver that failed), taken once. */
    fun takeNotice(context: Context): String? {
        val f = File(root(context), NOTICE)
        if (!f.isFile) return null
        val text = runCatching { f.readText().trim() }.getOrNull()
        f.delete()
        return text?.ifEmpty { null }
    }

    // --- The device -----------------------------------------------------------------------

    /** The GPU's name as the kernel driver reports it ("Adreno740v2"), or the SoC model. */
    fun gpuModel(): String {
        val kgsl = runCatching { File("/sys/class/kgsl/kgsl-3d0/gpu_model").readText().trim() }.getOrNull()
        if (!kgsl.isNullOrEmpty()) return kgsl
        return if (Build.VERSION.SDK_INT >= 31) "${Build.SOC_MANUFACTURER} ${Build.SOC_MODEL}" else Build.HARDWARE
    }

    /** The Adreno generation (6, 7, 8) from [gpuModel], or null if unknown / not Adreno. */
    fun adrenoGeneration(model: String = gpuModel()): Int? =
        Regex("""Adreno\D*([5-9])\d\d""", RegexOption.IGNORE_CASE).find(model)?.groupValues?.get(1)?.toIntOrNull()
            ?: Regex("""SM8550|SM8650|SM8475|SM8450|SM7\d\d\d""").find(model)?.let { 7 }

    // --- Remote list ----------------------------------------------------------------------

    data class Remote(
        val id: String,
        val source: Source,
        val release: String,
        val tag: String,
        val published: String,
        val asset: String,
        val url: String,
        val sizeBytes: Long,
        /** A Qualcomm (proprietary) package rather than Turnip. */
        val qualcomm: Boolean,
        /** The GPU generation its name says it is for (7 for "a7xx", 8 for "Gen8"), or null. */
        val forGeneration: Int?,
    )

    class Listing(val drivers: List<Remote>, val problems: List<String>, val fromCache: Boolean)

    private const val USER_AGENT = "ssx3-rustdroid-driver-manager"

    /** Fetch every source's recent releases (blocking: call off the UI thread). */
    fun fetch(context: Context, perSource: Int = 6): Listing {
        val out = ArrayList<Remote>()
        val problems = ArrayList<String>()
        var cached = false
        // One thread per source: a slow or dead one does not hold up the others.
        val results = arrayOfNulls<Result<SourceResult>>(SOURCES.size)
        val threads = SOURCES.mapIndexed { i, src ->
            Thread({ results[i] = runCatching { fetchSource(context, src, perSource) } }, "driver-list-$i")
                .apply { start() }
        }
        threads.forEach { it.join(40_000) }
        for ((i, src) in SOURCES.withIndex()) {
            val r = results[i] ?: Result.failure(IOException("timed out"))
            r.fold(
                { (list, fromCache, problem) ->
                    out += list
                    cached = cached || fromCache
                    problem?.let { problems += "${src.label}: $it" }
                },
                { problems += "${src.label}: ${it.message ?: it.javaClass.simpleName}" },
            )
        }
        return Listing(out, problems, cached)
    }

    private data class SourceResult(val list: List<Remote>, val fromCache: Boolean, val problem: String?)

    private fun fetchSource(context: Context, src: Source, perSource: Int): SourceResult {
        val cacheDir = File(context.cacheDir, "driver-releases").apply { mkdirs() }
        val body = File(cacheDir, "${src.prefix}.json")
        val etag = File(cacheDir, "${src.prefix}.etag")
        val url = URL("https://api.github.com/repos/${src.repo}/releases?per_page=$perSource")
        var problem: String? = null
        var fromCache = false
        val text: String? = try {
            val c = url.openConnection() as HttpURLConnection
            c.connectTimeout = 10_000
            c.readTimeout = 15_000
            c.setRequestProperty("Accept", "application/vnd.github+json")
            c.setRequestProperty("X-GitHub-Api-Version", "2022-11-28")
            c.setRequestProperty("User-Agent", USER_AGENT)
            if (body.isFile && etag.isFile) c.setRequestProperty("If-None-Match", etag.readText().trim())
            when (val code = c.responseCode) {
                200 -> {
                    val t = c.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
                    body.writeText(t)
                    c.getHeaderField("ETag")?.let { etag.writeText(it) } ?: etag.delete()
                    t
                }
                304 -> {
                    fromCache = true
                    body.readText()
                }
                403, 429 -> {
                    val remaining = c.getHeaderField("X-RateLimit-Remaining")
                    val reset = c.getHeaderField("X-RateLimit-Reset")?.toLongOrNull()
                    problem = if (remaining == "0" && reset != null) {
                        "GitHub's limit for unauthenticated requests is used up until ${clock(reset * 1000)}"
                    } else {
                        "GitHub refused the request (HTTP $code)"
                    }
                    c.errorStream?.close()
                    cachedOrNull(body)?.also { fromCache = true }
                }
                404 -> {
                    problem = "the repository is gone (HTTP 404)"
                    null
                }
                else -> {
                    problem = "HTTP $code"
                    c.errorStream?.close()
                    cachedOrNull(body)?.also { fromCache = true }
                }
            }
        } catch (e: IOException) {
            problem = "no connection (${e.javaClass.simpleName})"
            cachedOrNull(body)?.also { fromCache = true }
        }
        if (problem != null && fromCache) problem += "; showing the list from ${clock(body.lastModified())}"
        return SourceResult(text?.let { parseReleases(src, it) }.orEmpty(), fromCache, problem)
    }

    private fun cachedOrNull(f: File) = if (f.isFile) runCatching { f.readText() }.getOrNull() else null

    private fun clock(ms: Long): String =
        SimpleDateFormat("MMM d HH:mm", Locale.getDefault()).format(Date(ms))

    /** The releases' zip assets (GitHub's release JSON). */
    fun parseReleases(src: Source, json: String): List<Remote> {
        val out = ArrayList<Remote>()
        val arr = runCatching { JSONArray(json) }.getOrNull() ?: return out
        for (i in 0 until arr.length()) {
            val rel = arr.optJSONObject(i) ?: continue
            if (rel.optBoolean("draft")) continue
            val tag = rel.optString("tag_name")
            val name = rel.optString("name").ifEmpty { tag }
            val assets = rel.optJSONArray("assets") ?: continue
            val zips = (0 until assets.length()).count {
                assets.optJSONObject(it)?.optString("name")?.endsWith(".zip", ignoreCase = true) == true
            }
            for (j in 0 until assets.length()) {
                val a = assets.optJSONObject(j) ?: continue
                val asset = a.optString("name")
                if (!asset.endsWith(".zip", ignoreCase = true)) continue
                val url = a.optString("browser_download_url").ifEmpty { continue }
                // A release with several zips ("Turnip Gen8 V39 / Turnip v27.0.0-R2") names
                // them all: then only the zip's own name says which GPU it is for.
                val words = (if (zips > 1) asset else "$name $asset").lowercase()
                out += Remote(
                    id = makeId(src.prefix, tag, asset),
                    source = src,
                    release = name,
                    tag = tag,
                    published = rel.optString("published_at").take(10),
                    asset = asset,
                    url = url,
                    sizeBytes = a.optLong("size"),
                    qualcomm = "qualcomm" in "$name $asset".lowercase(),
                    forGeneration = when {
                        Regex("""a8xx|gen ?8|8 ?elite""").containsMatchIn(words) -> 8
                        Regex("""a7xx|07xx|a740|8g2|8 ?gen ?2""").containsMatchIn(words) -> 7
                        Regex("""a6xx|06xx""").containsMatchIn(words) -> 6
                        else -> null
                    },
                )
            }
        }
        return out
    }

    // --- Installing -----------------------------------------------------------------------

    class InstallError(message: String) : Exception(message)

    /** Download [r] into the cache and install it. [progress]: bytes so far, total (-1 unknown). */
    fun download(context: Context, r: Remote, progress: (Long, Long) -> Unit, cancelled: () -> Boolean): Installed {
        val dl = File(context.cacheDir, "driver-download").apply { mkdirs() }
        val zip = File(dl, "${r.id}.zip")
        try {
            var url = URL(r.url)
            var c: HttpURLConnection
            var hops = 0
            while (true) {
                c = url.openConnection() as HttpURLConnection
                c.connectTimeout = 15_000
                c.readTimeout = 30_000
                c.instanceFollowRedirects = false
                c.setRequestProperty("User-Agent", USER_AGENT)
                val code = c.responseCode
                if (code in 300..399 && hops < 5) {
                    url = URL(url, c.getHeaderField("Location") ?: throw InstallError("redirect without a location"))
                    c.disconnect()
                    hops++
                    continue
                }
                if (code != 200) throw InstallError("download failed: HTTP $code")
                break
            }
            val total = c.contentLengthLong.takeIf { it > 0 } ?: r.sizeBytes
            if (total > MAX_LIBRARY) throw InstallError("too large (${total shr 20} MB)")
            c.inputStream.use { input ->
                FileOutputStream(zip).use { out ->
                    val buf = ByteArray(64 shl 10)
                    var done = 0L
                    var last = 0L
                    while (true) {
                        if (cancelled()) throw InstallError("cancelled")
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        done += n
                        if (done > MAX_LIBRARY) throw InstallError("too large")
                        if (done - last > (128 shl 10)) {
                            progress(done, total)
                            last = done
                        }
                    }
                    progress(done, total)
                }
            }
            return install(context, zip, r.id, JSONObject().apply {
                put("source", r.source.label)
                put("repo", r.source.repo)
                put("release", r.release)
                put("tag", r.tag)
                put("asset", r.asset)
                put("url", r.url)
                put("installed", isoNow())
            })
        } catch (e: IOException) {
            throw InstallError("download failed: ${e.message ?: e.javaClass.simpleName}")
        } finally {
            zip.delete()
        }
    }

    /** Install a package the user picked (SAF). */
    fun import(context: Context, uri: Uri): Installed {
        val name = runCatching {
            context.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null }
        }.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/') ?: "driver.zip"
        val dl = File(context.cacheDir, "driver-download").apply { mkdirs() }
        val zip = File(dl, "import.zip")
        try {
            val input: InputStream = context.contentResolver.openInputStream(uri)
                ?: throw InstallError("cannot open $name")
            input.use { i -> FileOutputStream(zip).use { o -> copyLimited(i, o) } }
            return install(context, zip, makeId("local", name), JSONObject().apply {
                put("source", "imported file")
                put("asset", name)
                put("installed", isoNow())
            })
        } finally {
            zip.delete()
        }
    }

    private fun copyLimited(i: InputStream, o: FileOutputStream) {
        val buf = ByteArray(64 shl 10)
        var done = 0L
        while (true) {
            val n = i.read(buf)
            if (n < 0) break
            o.write(buf, 0, n)
            done += n
            if (done > MAX_LIBRARY) throw InstallError("too large")
        }
    }

    /**
     * Check and unpack the package [zip] into `drivers/<id>/`. The package's `meta.json`
     * is at the root or in a folder (Droid-Deck's `android/`); without one, a lone
     * `*vulkan*.so` gets a written meta.json (nihui's bare builds).
     */
    fun install(context: Context, zip: File, id: String, origin: JSONObject): Installed {
        if (!validId(id)) throw InstallError("bad id $id")
        val root = root(context)
        val tmp = File(root, ".$id.tmp").apply { deleteRecursively(); mkdirs() }
        try {
            val zf = try {
                ZipFile(zip)
            } catch (e: IOException) {
                throw InstallError("not a zip file")
            }
            zf.use { z ->
                val entries = z.entries().toList().filter { !it.isDirectory }
                for (e in entries) {
                    if (e.name.contains("..") || e.name.startsWith("/") || e.name.contains('\\')) {
                        throw InstallError("unsafe path in the zip: ${e.name}")
                    }
                }
                // Where the package is: the meta.json nearest the root, preferring an android/ folder.
                val metas = entries.filter { it.name == "meta.json" || it.name.endsWith("/meta.json") }
                val meta = metas.firstOrNull { it.name == "meta.json" }
                    ?: metas.firstOrNull { it.name.substringBeforeLast('/').endsWith("android", ignoreCase = true) }
                    ?: metas.minByOrNull { it.name.count { c -> c == '/' } }
                val metaJson: JSONObject
                val prefix: String
                if (meta != null) {
                    prefix = meta.name.removeSuffix("meta.json")
                    metaJson = try {
                        JSONObject(z.getInputStream(meta).use { it.readBytes().toString(Charsets.UTF_8) })
                    } catch (e: Exception) {
                        throw InstallError("meta.json is not valid JSON")
                    }
                } else {
                    val libs = entries.filter {
                        val n = it.name.substringAfterLast('/')
                        n.endsWith(".so") && "vulkan" in n && !it.name.contains("linux/", ignoreCase = true)
                    }
                    val lib = libs.singleOrNull() ?: throw InstallError(
                        if (libs.isEmpty()) "no meta.json and no Vulkan driver library in the zip"
                        else "no meta.json and several libraries: ${libs.joinToString { it.name }}",
                    )
                    prefix = lib.name.substringBeforeLast('/', "").let { if (it.isEmpty()) "" else "$it/" }
                    metaJson = JSONObject().apply {
                        put("schemaVersion", 1)
                        put("name", origin.optString("release").ifEmpty { origin.optString("asset").removeSuffix(".zip") })
                        put("description", "meta.json written by the app for a bare driver library")
                        put("author", origin.optString("source"))
                        put("packageVersion", origin.optString("tag"))
                        put("vendor", "Mesa")
                        put("driverVersion", "")
                        put("minApi", 29)
                        put("libraryName", lib.name.substringAfterLast('/'))
                    }
                }
                val libName = metaJson.optString("libraryName").ifEmpty { DEFAULT_LIBRARY }
                if (libName.contains('/') || libName.startsWith(".")) throw InstallError("bad libraryName $libName")
                val libEntry = z.getEntry(prefix + libName) ?: throw InstallError("the zip has no $libName")
                if (libEntry.size > MAX_LIBRARY) throw InstallError("$libName is too large")
                val minApi = metaJson.optInt("minApi", 0)
                if (minApi > Build.VERSION.SDK_INT) {
                    throw InstallError("it needs Android API $minApi (this phone has ${Build.VERSION.SDK_INT})")
                }
                // The package's files (its folder only, flat), the library first.
                for (e in entries) {
                    if (!e.name.startsWith(prefix)) continue
                    val rel = e.name.removePrefix(prefix)
                    if (rel.contains('/') || rel == "meta.json" || rel.startsWith(".")) continue
                    z.getInputStream(e).use { i -> FileOutputStream(File(tmp, rel)).use { o -> copyLimited(i, o) } }
                }
                File(tmp, "meta.json").writeText(metaJson.toString(2))
                checkElf(File(tmp, libName))
                File(tmp, ORIGIN).writeText(origin.toString(2))
            }
            val dest = File(root, id)
            dest.deleteRecursively()
            if (!tmp.renameTo(dest)) throw InstallError("cannot move the driver into place")
            return read(dest) ?: throw InstallError("the installed package cannot be read")
        } finally {
            tmp.deleteRecursively()
        }
    }

    /** The library must be a 64-bit little-endian ARM (AArch64) shared object. */
    fun checkElf(f: File) {
        if (!f.isFile) throw InstallError("${f.name} is missing")
        val h = ByteArray(20)
        RandomAccessFile(f, "r").use { if (it.length() < 64) throw InstallError("${f.name} is not an ELF file"); it.readFully(h) }
        if (h[0] != 0x7f.toByte() || h[1] != 'E'.code.toByte() || h[2] != 'L'.code.toByte() || h[3] != 'F'.code.toByte()) {
            throw InstallError("${f.name} is not an ELF library")
        }
        if (h[4].toInt() != 2 || h[5].toInt() != 1) throw InstallError("${f.name} is not a 64-bit little-endian library")
        val type = (h[16].toInt() and 0xff) or ((h[17].toInt() and 0xff) shl 8)
        val machine = (h[18].toInt() and 0xff) or ((h[19].toInt() and 0xff) shl 8)
        if (machine != 183) throw InstallError("${f.name} is not for AArch64 (ELF machine $machine)")
        if (type != 3) throw InstallError("${f.name} is not a shared library (ELF type $type)")
    }

    private fun isoNow(): String = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss'Z'", Locale.US)
        .apply { timeZone = TimeZone.getTimeZone("UTC") }.format(Date())

    fun mb(bytes: Long) = "%.1f MB".format(bytes / 1048576.0)
}
