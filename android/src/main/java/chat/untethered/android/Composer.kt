package chat.untethered.android

import android.content.Context
import android.text.TextUtils
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.TextFieldValue
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel as Signal
import org.json.JSONArray
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.*
import java.security.MessageDigest

internal data class Pill(val start: Int, val token: String, val target: String)
private val emojiNames = mapOf("smile" to "😄", "heart" to "❤️", "thumbsup" to "👍", "tada" to "🎉",
    "joy" to "😂", "wave" to "👋", "eyes" to "👀", "fire" to "🔥", "thinking" to "🤔")

@Composable internal fun Completions(chat: ChatModel, value: TextFieldValue, choose: (RoomDraft, Int) -> Unit) {
    val end = value.selection.end
    val start = value.text.substring(0, end).indexOfLast(Char::isWhitespace) + 1
    val word = value.text.substring(start, end)
    val kind = word.firstOrNull() ?: return
    if (kind !in "@#:/" || kind == '/' && start != 0) return
    val query = word.drop(1)
    if (kind == '@') LaunchedEffect(chat.room?.id) { chat.loadMembers() }
    val catalog = if (kind == ':' && query.isNotEmpty()) unicodeEmoji() else emptyList()
    val options = remember(kind, query, catalog, chat.members, chat.channels) {
        when (kind) {
            '@' -> chat.members.asSequence().filter { it.first.contains(query, true) || it.second.contains(query, true) }
                .map { it.first to it.second }.take(8).toList()
            '#' -> chat.channels.asSequence().filter { it.name.contains(query, true) }
                .map { it.id to "#${it.name}" }.take(8).toList()
            ':' -> (emojiNames.filterKeys { it.startsWith(query, true) }.values.asSequence() +
                catalog.asSequence().filter { it.matches(query) }.map { it.glyph }).distinct().take(12).map { "" to it }.toList()
            else -> listOf("/me", "/spoiler", "/shrug").filter { it.startsWith(word) }.map { "" to it }
        }
    }
    if (options.isNotEmpty()) Row(Modifier.horizontalScroll(rememberScrollState())) {
        options.forEach { (target, label) -> TextButton(onClick = {
            val token = if (kind == '@') target else label
            val next = chat.draft.replace(value.text.replaceRange(start, end, "$token "))
            val picks = if (target.isBlank()) next.pills else next.pills + Pill(start, token, target)
            choose(next.copy(pills = picks), start + token.length + 1)
        }) { Text(if (kind == '@') "$label ($target)" else label) } }
    }
}
internal data class RoomDraft(val text: String = "", val reply: String? = null, val files: List<String> = emptyList(),
                             val pills: List<Pill> = emptyList()) {
    // Keep picked ranges through arbitrary IME replacement. Retyping literal text after
    // deleting a mention never silently restores its Matrix notification.
    fun replace(value: String): RoomDraft {
        val prefix = text.commonPrefixWith(value).length
        val suffix = text.substring(prefix).commonSuffixWith(value.substring(prefix)).length
        val delta = value.length - text.length
        return copy(text = value, pills = pills.mapNotNull {
            when {
                it.start + it.token.length <= prefix -> it
                it.start >= text.length - suffix -> it.copy(start = it.start + delta)
                else -> null
            }
        })
    }

    fun contents(): RoomMessageEventContentWithoutRelation {
        val command = text.substringBefore(' ')
        val start = if (command in listOf("/me", "/spoiler", "/shrug")) minOf(command.length + 1, text.length) else 0
        val body = text.substring(start) + if (command == "/shrug") " ¯\\_(ツ)_/¯" else ""
        val active = pills.sortedBy { it.start }.filter { it.start >= start && text.startsWith(it.token, it.start) }
        val escape = TextUtils::htmlEncode
        val content = if (active.isEmpty() && command != "/spoiler") {
            if (command == "/me") messageEventContentFromMarkdownAsEmote(body) else messageEventContentFromMarkdown(body)
        } else {
            val html = buildString {
                var previous = 0
                for (pill in active) {
                    val i = pill.start - start
                    append(escape(body.substring(previous, i)))
                    if (pill.target.startsWith("mxc://")) {
                        append("<img data-mx-emoticon src=\"").append(escape(pill.target))
                        append("\" alt=\"").append(escape(pill.token)).append("\" height=\"32\">")
                    } else {
                        append("<a href=\"").append(escape("https://matrix.to/#/${pill.target}")).append("\">")
                        append(escape(pill.token)).append("</a>")
                    }
                    previous = i + pill.token.length
                }
                append(escape(body.substring(previous)))
            }.replace("\n", "<br>")
            when (command) {
                "/spoiler" -> messageEventContentFromHtml("||$body||", "<span data-mx-spoiler>$html</span>")
                "/me" -> messageEventContentFromHtmlAsEmote(body, html)
                else -> messageEventContentFromHtml(body, html)
            }
        }
        return content.use { it.withMentions(Mentions(active.map { p -> p.target }.filter { id -> id.startsWith('@') }.distinct(), false)) }
    }
}

/** Per-account encrypted local drafts. Pending writes coalesce by room; rotation or a
 * room switch doesn't redirect an in-flight write to the newly opened room. */
internal class Drafts(context: Context, profile: String) {
    private val name = "drafts-$profile"
    private val vault = Vault(context, name)
    private val pending = mutableMapOf<String, RoomDraft>()
    private val signal = Signal<Unit>(Signal.CONFLATED)
    private val lock = Any()
    private val writer = CoroutineScope(Dispatchers.IO).launch {
        for (ignored in signal) {
            val entries = synchronized(lock) { pending.toMap() }
            for ((room, draft) in entries) {
                val json = if (draft == RoomDraft()) null else JSONObject()
                    .put("text", draft.text).put("reply", draft.reply).put("files", JSONArray(draft.files))
                    .put("pills", JSONArray(draft.pills.map { JSONArray(listOf(it.start, it.token, it.target)) }))
                vault.write(key(room), json?.toString())
                synchronized(lock) { if (pending[room] === draft) pending.remove(room) }
            }
        }
    }

    private fun key(room: String) = android.util.Base64.encodeToString(
        MessageDigest.getInstance("SHA-256").digest(room.toByteArray()), android.util.Base64.NO_WRAP)

    suspend fun load(room: String): RoomDraft = matrixIo {
        synchronized(lock) { pending[room] } ?: vault.read(key(room))?.let {
            val json = JSONObject(it)
            val array = json.getJSONArray("pills")
            val files = json.optJSONArray("files")?.let { list -> (0 until list.length()).map(list::getString) }
                ?: listOfNotNull(if (json.isNull("file")) null else json.getString("file"))
            RoomDraft(json.getString("text"), if (json.isNull("reply")) null else json.getString("reply"), files,
                (0 until array.length()).map { i -> array.getJSONArray(i).let { p -> Pill(p.getInt(0), p.getString(1), p.getString(2)) } })
        } ?: RoomDraft()
    }
    fun save(room: String, draft: RoomDraft) {
        synchronized(lock) { pending[room] = draft }
        signal.trySend(Unit)
    }
    fun close() { signal.close() }
    suspend fun forget(context: Context) {
        close()
        writer.join()
        context.deleteSharedPreferences(name)
    }
}
