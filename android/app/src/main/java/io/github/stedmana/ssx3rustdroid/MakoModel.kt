package io.github.stedmana.ssx3rustdroid

import android.content.Context
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/**
 * The MAKO-FG V1.24 model that frame generation runs (`framegen.rs`):
 * "MAKO FG by Eugenio Segala", CC BY-NC 4.0, non-commercial use only
 * (https://huggingface.co/eugeniosegala/MAKO-FG). It is not part of the APK:
 * [ensure] downloads the five files (about 100 KB) into `files/mako-fg/` when
 * the player turns frame generation on, from a fixed revision of the model's
 * page, and keeps a file only when its SHA-256 is the pinned one (the same
 * pins as Bloodframe's `mako/release.json`, which checks the weights and the
 * transport shader again when it starts).
 */
object MakoModel {
    const val ATTRIBUTION = "MAKO FG by Eugenio Segala"
    const val LICENSE_URL = "https://creativecommons.org/licenses/by-nc/4.0/"
    const val SOURCE_URL = "https://huggingface.co/eugeniosegala/MAKO-FG"
    private const val REVISION = "18d7d690515a658c993f84029b245cb710cb83f2"
    private const val BASE = "https://huggingface.co/eugeniosegala/MAKO-FG/resolve/$REVISION"
    private const val USER_AGENT = "ssx3-rustdroid-model"

    /** Path in the model's repository and in `files/mako-fg/`, and its SHA-256. */
    private val FILES = listOf(
        "LICENSE" to "e990112837dcd5af880065d292f22f394f87c69912f957eabc54dc0285c6a7fc",
        "model/weights.bin" to "08ed3acfefa71a6d29a208e9a64c73d6593bfc2e83eb0230fe4f8d62ff7ea781",
        "model/transport.spv" to "d2285a08b046fcb40ef63254589df3e1defa43e11e8f1026dd9a10c922db992d",
        "model/ops.spv" to "431ec6d0224111435a62e9e1235d844cc9180083e9e5c79461b47d46a2b950ea",
        "model/mixture.spv" to "f5395a370e03783273c68295c1b11215e8c0c7c978e07299b68d7e843d6c0e8e",
    )

    /** None of the files is larger than this; anything bigger is not them. */
    private const val MAX_FILE = 4L shl 20

    fun dir(context: Context) = File(context.filesDir, "mako-fg")

    /** All files are there with the pinned checksums. */
    fun installed(context: Context): Boolean {
        val d = dir(context)
        return FILES.all { (name, sha) ->
            val f = File(d, name)
            f.isFile && f.length() <= MAX_FILE && sha256(f).equals(sha, ignoreCase = true)
        }
    }

    /**
     * Download what is missing or damaged. Blocking: call it off the main
     * thread. Null when the model is installed afterwards, else why not.
     */
    fun ensure(context: Context): String? {
        if (installed(context)) return null
        val tmp = File(context.filesDir, "mako-fg.tmp")
        val dest = dir(context)
        return try {
            tmp.deleteRecursively()
            for ((name, sha) in FILES) {
                val target = File(tmp, name).also { it.parentFile?.mkdirs() }
                fetch("$BASE/$name", target)
                if (!sha256(target).equals(sha, ignoreCase = true)) {
                    return "$name does not match its checksum"
                }
            }
            val old = File(context.filesDir, "mako-fg.old")
            old.deleteRecursively()
            if (dest.exists() && !dest.renameTo(old)) return "cannot replace $dest"
            if (!tmp.renameTo(dest)) return "cannot move the model into place"
            old.deleteRecursively()
            null
        } catch (e: Exception) {
            e.message ?: e.toString()
        } finally {
            tmp.deleteRecursively()
        }
    }

    private fun fetch(url: String, to: File) {
        var u = URL(url)
        var hops = 0
        while (true) {
            val c = u.openConnection() as HttpURLConnection
            c.connectTimeout = 15_000
            c.readTimeout = 30_000
            c.instanceFollowRedirects = false
            c.setRequestProperty("User-Agent", USER_AGENT)
            val code = c.responseCode
            if (code in 300..399 && hops < 5) {
                u = URL(u, c.getHeaderField("Location") ?: error("redirect without a location"))
                c.disconnect()
                hops++
                continue
            }
            if (code != 200) error("download failed: HTTP $code for ${url.substringAfterLast('/')}")
            c.inputStream.use { input ->
                FileOutputStream(to).use { out ->
                    val buf = ByteArray(64 shl 10)
                    var done = 0L
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        done += n
                        if (done > MAX_FILE) error("${to.name} is too large")
                        out.write(buf, 0, n)
                    }
                    out.fd.sync()
                }
            }
            return
        }
    }

    private fun sha256(f: File): String {
        val h = MessageDigest.getInstance("SHA-256")
        f.inputStream().use { input ->
            val buf = ByteArray(64 shl 10)
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                h.update(buf, 0, n)
            }
        }
        return h.digest().joinToString("") { "%02x".format(it) }
    }
}
