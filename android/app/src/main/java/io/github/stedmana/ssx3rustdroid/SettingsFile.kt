package io.github.stedmana.ssx3rustdroid

import android.content.Context
import java.io.File
import java.io.FileOutputStream

/**
 * `settings.cfg` in the app's internal files folder (the game's save root),
 * which the game reads at boot (`crates/ssx3-rustdroid/src/settings.rs`).
 *
 * The format (`docs/settings.md`): `KEY=VALUE` lines, `#` comments, values
 * optionally in double quotes, an empty value = unset. [update] mirrors the
 * Rust `update_text`: it keeps comments, unknown keys and the order, so hand
 * edits survive the settings screen. Writes go to a temporary file that is
 * synced and renamed over the old one: the game's process never sees half a
 * file.
 */
object SettingsFile {
    const val NAME = "settings.cfg"

    fun file(context: Context) = File(context.filesDir, NAME)

    /** The file's values (an empty map when there is no file). */
    fun read(context: Context): Map<String, String> =
        parse(runCatching { file(context).readText() }.getOrDefault(""))

    fun parse(text: String): Map<String, String> {
        val m = LinkedHashMap<String, String>()
        for (raw in text.lines()) {
            val line = raw.trim()
            if (line.isEmpty() || line.startsWith("#")) continue
            val eq = line.indexOf('=')
            if (eq < 0) continue
            val k = line.substring(0, eq).trim()
            var v = line.substring(eq + 1).trim()
            if (v.length >= 2 && v.startsWith("\"") && v.endsWith("\"")) v = v.substring(1, v.length - 1)
            if (k.isNotEmpty()) m[k] = v
        }
        return m
    }

    fun formatValue(value: String): String {
        val v = value.replace('\r', ' ').replace('\n', ' ')
        val quoted = v.length >= 2 && v.startsWith("\"") && v.endsWith("\"")
        return if (v != v.trim() || quoted) "\"$v\"" else v
    }

    /** [text] with [changes] applied: a value sets the key, null removes it. */
    fun update(text: String, changes: Map<String, String?>): String {
        val out = StringBuilder()
        val done = HashSet<String>()
        for (line in text.lines().let { if (text.endsWith("\n")) it.dropLast(1) else it }) {
            val t = line.trim()
            val eq = t.indexOf('=')
            val key = if (!t.startsWith("#") && eq >= 0) t.substring(0, eq).trim() else null
            if (key != null && changes.containsKey(key)) {
                if (done.add(key)) changes[key]?.let { out.append(key).append('=').append(formatValue(it)).append('\n') }
                continue
            }
            out.append(line.trimEnd('\r')).append('\n')
        }
        for ((k, v) in changes) {
            if (k !in done && v != null) out.append(k).append('=').append(formatValue(v)).append('\n')
        }
        return out.toString()
    }

    /** Apply [changes] to the file (atomically). */
    @Synchronized
    fun write(context: Context, changes: Map<String, String?>) {
        val f = file(context)
        val old = runCatching { f.readText() }.getOrDefault(
            "# SSX 3 Rustdroid settings: KEY=VALUE, see docs/settings.md.\n" +
                "# Written by the settings screen; hand edits are kept.\n",
        )
        val tmp = File(f.parentFile, "$NAME.tmp")
        FileOutputStream(tmp).use {
            it.write(update(old, changes).toByteArray())
            it.fd.sync()
        }
        if (!tmp.renameTo(f)) {
            tmp.delete()
            throw java.io.IOException("cannot replace ${f.path}")
        }
    }

    /**
     * The frame rate the settings ask for (Hz): `RUSTDROID_FRAME_RATE` (60 or
     * 120; other values: the offered rate at or below), else the old settings
     * screen's `SSX3_TICK_HZ`, else 60. Mirrors `settings::frame_rate` (Rust).
     */
    fun frameRate(values: Map<String, String>): Int {
        // Frame generation shows two frames per game frame: a 120 Hz display.
        if (values["RUSTDROID_FRAMEGEN"]?.trim() == "mako") return 120
        val fr = values["RUSTDROID_FRAME_RATE"]?.trim()?.toIntOrNull()?.takeIf { it in 30..480 }
        if (fr != null) return if (fr >= 120) 120 else 60
        return values["SSX3_TICK_HZ"]?.trim()?.toIntOrNull()?.takeIf { it in 30..480 } ?: 60
    }
}
