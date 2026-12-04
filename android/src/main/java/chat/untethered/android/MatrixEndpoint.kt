package chat.untethered.android

import android.net.Uri
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.Client
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

/** Client-server endpoints not exposed by this release of the SDK bindings. Only
 * the current SDK session's homeserver receives its access token; never follow redirects. */
internal class MatrixEndpoint(private val client: Client) {
    suspend fun json(method: String, path: List<String>, body: JSONObject? = null,
                     params: Map<String, String> = emptyMap()): JSONObject = matrixIo {
        val session = client.session()
        val base = Uri.parse(session.homeserverUrl)
        require(base.allowedServer() && base.query == null && base.fragment == null)
        val uri = base.buildUpon().apply {
            for (p in listOf("_matrix", "client", "v3") + path) appendPath(p)
            for ((k, v) in params) appendQueryParameter(k, v)
        }.build()
        val conn = URL(uri.toString()).openConnection() as HttpURLConnection
        try {
            conn.requestMethod = method
            conn.instanceFollowRedirects = false
            conn.connectTimeout = 12_000; conn.readTimeout = 20_000
            conn.setRequestProperty("Authorization", "Bearer ${session.accessToken}")
            if (body != null) {
                conn.doOutput = true
                conn.setRequestProperty("Content-Type", "application/json")
                conn.outputStream.use { it.write(body.toString().toByteArray()) }
            }
            if (conn.responseCode !in 200..299) {
                val code = conn.responseCode
                val challenge = if (code == 401) conn.errorStream?.bufferedReader()?.use {
                    runCatching { JSONObject(it.readText()) }.getOrNull()
                } else null
                throw MatrixHttpError(code, challenge)
            }
            conn.inputStream.bufferedReader().use { JSONObject(it.readText()) }
        } finally { conn.disconnect() }
    }
}
internal class MatrixHttpError(val code: Int, val challenge: JSONObject? = null) : IOException("Homeserver returned HTTP $code")
