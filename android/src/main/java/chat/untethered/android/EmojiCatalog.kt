package chat.untethered.android

import android.content.Context
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext

internal data class UnicodeEmoji(val glyph: String, val name: String, val aliases: List<String>) {
    fun matches(query: String) =
        glyph == query ||
            name.contains(query.replace('_', ' '), true) ||
            aliases.any { it.contains(query, true) }
}

private var catalog: List<UnicodeEmoji>? = null

@Synchronized
private fun load(context: Context): List<UnicodeEmoji> =
    catalog
        ?: context.assets
            .open("emoji/catalog.tsv")
            .bufferedReader()
            .useLines { rows ->
                rows
                    .map { line ->
                        val fields = line.split('\t')
                        UnicodeEmoji(fields[0], fields[1], fields.drop(2))
                    }
                    .toList()
            }
            .also { catalog = it }

@Composable
internal fun unicodeEmoji(): List<UnicodeEmoji> {
    val context = LocalContext.current.applicationContext
    return produceState(emptyList<UnicodeEmoji>(), context) { value = matrixIo { load(context) } }
        .value
}
