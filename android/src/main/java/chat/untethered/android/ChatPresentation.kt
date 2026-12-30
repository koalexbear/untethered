package chat.untethered.android

import kotlinx.coroutines.CancellationException
import org.matrix.rustcomponents.sdk.*
import uniffi.matrix_sdk_base.EncryptionState

internal data class Channel(
    val id: String, val name: String, val direct: Boolean = false, val avatar: String? = null,
    val preview: String = "", val time: Long = 0, val unread: ULong = 0u,
    val mentions: ULong = 0u, val markedUnread: Boolean = false,
    val encryption: EncryptionState = EncryptionState.UNKNOWN, val canRedactOthers: Boolean = false,
    val invited: Boolean = false, val space: Boolean = false, val inviter: String? = null,
    val alias: String? = null, val readMarker: String? = null, val successor: String? = null, val predecessor: String? = null,
    val voice: Boolean = false, val pins: List<String> = emptyList(), val canPin: Boolean = false,
    val rights: RoomRights = RoomRights.from(null, true), val hasCall: Boolean = false,
    val peerIds: List<String> = emptyList(), val memberCount: ULong = 0u,
    val callParticipants: List<String> = emptyList(),
) {
    val hasUnread get() = markedUnread || unread > 0u || mentions > 0u
    val kind get() = when {
        direct && (memberCount > 2u || peerIds.size > 1) -> "Group DM"
        direct -> "Direct message"
        voice -> "Voice channel"
        else -> "Room"
    }
    fun matches(query: String) = name.contains(query, true) || alias?.contains(query, true) == true ||
        peerIds.any { it.contains(query, true) } || id.contains(query, true)
}

internal data class Quote(val name: String, val body: String, val eventId: String)
internal data class ReactionCount(val key: String, val count: Int, val mine: Boolean)
internal data class ChatLine(
    val id: String, val eventId: String?, val canReply: Boolean, val sender: String, val name: String, val avatar: String?,
    val time: Long, val text: String, val media: ReceivedMedia?, val quote: Quote?, val failed: Boolean,
    val editable: Boolean, val edited: Boolean, val forwardable: Boolean, val reactions: List<ReactionCount>,
    val html: String?, val poll: PollCard?, val threadReplies: ULong, val sourceRoom: String = "",
    /** [text] is the app's own words, not the sender's. */
    val unreadable: Boolean = false
) {
    val previewText get() = if (html?.contains("data-mx-spoiler", true) == true) "[Spoiler]" else text
}

private fun ProfileDetails.name(sender: String): String {
    val ready = this as? ProfileDetails.Ready
    return if (ready?.displayNameAmbiguous == true) sender
    else ready?.displayName ?: sender.removePrefix("@").substringBefore(':')
}

internal fun TimelineItemContent.messageText(): String? = when (val kind = (this as? TimelineItemContent.MsgLike)?.content?.kind) {
    is MsgLikeKind.Message -> kind.content.body
    is MsgLikeKind.Sticker -> kind.body
    is MsgLikeKind.Poll -> kind.question
    is MsgLikeKind.UnableToDecrypt -> "Waiting for encryption keys…"
    else -> null
}

private fun MessageContent.richBody(): String? = when (val type = msgType) {
    is MessageType.Text -> type.content.formatted
    is MessageType.Emote -> type.content.formatted
    is MessageType.Notice -> type.content.formatted
    else -> null
}?.takeIf { it.format == MessageFormat.Html }?.body

internal fun TimelineItemContent.previewText(): String? {
    val message = ((this as? TimelineItemContent.MsgLike)?.content?.kind as? MsgLikeKind.Message)?.content
    return if (message?.richBody()?.contains("data-mx-spoiler", true) == true) "[Spoiler]" else messageText()
}

internal fun TimelineItem.line(myId: String): ChatLine? = use {
    val e = it.asEvent() ?: return null
    try {
        val text = e.content.messageText() ?: return null
        val reply = (e.content as? TimelineItemContent.MsgLike)?.content?.inReplyTo
        val quote = reply?.event()?.let { detail ->
            try {
                if (detail is EmbeddedEventDetails.Ready)
                    Quote(detail.senderProfile.name(detail.sender), detail.content.previewText().orEmpty(), reply.eventId())
                else Quote("Reply", "Earlier message", reply.eventId())
            } finally { detail.destroy() }
        }
        val eventId = (e.eventOrTransactionId as? EventOrTransactionId.EventId)?.eventId
        val like = (e.content as? TimelineItemContent.MsgLike)?.content
        val message = (like?.kind as? MsgLikeKind.Message)?.content
        val media = message?.msgType?.receivedMedia() ?: (like?.kind as? MsgLikeKind.Sticker)?.let { s ->
            ReceivedMedia(s.source.toJson(),s.body,s.info.mimetype,s.info.size,true,
                s.info.thumbnailSource?.toJson(),s.info.width,s.info.height,s.info.isAnimated==true || s.info.mimetype=="image/gif")
        }
        ChatLine(it.uniqueId().id, eventId, eventId != null && e.canBeRepliedTo, e.sender, e.senderProfile.name(e.sender),
            (e.senderProfile as? ProfileDetails.Ready)?.avatarUrl, e.timestamp.toLong(), text, media, quote,
            e.localSendState is EventSendState.SendingFailed, e.isEditable && media == null,
            message?.isEdited == true, message != null,
            e.reactions.map { r -> ReactionCount(r.key, r.senders.size, r.senders.any { it.senderId == myId }) },
            message?.richBody(), (like?.kind as? MsgLikeKind.Poll)?.let { p ->
                PollCard(p.question, p.answers.map { a -> PollOption(a.id, a.text, p.votes[a.id].orEmpty().size, myId in p.votes[a.id].orEmpty()) },
                    p.kind == PollKind.UNDISCLOSED, p.endTime != null, p.maxSelections.toInt())
            }, like?.threadSummary?.numReplies() ?: 0u, unreadable = like?.kind is MsgLikeKind.UnableToDecrypt)
    } finally { e.destroy() }
}

internal suspend fun Room.channel(knownVoice: Boolean?): Channel? {
    if (membership() !in listOf(Membership.JOINED, Membership.INVITED)) return null
    val info = roomInfo()
    try {
        val direct = info.isDirect || info.isDm
        val peers = if (!direct) emptyList() else {
            val me = ownUserId()
            info.heroes.map { it.userId }.filterNot { it == me }.ifEmpty {
                // Named DMs don't always have heroes. Only consult already synced members.
                try {
                    activeHumanMemberIdsNoSync().filterNot { it == me }.take(9)
                } catch (e: CancellationException) {
                    throw e
                } catch (_: ClientException) {
                    emptyList()
                }
            }
        }
        // Only the first three names are displayed in the room list. Keep
        // each user counted even if two people have the same display name.
        val participants = info.activeRoomCallParticipants.distinct().mapIndexed { i, user ->
            if (i >= 3) user else try {
                memberDisplayName(user)?.takeIf(String::isNotBlank) ?: user
            } catch (e: CancellationException) { throw e } catch (_: ClientException) { user }
        }
        val base = Channel(info.id, info.displayName ?: displayName() ?: info.id, direct,
            info.avatarUrl ?: info.heroes.singleOrNull()?.avatarUrl?.takeIf { direct },
            peerIds = peers, memberCount = info.activeMembersCount,
            unread = maxOf(info.numUnreadMessages, info.notificationCount),
            mentions = maxOf(info.numUnreadMentions, info.highlightCount), markedUnread = info.isMarkedUnread,
            encryption = info.encryptionState, canRedactOthers = info.powerLevels?.canOwnUserRedactOther() == true,
            invited = info.membership == Membership.INVITED, space = info.isSpace, inviter = info.inviter?.userId,
            alias = info.canonicalAlias, readMarker = info.fullyReadEventId, successor = info.successorRoom?.roomId,
            predecessor = predecessorRoom()?.roomId, pins = info.pinnedEventIds,
            rights = RoomRights.from(info.powerLevels, info.encryptionState != EncryptionState.NOT_ENCRYPTED),
            hasCall = info.hasRoomCall, callParticipants = participants,
            canPin = info.powerLevels?.canOwnUserPinUnpin() == true, voice = knownVoice ?: (!info.isSpace &&
                stateEvents(uniffi.ruma_events.StateEventType.RoomCreate).any {
                    org.json.JSONObject(it.contentJson).optString("type") == "org.matrix.msc3417.call"
                }))
        if (base.space || base.invited) return base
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
    val text = content.previewText()?.replace('\n', ' ').orEmpty()
    val prefix = if (own) "You: " else if (direct) "" else "$sender: "
    return copy(time = stamp.toLong(), preview = if (text.isBlank()) "" else prefix + text)
}
