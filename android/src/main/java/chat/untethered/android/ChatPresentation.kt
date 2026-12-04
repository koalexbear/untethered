package chat.untethered.android

import org.matrix.rustcomponents.sdk.*

internal data class Channel(
    val id: String, val name: String, val direct: Boolean = false, val avatar: String? = null,
    val preview: String = "", val time: Long = 0, val unread: ULong = 0u,
    val mentions: ULong = 0u, val markedUnread: Boolean = false
) {
    val hasUnread get() = markedUnread || unread > 0u || mentions > 0u
}

internal data class Quote(val name: String, val body: String)
internal data class ChatLine(
    val id: String, val eventId: String?, val canReply: Boolean, val sender: String, val name: String, val avatar: String?,
    val time: Long, val text: String, val fileName: String?, val quote: Quote?, val failed: Boolean
)

private fun ProfileDetails.name(sender: String): String {
    val ready = this as? ProfileDetails.Ready
    return if (ready?.displayNameAmbiguous == true) sender
    else ready?.displayName ?: sender.removePrefix("@").substringBefore(':')
}

private fun TimelineItemContent.messageText(): String? = when (val kind = (this as? TimelineItemContent.MsgLike)?.content?.kind) {
    is MsgLikeKind.Message -> kind.content.body
    is MsgLikeKind.Sticker -> kind.body
    is MsgLikeKind.Poll -> kind.question
    is MsgLikeKind.UnableToDecrypt -> "Waiting for encryption keys…"
    else -> null
}

internal fun TimelineItem.line(): ChatLine? = use {
    val e = it.asEvent() ?: return null
    try {
        val text = e.content.messageText() ?: return null
        val reply = (e.content as? TimelineItemContent.MsgLike)?.content?.inReplyTo
        val quote = reply?.event()?.let { detail ->
            try {
                if (detail is EmbeddedEventDetails.Ready)
                    Quote(detail.senderProfile.name(detail.sender), detail.content.messageText().orEmpty())
                else Quote("Reply", "Earlier message")
            } finally { detail.destroy() }
        }
        val eventId = (e.eventOrTransactionId as? EventOrTransactionId.EventId)?.eventId
        val message = ((e.content as? TimelineItemContent.MsgLike)?.content?.kind as? MsgLikeKind.Message)?.content
        val fileName = (message?.msgType as? MessageType.File)?.content?.filename
        ChatLine(it.uniqueId().id, eventId, eventId != null && e.canBeRepliedTo, e.sender, e.senderProfile.name(e.sender),
            (e.senderProfile as? ProfileDetails.Ready)?.avatarUrl, e.timestamp.toLong(), text, fileName, quote,
            e.localSendState is EventSendState.SendingFailed)
    } finally { e.destroy() }
}

internal suspend fun Room.channel(): Channel? {
    if (membership() != Membership.JOINED || isSpace()) return null
    val info = roomInfo()
    try {
        val direct = info.isDirect || info.isDm
        val base = Channel(info.id, info.displayName ?: displayName() ?: info.id, direct,
            info.avatarUrl ?: info.heroes.singleOrNull()?.avatarUrl?.takeIf { direct },
            unread = maxOf(info.numUnreadMessages, info.notificationCount),
            mentions = maxOf(info.numUnreadMentions, info.highlightCount), markedUnread = info.isMarkedUnread)
        val latest = latestEvent()
        try {
            return when (latest) {
                is LatestEventValue.Remote -> base.withPreview(latest.timestamp, latest.profile.name(latest.sender), latest.isOwn, latest.content)
                is LatestEventValue.Local -> base.withPreview(latest.timestamp, "You", true, latest.content)
                else -> base
            }
        } finally { latest.destroy() }
    } finally { info.destroy() }
}

private fun Channel.withPreview(stamp: ULong, sender: String, own: Boolean, content: TimelineItemContent): Channel {
    val text = content.messageText()?.replace('\n', ' ').orEmpty()
    val prefix = if (own) "You: " else if (direct) "" else "$sender: "
    return copy(time = stamp.toLong(), preview = if (text.isBlank()) "" else prefix + text)
}
