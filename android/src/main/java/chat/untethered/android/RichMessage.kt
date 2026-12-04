package chat.untethered.android

import android.net.Uri
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.LinkInteractionListener
import androidx.compose.ui.text.fromHtml
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.jsoup.Jsoup
import org.jsoup.nodes.TextNode
import org.jsoup.safety.Safelist

// Parsing is local. Images render as alt text and no remote resources are fetched.
private val formatting = Safelist.basic().addTags("span", "del", "s", "h1", "h2", "h3", "h4", "pre", "code", "tt")
    .removeProtocols("a", "href", "ftp", "mailto")

@Composable internal fun RichMessage(line: ChatLine, fontSize: Int) {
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
    val text by produceState<AnnotatedString?>(null, source, reveal, listener) {
        value = withContext(Dispatchers.Default) {
            val doc = Jsoup.parseBodyFragment(source)
            doc.select("mx-reply").remove()
            if (!reveal) doc.select("[data-mx-spoiler]").forEach { it.replaceWith(TextNode("[Spoiler]")) }
            doc.select("img").forEach { it.replaceWith(TextNode(it.attr("alt"))) }
            doc.select("code").forEach { it.tagName("tt") }
            doc.select("del").forEach { it.tagName("s") }
            AnnotatedString.fromHtml(Jsoup.clean(doc.body().html(), formatting), linkInteractionListener = listener)
        }
    }
    Text(text ?: AnnotatedString(if (hasSpoiler) "[Spoiler]" else line.text), style = MaterialTheme.typography.bodyLarge, fontSize = fontSize.sp, color = Normal)
    if (hasSpoiler) TextButton(onClick = { reveal = !reveal }) { Text(if (reveal) "Hide spoiler" else "Show spoiler") }
}
