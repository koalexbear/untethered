package chat.untethered.android

import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.LinkInteractionListener
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.fromHtml
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.jsoup.Jsoup
import org.jsoup.nodes.TextNode
import org.jsoup.safety.Safelist

// Only explicitly marked Matrix emoticons resolve through the authenticated SDK.
private val formatting = Safelist.basic().addTags("span", "del", "s", "h1", "h2", "h3", "h4", "pre", "code", "tt")
    .removeProtocols("a", "href", "ftp", "mailto")

private data class RichText(val text: AnnotatedString, val images: Map<String,Pair<String,String>>)

@Composable internal fun RichMessage(chat: ChatModel, line: ChatLine, fontSize: Int) {
    if (line.unreadable) {
        // Nobody sent these words: a lock and grey italics tell them from a message.
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Default.Lock, "Unreadable message", Modifier.size(16.dp), tint = Muted)
            Text(line.text, style = MaterialTheme.typography.bodyLarge, fontSize = fontSize.sp, fontStyle = FontStyle.Italic, color = Muted)
        }
        return
    }
    val source = line.html
    if (source == null) {
        Text(line.text, style = MaterialTheme.typography.bodyLarge, fontSize = fontSize.sp, color = Normal)
        return
    }
    val hasSpoiler = remember(source) { source.contains("data-mx-spoiler", true) }
    var reveal by remember(line.id, source) { mutableStateOf(false) }
    val links = LocalUriHandler.current
    val listener = remember(links) { LinkInteractionListener { annotation ->
        val url = (annotation as? LinkAnnotation.Url)?.url
        if (url != null && Uri.parse(url).scheme in listOf("https", "http")) runCatching { links.openUri(url) }
    } }
    val rich by produceState<RichText?>(null, source, reveal, listener) {
        value = withContext(Dispatchers.Default) {
            val doc = Jsoup.parseBodyFragment(source)
            doc.select("mx-reply").remove()
            if (!reveal) doc.select("[data-mx-spoiler]").forEach { it.replaceWith(TextNode("[Spoiler]")) }
            val images=mutableMapOf<String,Pair<String,String>>()
            val marker="untethered-${java.util.UUID.randomUUID()}-"
            doc.select("img").forEach { img ->
                val src=img.attr("src");val alt=img.attr("alt").ifBlank { ":emoji:" }
                if(img.hasAttr("data-mx-emoticon") && src.startsWith("mxc://") && images.size<32) {
                    val id="$marker${images.size};";images[id]=src to alt;img.replaceWith(TextNode(id))
                } else img.replaceWith(TextNode(alt))
            }
            doc.select("code").forEach { it.tagName("tt") }
            doc.select("del").forEach { it.tagName("s") }
            val parsed=AnnotatedString.fromHtml(Jsoup.clean(doc.body().html(), formatting), linkInteractionListener = listener)
            val builder=AnnotatedString.Builder()
            var start=0
            for((id,asset) in images){
                val offset=parsed.text.indexOf(id,start)
                if(offset<0)continue
                builder.append(parsed.subSequence(start,offset))
                builder.appendInlineContent(id,asset.second)
                start=offset+id.length
            }
            builder.append(parsed.subSequence(start,parsed.length))
            RichText(builder.toAnnotatedString(),images)
        }
    }
    val inline=remember(rich,chat){rich?.images.orEmpty().mapValues { (_,asset) ->
        InlineTextContent(Placeholder(1.35.em,1.35.em,PlaceholderVerticalAlign.TextCenter)){
            PackThumbnail(chat,asset.first,asset.second,Modifier.fillMaxSize())
        }
    }}
    Text(rich?.text ?: AnnotatedString(if (hasSpoiler) "[Spoiler]" else line.text), inlineContent=inline,
        style = MaterialTheme.typography.bodyLarge, fontSize = fontSize.sp, color = Normal)
    if (hasSpoiler) ActionButton(onClick = { reveal = !reveal }) { Text(if (reveal) "Hide spoiler" else "Show spoiler") }
}
