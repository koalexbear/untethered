package chat.untethered.android

import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.callbackFlow
import org.matrix.rustcomponents.sdk.*

internal data class RoomAddress(val id: String, val via: List<String> = emptyList(), val event: String? = null) {
    companion object {
        fun parse(input: String): RoomAddress? {
            val text = input.trim()
            if (text.startsWith('#') || text.startsWith('!')) return RoomAddress(text)
            val entity = parseMatrixEntityFrom(text) ?: return null
            return when (val id = entity.id) {
                is MatrixId.Room -> RoomAddress(id.id, entity.via)
                is MatrixId.RoomAlias -> RoomAddress(id.alias, entity.via)
                is MatrixId.EventOnRoomId -> RoomAddress(id.roomId, entity.via, id.eventId)
                is MatrixId.EventOnRoomAlias -> RoomAddress(id.alias, entity.via, id.eventId)
                is MatrixId.User -> null
            }
        }
    }
}

internal class RoomNavigation(private val client: Client) {
    suspend fun people(query: String): List<UserProfile> = matrixIo {
        client.searchUsers(query, 20u).results.filter { it.userId != client.userId() }
    }

    suspend fun direct(users: List<String>): String = matrixIo {
        require(users.isNotEmpty() && users.size <= 9 && client.userId() !in users)
        val existing = users.singleOrNull()?.let { client.getDmRoom(it) }?.use {
            if (it.membership() == Membership.JOINED && it.isEncrypted()) it.id() else null
        }
        existing ?: client.createRoom(CreateRoomParameters(name = null, isEncrypted = true, isDirect = true,
            visibility = RoomVisibility.Private, preset = RoomPreset.TRUSTED_PRIVATE_CHAT, invite = users))
    }

    suspend fun preview(target: RoomAddress): RoomPreviewInfo = matrixIo {
        (if (target.id.startsWith('#')) client.getRoomPreviewFromRoomAlias(target.id)
        else client.getRoomPreviewFromRoomId(target.id, target.via)).use { it.info() }
    }

    suspend fun join(target: RoomAddress): String = matrixIo {
        client.joinRoomByIdOrAlias(target.id, target.via).use { it.id() }
    }

    suspend fun blocked(): List<String> = matrixIo { client.ignoredUsers() }
    suspend fun block(user: String, enabled: Boolean) = matrixIo {
        require(user != client.userId())
        // The FFI write helpers base edits on the local sync cache, which can lag
        // behind a just-confirmed block. Fetch current account data before modifying it.
        val users = client.ignoredUsers().toMutableSet()
        if (enabled) users.add(user) else users.remove(user)
        val ignored = org.json.JSONObject()
        users.forEach { ignored.put(it, org.json.JSONObject()) }
        client.setAccountData("m.ignored_user_list", org.json.JSONObject().put("ignored_users", ignored).toString())
    }

    fun directory(query: String) = callbackFlow {
        val search = client.roomDirectorySearch()
        val rows = mutableListOf<RoomDescription>()
        val listener = matrixIo { search.results(object : RoomDirectorySearchEntriesListener {
            override fun onUpdate(roomEntriesUpdate: List<RoomDirectorySearchEntryUpdate>) {
                synchronized(rows) {
                    for (d in roomEntriesUpdate) when (d) {
                        is RoomDirectorySearchEntryUpdate.Reset -> { rows.clear(); rows.addAll(d.values) }
                        RoomDirectorySearchEntryUpdate.Clear -> rows.clear()
                        is RoomDirectorySearchEntryUpdate.Append -> rows.addAll(d.values)
                        is RoomDirectorySearchEntryUpdate.PushBack -> rows.add(d.value)
                        is RoomDirectorySearchEntryUpdate.PushFront -> rows.add(0, d.value)
                        RoomDirectorySearchEntryUpdate.PopBack -> rows.removeAt(rows.lastIndex)
                        RoomDirectorySearchEntryUpdate.PopFront -> rows.removeAt(0)
                        is RoomDirectorySearchEntryUpdate.Insert -> rows.add(d.index.toInt(), d.value)
                        is RoomDirectorySearchEntryUpdate.Remove -> rows.removeAt(d.index.toInt())
                        is RoomDirectorySearchEntryUpdate.Set -> rows[d.index.toInt()] = d.value
                        is RoomDirectorySearchEntryUpdate.Truncate -> rows.subList(d.length.toInt(), rows.size).clear()
                    }
                    trySend(rows.toList())
                }
            }
        }) }
        try {
            matrixIo { search.search(query.ifBlank { null }, 50u, null) }
            awaitClose()
        } finally { listener.cancel(); listener.close(); search.close() }
    }
}
