package chat.untethered.android

import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.net.Uri
import android.util.LruCache
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import org.json.JSONObject
import org.matrix.rustcomponents.sdk.Client
import uniffi.ruma_events.stateEventTypeFromString

internal data class RoleAppearance(val name: String, val level: Long, val color: String)

internal data class ExtraProfile(val bio: String, val banner: String?, val accent: String?)

internal class ProfileAppearance(private val client: Client, private val packs: ImagePacks) {
    val me = client.userId()
    private val api = MatrixEndpoint(client)
    private val avatarData =
        object : LruCache<String, ByteArray>(6 * 1024 * 1024) {
            override fun sizeOf(key: String, value: ByteArray) = value.size.coerceAtLeast(64)
        }

    suspend fun profile(user: String): ExtraProfile {
        val profile = api.json("GET", listOf("profile", user))
        return ExtraProfile(
            profile.optString(BIO).take(380),
            profile.optString(BANNER).takeIf { it.startsWith("mxc://") },
            profile.optString(ACCENT).takeIf { color.matches(it) },
        )
    }

    suspend fun fields(): Set<String> {
        val caps =
            api.json("GET", listOf("capabilities"))
                .optJSONObject("capabilities")
                ?.optJSONObject("m.profile_fields") ?: return emptySet()
        if (!caps.optBoolean("enabled")) return emptySet()
        val allowed = caps.optJSONArray("allowed")
        val denied = caps.optJSONArray("disallowed")
        return setOf(BIO, BANNER, ACCENT).filterTo(mutableSetOf()) { key ->
            if (allowed != null) (0 until allowed.length()).any { allowed.optString(it) == key }
            else denied == null || (0 until denied.length()).none { denied.optString(it) == key }
        }
    }

    suspend fun save(field: String, value: String?, image: Uri? = null) {
        require(field in fields())
        val text =
            when (field) {
                BANNER -> image?.let { packs.upload(it).first }
                BIO -> value?.trim()?.also { require(it.codePointCount(0, it.length) <= 190) }
                ACCENT -> value?.trim()?.also { require(it.isEmpty() || color.matches(it)) }
                else -> error("Unknown profile field")
            }?.ifBlank { null }
        val path = listOf("profile", me, field)
        if (text == null) api.json("DELETE", path)
        else api.json("PUT", path, JSONObject().put(field, text))
    }

    suspend fun banner(room: String): String? = matrixIo {
        client.getRoom(room)?.use { r ->
            r.stateEvents(stateEventTypeFromString(BANNER))
                .firstOrNull { it.stateKey == "" }
                ?.let {
                    JSONObject(it.contentJson).optString("url").takeIf { url ->
                        url.startsWith("mxc://")
                    }
                }
        }
    }

    suspend fun canSet(room: String, type: String) = matrixIo {
        client.getRoom(room)?.use { r ->
            r.getPowerLevels().use { it.canOwnUserSendState(stateEventTypeFromString(type)) }
        } == true
    }

    suspend fun setBanner(room: String, uri: Uri?) {
        require(canSet(room, BANNER))
        val body = JSONObject()
        if (uri != null) {
            val (url, info) = packs.upload(uri)
            body.put("url", url).put("info", info)
        }
        api.json("PUT", listOf("rooms", room, "state", BANNER, ""), body)
    }

    suspend fun roles(room: String): List<RoleAppearance> = matrixIo {
        client
            .getRoom(room)
            ?.use { r ->
                val raw =
                    r.stateEvents(stateEventTypeFromString(ROLES)).firstOrNull { it.stateKey == "" }
                        ?: return@use emptyList()
                val roles =
                    JSONObject(raw.contentJson).optJSONObject("roles") ?: return@use emptyList()
                roles
                    .keys()
                    .asSequence()
                    .mapNotNull { key ->
                        val level =
                            key.toLongOrNull()?.takeIf { it in 1..99 && it != 50L }
                                ?: return@mapNotNull null
                        val role = roles.optJSONObject(key) ?: return@mapNotNull null
                        val name =
                            role.optString("name").trim().takeIf(String::isNotEmpty)
                                ?: return@mapNotNull null
                        RoleAppearance(
                            name.take(32),
                            level,
                            role.optString("color").takeIf { color.matches(it) } ?: "#99aab5",
                        )
                    }
                    .sortedByDescending { it.level }
                    .toList()
            }
            .orEmpty()
    }

    suspend fun saveRole(room: String, level: Long, name: String, tint: String) {
        require(
            level in 1..99 &&
                level != 50L &&
                name.trim().length in 1..32 &&
                color.matches(tint) &&
                canSet(room, ROLES)
        )
        val path = listOf("rooms", room, "state", ROLES, "")
        val doc =
            try {
                api.json("GET", path)
            } catch (e: MatrixHttpError) {
                if (e.code == 404) JSONObject() else throw e
            }
        val roles = doc.optJSONObject("roles") ?: JSONObject().also { doc.put("roles", it) }
        val key = level.toString()
        roles.put(
            key,
            (roles.optJSONObject(key) ?: JSONObject()).put("name", name.trim()).put("color", tint),
        )
        api.json("PUT", path, doc)
    }

    /**
     * Profile cards can animate small authenticated avatars. Cap the transfer even when the server
     * omits Content-Length, and keep only compressed data in cache.
     */
    suspend fun animatedAvatar(url: String): AnimatedImageDrawable? = matrixIo {
        val mxc = Uri.parse(url)
        if (mxc.scheme != "mxc" || mxc.authority == null || mxc.pathSegments.size != 1)
            return@matrixIo null
        val bytes =
            avatarData.get(url)
                ?: run {
                    val session = client.session()
                    val base = Uri.parse(session.homeserverUrl)
                    require(base.allowedServer() && base.query == null && base.fragment == null)
                    val target =
                        base
                            .buildUpon()
                            .apply {
                                for (segment in
                                    listOf(
                                        "_matrix",
                                        "client",
                                        "v1",
                                        "media",
                                        "download",
                                        mxc.authority!!,
                                        mxc.pathSegments.single(),
                                    )) appendPath(segment)
                            }
                            .build()
                    val conn = URL(target.toString()).openConnection() as HttpURLConnection
                    try {
                        conn.instanceFollowRedirects = false
                        conn.connectTimeout = 10000
                        conn.readTimeout = 10000
                        conn.setRequestProperty("Authorization", "Bearer ${session.accessToken}")
                        if (conn.responseCode != 200 || conn.contentLengthLong > 1_048_576)
                            return@matrixIo null
                        val out = ByteArrayOutputStream()
                        conn.inputStream.use { input ->
                            val buffer = ByteArray(8192)
                            while (true) {
                                val n = input.read(buffer)
                                if (n < 0) break
                                if (out.size() + n > 1_048_576) return@matrixIo null
                                out.write(buffer, 0, n)
                            }
                        }
                        out.toByteArray().also { avatarData.put(url, it) }
                    } finally {
                        conn.disconnect()
                    }
                }
        ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) {
            decoder,
            info,
            _ ->
            val ratio = (160.0 / maxOf(info.size.width, info.size.height)).coerceAtMost(1.0)
            decoder.setTargetSize(
                (info.size.width * ratio).toInt().coerceAtLeast(1),
                (info.size.height * ratio).toInt().coerceAtLeast(1),
            )
        } as? AnimatedImageDrawable
    }

    companion object {
        const val BANNER = "io.github.koalexbear.untethered.banner"
        const val BIO = "io.github.koalexbear.untethered.bio"
        const val ACCENT = "io.github.koalexbear.untethered.accent"
        const val ROLES = "io.github.koalexbear.untethered.roles"
        val color = Regex("#[0-9a-fA-F]{6}")
    }
}
