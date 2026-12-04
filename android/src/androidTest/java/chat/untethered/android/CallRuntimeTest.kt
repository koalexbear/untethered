package chat.untethered.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import com.google.crypto.tink.apps.fixed_webpush.WebPushHybridDecrypt
import com.google.crypto.tink.apps.fixed_webpush.WebPushHybridEncrypt
import com.google.protobuf.Timestamp
import java.security.KeyPairGenerator
import java.security.SecureRandom
import java.security.interfaces.ECPrivateKey
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import livekit.LivekitMetrics
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class CallRuntimeTest {
    // Both protobuf runtimes compile, but Android rejects LiveKit's generated
    // Timestamp bytecode with desktop Tink's full runtime when media starts.
    @Test
    fun liveKitMetricsAndUnifiedPushWorkInTheSameProcess() {
        val metrics =
            LivekitMetrics.MetricsBatch.newBuilder()
                .mergeNormalizedTimestamp(Timestamp.newBuilder().setSeconds(42).build())
                .build()
        assertEquals(
            42L,
            LivekitMetrics.MetricsBatch.parseFrom(metrics.toByteArray()).normalizedTimestamp.seconds,
        )

        val pair =
            KeyPairGenerator.getInstance("EC")
                .apply { initialize(ECGenParameterSpec("secp256r1")) }
                .generateKeyPair()
        val auth = ByteArray(16).also { SecureRandom().nextBytes(it) }
        val sender =
            WebPushHybridEncrypt.Builder()
                .withRecipientPublicKey(pair.public as ECPublicKey)
                .withAuthSecret(auth)
                .build()
        val receiver =
            WebPushHybridDecrypt.Builder()
                .withRecipientPublicKey(pair.public as ECPublicKey)
                .withRecipientPrivateKey(pair.private as ECPrivateKey)
                .withAuthSecret(auth)
                .build()
        val payload = "push after a call".toByteArray()
        assertArrayEquals(payload, receiver.decrypt(sender.encrypt(payload, null), null))
    }
}
