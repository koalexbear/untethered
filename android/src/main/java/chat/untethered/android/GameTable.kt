package chat.untethered.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.security.SecureRandom

/** What this phone alone knows about a round. */
internal data class Hand(
    /** The colours the clue giver chooses from. */
    val card: List<Cell> = emptyList(),
    val target: Cell? = null,
    /**
     * The clue came from this phone, so it is the one to tell the colour: the same person's other
     * device drew other cards.
     */
    val told: Boolean = false,
    /** Our guesses, which the keeper hides from everyone until all are in. */
    val guesses: List<Cell?> = listOf(null, null),
)

/**
 * This phone's seat at the game, as the desktop's rust-client/src/colour_game/table.rs: what it
 * knows, what it alone knows, and what it still has to tell the others. Used on the main thread.
 *
 * Packets can get lost (someone joins the call, or reconnects), so nothing depends on a single one.
 * The keeper sends the whole game after each change and with every tick. The others send their move
 * to the keeper until the game shows it.
 */
internal class GameTable(val user: String, private val wake: () -> Unit = {}) {
    private var held by mutableStateOf<Game?>(null)

    /** The game going on in this call. */
    val game get() = held?.takeIf { it.phase != Phase.Closed }

    var hand by mutableStateOf(Hand())
        private set

    /** Our LiveKit identity, once connected. */
    private var identity by mutableStateOf<String?>(null)
    val connected get() = identity != null

    /** The round [hand] belongs to. */
    private var dealt: Triple<Long, Int, Int>? = null

    /** We take part, so return to the game after an outage. */
    private var seated = false

    /** Our last move, until the game shows it. */
    private var wish: GameMove? = null
    private var due = false
    private var missing = emptyMap<String, Int>()

    /** Ticks since the keeper last sent the game. */
    private var silent = 0
    private var farewells = 0

    private val keeps get() = held != null && held?.keeper == identity

    private fun wakeIfDue() { if (due) wake() }

    /** Invite the call to a game, unless there is one. */
    fun start() {
        val identity = identity
        if (identity == null || game != null) return
        held = Game(random.nextInt().toLong() and 0xffffffffL, identity, players = listOf(Player(user)))
        seated = true
        wish = null
        changed()
        wakeIfDue()
    }

    /** The clue giver's colour, from their card. */
    fun choose(cell: Cell) {
        if (cell in hand.card) hand = hand.copy(target = cell)
    }

    fun act(action: GameAction) {
        val game = game ?: return
        when (action) {
            GameAction.Join -> {
                seated = true
                wish = null
            }
            is GameAction.Place -> {
                // One the game would refuse must not count as our guess.
                val free = game.active(user)?.let { game.free(it, action.cell) } == true
                val guess = game.phase.guess
                if (free && guess != null && hand.guesses[guess] == null)
                    hand = hand.copy(guesses = hand.guesses.mapIndexed { i, c -> if (i == guess) action.cell else c })
            }
            else -> {
                if (action == GameAction.Leave) seated = false
                if (action is GameAction.Clue) {
                    if (hand.target == null) return
                    hand = hand.copy(told = true)
                }
                wish = GameMove(game.id, game.round, game.phase, action)
            }
        }
        settle()
        due = true
        wakeIfDue()
    }

    /** The moves the game doesn't show yet. */
    private fun moves(): List<GameMove> {
        val game = game ?: return emptyList()
        val me = game.active(user)
        val actions = mutableListOf<GameAction>()
        if (me == null) {
            if (seated) actions += GameAction.Join
        } else {
            val guess = game.phase.guess
            if (guess != null && game.guesses(me) && game.mark(me, guess) == null)
                hand.guesses[guess]?.let { actions += GameAction.Place(it) }
            if (game.phase == Phase.Reveal && game.gives(me) && hand.told)
                hand.target?.let { actions += GameAction.Target(it) }
        }
        return listOfNotNull(wish) + actions.map { GameMove(game.id, game.round, game.phase, it) }
    }

    /**
     * As the keeper, make our own moves at once. Each can lead to another: the last guess to the
     * reveal of our colour.
     */
    private fun settle() {
        fit()
        while (keeps) {
            val before = held
            for (move in moves()) held = held?.apply(user, move) ?: held
            if (held === before) return
            changed()
        }
    }

    /** The game changed: bring what belongs to it along. */
    private fun changed() {
        due = true
        fit()
    }

    private fun fit() {
        val game = held ?: return
        val round = Triple(game.id, game.rematch, game.round)
        if (dealt != round) {
            dealt = round
            hand = Hand(draw())
        }
        wish?.let {
            val gone = if (it.action == GameAction.Leave) game.active(user) == null
            else it.round != game.round || it.phase != game.phase
            if (gone || it.game != game.id) wish = null
        }
        if (game.phase == Phase.Closed) seated = false
    }

    /** A packet from [from], a client of [author]. */
    fun receive(from: String, author: String, payload: ByteArray) {
        when (val packet = GamePacket.decode(payload)) {
            is GamePacket.Move -> {
                if (!keeps) return
                held = held?.apply(author, packet.move) ?: return
                changed()
                settle()
            }
            is GamePacket.State -> {
                val theirs = packet.game
                if (theirs.keeper != from || !theirs.valid) return
                val ours = held
                if (from == ours?.keeper) silent = 0
                if (if (ours != null) !ours.yieldsTo(theirs) else theirs.phase == Phase.Closed) return
                // Of two games started at once, ours was the one to go:
                // we take part in the other instead.
                if (ours != null && ours.id != theirs.id && (ours.phase == Phase.Final || ours.phase == Phase.Closed))
                    seated = false
                held = theirs
                silent = 0
                fit()
                due = due || moves().isNotEmpty()
            }
            null -> return
        }
        wakeIfDue()
    }

    /** Every few seconds while connected, as [identity], with the others in the call by identity. */
    fun tick(identity: String, others: Map<String, String>) {
        val before = this.identity
        this.identity = identity
        var game = held ?: return
        if (before == game.keeper && before != identity) game = game.takeOver(identity)

        fun present(user: String) = user == this.user || others.containsValue(user)
        val absent = game.players.filter { !it.away && !present(it.user) }.map { it.user } +
            listOfNotNull(game.keeper.takeIf { it != identity && it !in others })
        missing = absent.associateWith { (missing[it] ?: 0) + 1 }
        fun gone(id: String) = (missing[id] ?: 0) >= GONE
        // A keeper that hangs up and calls back at once never seems to leave,
        // but it no longer has the game.
        silent = if (game.keeper == identity) 0 else silent + 1
        val mute = silent >= SILENT

        if (game.keeper != identity && (gone(game.keeper) || mute)) {
            // The first player still here takes over, on one of their devices.
            val former = others[game.keeper].takeIf { mute }
            val heir = game.players.find { !it.away && present(it.user) && it.user != former }
            if (heir == null || game.phase == Phase.Closed) {
                held = null
                return
            }
            if (heir.user == user && others.none { (id, owner) -> owner == user && id.before(identity) })
                game = game.takeOver(identity)
        }
        held = game
        if (game.keeper == identity) {
            if (game.phase == Phase.Closed && ++farewells > FAREWELLS) {
                farewells = 0
                held = null
                return
            }
            held = game.retain { !gone(it) }
            due = true
            settle()
        } else due = due || moves().isNotEmpty()
        wakeIfDue()
    }

    /** What to send now: to one client, or to everyone in the call. */
    fun take(): List<Pair<String?, ByteArray>> {
        if (!due) return emptyList()
        due = false
        val game = held ?: return emptyList()
        if (keeps) return listOf(null to GamePacket.State(game.public()).encode())
        return moves().map { game.keeper to GamePacket.Move(it).encode() }
    }

    companion object {
        /** Ticks without someone's call membership before they are gone: it changes while they reconnect. */
        private const val GONE = 2
        /** Ticks without a word from the keeper, which sends the game with each. */
        private const val SILENT = 4
        /** How often a closed game is still announced. */
        private const val FAREWELLS = 3
        private val random = SecureRandom()

        /** Four colours that don't look alike. */
        private fun draw(): List<Cell> {
            val card = mutableListOf<Cell>()
            while (card.size < 4) {
                val cell = random.nextInt(Board.CELLS)
                if (card.all { Board.distance(it, cell) > 3 }) card += cell
            }
            return card
        }
    }
}

/** The game in one call, and how this phone shows it. */
internal class CallGame(user: String, wake: () -> Unit) {
    val table = GameTable(user, wake)

    /** The board is on the screen. */
    var open by mutableStateOf(false)
        private set

    /** The game whose invitation was put away. */
    var dismissed by mutableStateOf<Long?>(null)
        private set

    /** The clue being written. */
    var clue by mutableStateOf("")

    /** The colour picked on the board, not yet placed. */
    var pick by mutableStateOf<Cell?>(null)

    /** Show the board, inviting the call to a game if there is none. */
    fun show() {
        table.start()
        open = table.game != null
        dismissed = null
    }

    fun hide() { open = false }

    fun dismiss() { dismissed = table.game?.id }

    /** Give the clue: as written, or said out loud. */
    fun tell(aloud: Boolean) {
        val which = table.game?.phase?.clue ?: return
        val words = clue(clue, which)
        if (!aloud && words == null) return
        clue = ""
        table.act(GameAction.Clue(words.takeUnless { aloud }))
    }

    fun place() {
        val cell = pick ?: return
        pick = null
        table.act(GameAction.Place(cell))
    }

    fun receive(from: String, author: String, payload: ByteArray) {
        table.receive(from, author, payload)
        // The next invitation asks again rather than opening the board.
        if (table.game == null) open = false
    }

    fun tick(identity: String, others: Map<String, String>) {
        table.tick(identity, others)
        if (table.game == null) open = false
    }

    fun act(action: GameAction) {
        table.act(action)
        if (table.game == null || action == GameAction.Close) open = false
    }
}
