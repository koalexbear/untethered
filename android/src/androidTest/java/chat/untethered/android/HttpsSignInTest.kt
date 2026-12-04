package chat.untethered.android

import android.content.Intent
import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class HttpsSignInTest {
    // Opt in: contacts a real OAuth homeserver and requests a public client registration.
    // No browser, credentials, or change to the user's current Matrix session.
    @Test fun resolvesPublicLoginAndRoutesCallback() {
        val server = InstrumentationRegistry.getArguments().getString("oauthHomeserver").orEmpty()
        assumeTrue("Set oauthHomeserver to test real HTTPS discovery", server.isNotBlank())
        val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as Untethered
        runBlocking(Dispatchers.Main) {
            val attempt = app.account.begin("https://$server")
            try {
                val url = Uri.parse(ChatModel.oauthLoginUrl(attempt.client))
                assertEquals("https", url.scheme)
                assertFalse(url.getQueryParameter("state").isNullOrEmpty())
                val callback = Uri.parse(requireNotNull(url.getQueryParameter("redirect_uri")))
                val intent = Intent(Intent.ACTION_VIEW, callback)
                    .addCategory(Intent.CATEGORY_BROWSABLE).setPackage(app.packageName)
                assertEquals(MainActivity::class.java.name, intent.resolveActivity(app.packageManager)?.className)
            } finally { app.account.discard(attempt) }
        }
    }
}
