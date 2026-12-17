package chat.untethered.android

import android.app.Notification
import android.app.Person
import android.content.Context
import org.matrix.rustcomponents.sdk.*

/** Plain text from the local Matrix event, never from a distributor's payload. */
internal data class MessagePreview(
    val sender: String,
    val name: String,
    val room: String?,
    val text: String,
    val time: Long,
) {
    fun style(context: Context, previous: Notification?): Notification.MessagingStyle {
        val style = Notification.MessagingStyle(Person.Builder().setName("You").build())
            .setGroupConversation(room != null)
        if (room != null) style.setConversationTitle(room)
        // Keep only the messages still in the shade. Dismissing an alert or opening
        // the conversation clears the history; no extra plaintext store is needed.
        val prior = previous?.let { Notification.Builder.recoverBuilder(context, it).style }
            as? Notification.MessagingStyle
        prior?.messages?.takeLast(5)?.forEach { style.addMessage(it) }
        return style.addMessage(text, time, Person.Builder().setName(name).setKey(sender).build())
    }
}

internal fun TimelineEvent.preview(displayName: String?, ambiguous: Boolean, room: String?): MessagePreview {
    val sender = senderId()
    val name = displayName?.takeUnless { ambiguous || it.isBlank() } ?: sender
    val body = try {
        val event = content()
        try {
            when (val message = (event as? TimelineEventContent.MessageLike)?.content) {
                is MessageLikeEventContent.RoomMessage -> message.previewBody()
                is MessageLikeEventContent.Poll -> "Poll: ${message.question}"
                is MessageLikeEventContent.Sticker -> "Sticker"
                is MessageLikeEventContent.RoomEncrypted -> "Encrypted message"
                is MessageLikeEventContent.ReactionContent -> "Reacted to a message"
                else -> "New message"
            }
        } finally {
            event.destroy()
        }
    } catch (_: ClientException) {
        "New message"
    }
    return MessagePreview(sender, name.take(128), room?.take(128), body.trim().take(1000).ifEmpty { "New message" },
        timestamp().toLong())
}

private fun MessageLikeEventContent.RoomMessage.previewBody(): String {
    fun body(text: String, formatted: FormattedBody?): String {
        if (formatted?.body?.contains("data-mx-spoiler", ignoreCase = true) == true) return "[Spoiler]"
        // Older clients include the entire quoted message in a reply's text fallback.
        return if (inReplyToEventId != null && text.startsWith("> ")) text.substringAfter("\n\n") else text
    }
    fun attachment(label: String, caption: String?, formatted: FormattedBody?) =
        if (caption.isNullOrBlank()) label else "$label: ${body(caption, formatted)}"
    return when (val type = messageType) {
        is MessageType.Text -> body(type.content.body, type.content.formatted)
        is MessageType.Notice -> body(type.content.body, type.content.formatted)
        is MessageType.Emote -> body(type.content.body, type.content.formatted)
        is MessageType.Image -> type.content.run { attachment("Photo", caption, formattedCaption) }
        is MessageType.Video -> type.content.run { attachment("Video", caption, formattedCaption) }
        is MessageType.Audio -> type.content.run { attachment(if (voice != null) "Voice message" else "Audio", caption, formattedCaption) }
        is MessageType.File -> type.content.run { attachment("File", caption ?: filename, formattedCaption) }
        is MessageType.Gallery -> body(type.content.body, type.content.formatted)
        is MessageType.Location -> "Shared a location"
        is MessageType.Other -> type.body
    }
}
