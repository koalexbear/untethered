package chat.untethered.android

import com.google.protobuf.ByteString
import io.livekit.android.room.Room
import livekit.LivekitModels

// In LiveKit 2.31 publishData puts the recipients inside UserPacket, which
// the SFU cannot inspect after encryption. Its send path also falls back to
// the original UserPacket if encryption fails. Give the engine only ciphertext
// and address the *outer* packet, as the Rust client does.
@Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")
internal suspend fun Room.publishMark(packet: MarkPacket, recipients: List<String>): Boolean {
    if (recipients.isEmpty() || state != Room.State.CONNECTED) return false
    val manager = e2eeManager?.takeIf { it.enabled } ?: return false
    val user =
        LivekitModels.UserPacket.newBuilder()
            .setParticipantSid(localParticipant.sid.value)
            .setTopic(MARK_TOPIC)
            .setPayload(ByteString.copyFrom(packet.encode()))
    val payload = LivekitModels.EncryptedPacketPayload.newBuilder().setUser(user).build()
    val encrypted = manager.encrypt(payload.toByteArray()) ?: return false
    val envelope =
        LivekitModels.EncryptedPacket.newBuilder()
            .setEncryptionType(LivekitModels.Encryption.Type.GCM)
            .setKeyIndex(encrypted.keyIndex)
            .setIv(ByteString.copyFrom(encrypted.iv))
            .setEncryptedValue(ByteString.copyFrom(encrypted.payload))
    val lossy = (packet.mark as? ShareMark.Line)?.laser == true
    val kind =
        if (lossy) LivekitModels.DataPacket.Kind.LOSSY else LivekitModels.DataPacket.Kind.RELIABLE
    return engine
        .sendData(
            LivekitModels.DataPacket.newBuilder()
                .setKind(kind)
                .addAllDestinationIdentities(recipients)
                .setEncryptedPacket(envelope)
                .build()
        )
        .isSuccess
}
