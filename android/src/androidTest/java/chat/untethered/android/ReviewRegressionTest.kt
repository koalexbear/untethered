package chat.untethered.android

import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.snapshotFlow
import androidx.lifecycle.ViewModelProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ReviewRegressionTest {
    @Test fun liveKitMediaEndpointsPreserveTheRouteAndRequireTls() {
        assertEquals("wss://calls.example.org/path?x=1", mediaUrl("https://calls.example.org/path?x=1", false))
        assertEquals("wss://calls.example.org", mediaUrl("wss://calls.example.org", false))
        assertTrue(runCatching { mediaUrl("ws://calls.example.org", false) }.isFailure)
        assertTrue(runCatching { mediaUrl("https://user@calls.example.org", false) }.isFailure)
        assertTrue(runCatching { mediaUrl("file:///example", true) }.isFailure)
        assertTrue(runCatching { mediaUrl("ws://127.0.0.1:7880", false) }.isFailure)
        assertEquals("ws://127.0.0.1:7880", mediaUrl("http://127.0.0.1:7880", true))
    }

    // Opt in on a disposable test.invalid session with -e roomId ... -e replyId ...
    // -e threadRoot ... . Simulate a tap before the push worker has resolved the event.
    @Test fun idOnlyAlertFindsThreadReply() {
        val args = InstrumentationRegistry.getArguments()
        val room = args.getString("roomId")
        val reply = args.getString("replyId")
        val root = args.getString("threadRoot")
        assumeTrue("Set roomId, replyId and threadRoot for a local thread", room != null && reply != null && root != null)
        val runner = InstrumentationRegistry.getInstrumentation()
        val app = runner.targetContext.applicationContext as Untethered
        val client = runBlocking { checkNotNull(app.account.restore()) }
        check(client.userId().endsWith(":test.invalid"))
        check(Uri.parse(client.session().homeserverUrl).host in setOf("127.0.0.1", "localhost"))
        val intent = Intent(app, MainActivity::class.java).setAction(MatrixPush.OPEN_ROOM)
            .setData(Uri.fromParts("room", room, null)).putExtra("profile", app.account.profile)
            .putExtra("event", reply).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val activity = runner.startActivitySync(intent) as MainActivity
        try {
            runBlocking(Dispatchers.Main) {
                val chat = ViewModelProvider(activity)[ChatModel::class.java]
                withTimeout(20_000) {
                    snapshotFlow {
                        chat.threadRoot == root && chat.scrollTarget == null && chat.lines.any { it.eventId == reply }
                    }.first { it }
                }
                assertEquals("$room/thread/$root", chat.transferKey)
                chat.present()
                assertEquals(root, chat.threadRoot)
            }
        } finally {
            runner.runOnMainSync { activity.finish() }
        }
    }
}
