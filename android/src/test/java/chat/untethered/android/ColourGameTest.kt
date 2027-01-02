package chat.untethered.android

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import java.io.File
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

/** Run with `./gradlew testDebugUnitTest`; no device needed. */
class ColourGameTest {
    @Test
    fun aGameRecordedByTheDesktopGoesTheSameWay() {
        val lines = File("../rust-client/src/colour_game/replay.jsonl").readLines()
        fun state(json: String) = GamePacket.decode("""{"game":$json}""".encodeToByteArray()) as GamePacket.State
        var game = state(lines.first()).game
        var changes = 0
        for ((sent, after) in lines.drop(1).chunked(2)) {
            val step = Json.parseToJsonElement(sent).jsonObject
            val move = GamePacket.decode("""{"move":${step["move"]}}""".encodeToByteArray()) as GamePacket.Move
            // What we send is what the desktop reads, and so is the whole game.
            assertEquals(move, GamePacket.decode(move.encode()))
            val next = game.apply(step.getValue("user").jsonPrimitive.content, move.move)
            assertEquals(after, next?.json()?.toString() ?: "null")
            if (next == null) continue
            assertTrue(next.valid)
            assertEquals(next, state(after).game)
            game = next
            changes++
        }
        assertEquals(Phase.Closed, game.phase)
        assertTrue(changes > 50)
    }

    @Test
    fun theBoardLooksAsOnTheDesktop() {
        assertEquals("A1", Board.name(0))
        assertEquals("P30", Board.name(479))
        assertEquals(1, Board.distance(0, 29))
        assertEquals(1, Board.distance(0, 31))
        assertEquals(3, Board.distance(5, 95))
        // rust-client/src/colour_game/board.rs, COLOURS.
        val colours = listOf(0, 29, 225, 450, 479).map { Board.colour(it) and 0xffffff }
        assertEquals(listOf(0xffd4e0, 0xffd3e8, 0x00a691, 0x6f0037, 0x6b0048), colours)
    }

    @Test
    fun aTapFindsItsColourBothWaysUp() {
        for (upright in listOf(true, false)) for (size in listOf(Size(390f, 640f), Size(844f, 300f), Size(100f, 100f))) {
            val grid = BoardGrid(size, upright)
            for (cell in 0 until Board.CELLS) {
                val at = grid.rect(cell)
                assertEquals(cell, grid.hit(at.center))
                assertTrue(at.left >= 0 && at.top >= 0 && at.right <= size.width + .1f && at.bottom <= size.height + .1f)
            }
            assertNull(grid.hit(Offset(grid.left - 1, grid.top + 1)))
            assertNull(grid.hit(Offset(grid.left + 1, grid.top - 1)))
        }
        // Upright, the letters go across and the numbers down.
        val grid = BoardGrid(Size(390f, 640f), upright = true)
        assertEquals(grid.rect(0).right, grid.rect(Board.COLUMNS).left, .01f)
        assertEquals(grid.rect(0).bottom, grid.rect(1).top, .01f)
    }

    @Test
    fun cluesFollowTheRules() {
        assertEquals("ocean", clue("  ocean ", 0))
        assertNull(clue("deep ocean", 0))
        assertEquals("deep ocean", clue("deep\u00a0 ocean", 1))
        assertNull(clue("a deep ocean", 1))
        assertNull(clue(" ", 1))
        assertNull(clue("oce\u202ean", 0))
        assertNotNull(clue("🎨".repeat(30), 0))
        assertNull(clue("x".repeat(31), 0))
        assertEquals(listOf("A1", "B", "A2", "?"), signs(listOf("Ann", "Bo", "anton", "…")))
        assertEquals("Ann, Bo and Cy", listed(listOf("Ann", "Bo", "Cy")))
    }

    @Test
    fun strangePacketsAreIgnored() {
        val game = Game(7, "a", players = listOf(Player("@a")))
        fun changed(from: String, to: String) =
            GamePacket.decode(GamePacket.State(game).encode().decodeToString().replace(from, to).encodeToByteArray())
        assertNotNull(changed("x", "x"))
        assertNull(changed("\"round\":0", "\"round\":\"0\""))
        assertNull(changed("\"round\":0", "\"round\":-1"))
        assertNull(changed("\"round\":0", "\"round\":0.5"))
        assertNull(changed("\"turns\":1", "\"turns\":256"))
        assertNull(changed("\"lobby\"", "\"party\""))
        assertNull(changed("\"away\":false", "\"away\":\"false\""))
        assertNull(GamePacket.decode("{\"game\":{}}".encodeToByteArray()))
        assertNull(GamePacket.decode("[".repeat(11_000).encodeToByteArray()))
        assertNull(GamePacket.decode(ByteArray(GamePacket.LIMIT + 1) { ' '.code.toByte() }))
        assertFalse(game.copy(giver = 3).valid)
        assertFalse(game.copy(marks = listOf(Guess(0, 0, 480))).valid)
        assertFalse(game.copy(players = List(2) { Player("@a") }).valid)
    }

    /** Clients in a call by identity, as in table.rs. Packets of those in [deaf] get lost, both ways. */
    private class Call(vararg users: String) {
        val clients = sortedMapOf<String, CallGame>()
        var deaf = emptySet<String>()

        init {
            users.forEach(::enter)
            tick()
        }

        fun enter(id: String) { clients[id] = CallGame("@$id") {} }
        fun at(id: String) = clients.getValue(id)
        fun game(id: String) = at(id).table.game

        fun deliver() {
            while (true) {
                val sent = clients.flatMap { (from, client) -> client.table.take().map { from to it } }
                if (sent.isEmpty()) return
                for ((from, packet) in sent) for ((id, client) in clients)
                    if (id != from && (packet.first ?: id) == id && from !in deaf && id !in deaf)
                        client.receive(from, at(from).table.user, packet.second)
            }
        }

        fun tick(times: Int = 1) = repeat(times) {
            for ((id, client) in clients) client.tick(id, (clients - id).mapValues { it.value.table.user })
            deliver()
        }

        fun act(id: String, action: GameAction) {
            at(id).act(action)
            deliver()
        }

        fun clue(id: String): Cell {
            val table = at(id).table
            val target = table.hand.target ?: table.hand.card[0]
            table.choose(target)
            act(id, GameAction.Clue(null))
            return target
        }

        fun guess(id: String, cell: Cell) {
            at(id).pick = cell
            at(id).place()
            deliver()
        }

        fun same(): Game {
            val games = clients.values.map { it.table.game!! }
            assertEquals(1, games.distinctBy { listOf(it.id, it.term, it.revision, it.phase) }.size)
            return games.first()
        }

        fun playing(): Call {
            at(clients.firstKey()).show()
            deliver()
            for (id in clients.keys.drop(1)) act(id, GameAction.Join)
            act(clients.lastKey(), GameAction.Start(1))
            assertEquals(Phase.FirstClue, same().phase)
            return this
        }
    }

    private fun beside(cell: Cell) = (cell + 30) % Board.CELLS

    @Test
    fun aRoundGoesRoundTheCall() {
        val call = Call("a", "b", "c").playing()
        val target = call.clue("a")
        call.guess("b", target)
        // Nobody else can see where, not even in the packets.
        assertNull(call.game("c")!!.marks.single().cell)
        call.guess("c", beside(target))
        assertEquals(Phase.SecondClue, call.same().phase)
        assertNull(call.same().target)
        call.clue("a")
        // The same again is no guess, and doesn't count as one here either.
        call.guess("b", target)
        assertNull(call.at("b").table.hand.guesses[1])
        call.guess("b", beside(target))
        call.guess("c", target)
        assertEquals(Phase.Result, call.same().phase)
        assertEquals(target, call.same().target)
        assertEquals(listOf(4, 5, 5), call.same().players.map { it.points })
        call.act("b", GameAction.Next)
        assertEquals(1, call.same().giver)
        assertNull(call.at("a").table.hand.target)
    }

    @Test
    fun lostPacketsAndAVanishedKeeperAreMadeUpFor() {
        val call = Call("a", "b", "c", "d").playing()
        val target = call.clue("a")
        call.deaf = setOf("b")
        call.guess("b", target)
        assertTrue(call.game("a")!!.marks.isEmpty())
        call.deaf = emptySet()
        call.tick()
        assertEquals(1, call.same().marks.size)
        // b takes over, whose own guess the others hadn't seen.
        call.clients.remove("a")
        call.tick(3)
        assertEquals("b", call.same().keeper)
        assertEquals(1, call.same().giver)
        assertTrue(call.same().players[0].away)
    }

    @Test
    fun aKeeperWhoCallsBackAtOnceFindsTheGameAgain() {
        val call = Call("a", "b", "c").playing()
        call.enter("a")
        call.tick(4)
        assertEquals("b", call.same().keeper)
        assertFalse(call.same().players[0].away)
        call.clue("a")
        assertEquals(Phase.FirstGuess, call.same().phase)
        call.tick(12)
        assertEquals("b", call.same().keeper)
    }

    @Test
    fun theBoardOpensOnlyWhenAsked() {
        val call = Call("a", "b")
        call.at("a").show()
        call.deliver()
        assertTrue(call.at("a").open)
        assertFalse(call.at("b").open)
        call.at("b").dismiss()
        assertEquals(call.same().id, call.at("b").dismissed)
        call.at("b").show()
        call.deliver()
        assertEquals(1, call.same().players.size)
        call.act("b", GameAction.Join)
        call.act("a", GameAction.Close)
        assertFalse(call.at("a").open || call.at("b").open)
        call.tick(5)
        call.at("a").show()
        call.deliver()
        assertFalse("the next invitation asks again", call.at("b").open)
    }
}
