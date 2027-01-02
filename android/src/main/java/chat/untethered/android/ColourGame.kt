package chat.untethered.android

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlinx.serialization.json.*

// The colour guessing game's board and rules, as in the desktop app's
// rust-client/src/colour_game (board.rs, rules.rs). Both apps play together,
// so a change here needs the same one there; ColourGameTest replays a game
// that the desktop's rules played.

internal const val GAME_NAME = "Tint Hint"
internal const val GAME_TOPIC = "io.untethered.game.tint.v1"
internal const val MAX_PLAYERS = 10
private const val MAX_TURNS = 3
private const val CLUE_LENGTH = 30

/** A colour's place on the board, row by row from the top left. */
internal typealias Cell = Int

/** 30 hues across, 16 shades from pale to dark. Only a cell's number is ever sent. */
internal object Board {
    const val COLUMNS = 30
    const val ROWS = 16
    const val CELLS = COLUMNS * ROWS

    /** Its row's letter and its column's number. */
    fun name(cell: Cell) = "${'A' + cell / COLUMNS}${cell % COLUMNS + 1}"

    /** Steps between two cells, diagonals counting as one. The board's left and right edges meet. */
    fun distance(a: Cell, b: Cell): Int {
        val across = abs(a % COLUMNS - b % COLUMNS)
        return max(min(across, COLUMNS - across), abs(a / COLUMNS - b / COLUMNS))
    }

    private val colours by lazy { IntArray(CELLS, ::mix) }

    /** The cell's opaque sRGB colour. */
    fun colour(cell: Cell) = colours[cell]

    // OKLCH, whose steps look about equally large to people, as vivid as a
    // screen can show each hue at that lightness.
    private fun mix(cell: Cell): Int {
        val lightness = .91 - .56 * (cell / COLUMNS) / (ROWS - 1)
        val hue = cell % COLUMNS * 2 * PI / COLUMNS
        var low = 0.0
        var high = .4
        repeat(24) {
            val middle = (low + high) / 2
            if (linear(lightness, middle, hue).all { it in 0.0..1.0 }) low = middle
            else high = middle
        }
        return linear(lightness, low, hue).fold(0xff) { colour, v ->
            val light = if (v <= .0031308) 12.92 * v else 1.055 * v.pow(1 / 2.4) - .055
            (colour shl 8) or (light * 255).roundToInt()
        }
    }

    /** OKLCH to linear sRGB (Björn Ottosson's matrices). */
    private fun linear(lightness: Double, chroma: Double, hue: Double): DoubleArray {
        val a = chroma * cos(hue)
        val b = chroma * sin(hue)
        val l = (lightness + .3963377774 * a + .2158037573 * b).pow(3)
        val m = (lightness - .1055613458 * a - .0638541728 * b).pow(3)
        val s = (lightness - .0894841775 * a - 1.291485548 * b).pow(3)
        return doubleArrayOf(
            4.0767416621 * l - 3.3077115913 * m + .2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - .3413193965 * s,
            -.0041960863 * l - .7034186147 * m + 1.707614701 * s,
        )
    }
}

internal enum class Phase(val wire: String) {
    Lobby("lobby"),
    FirstClue("first_clue"),
    FirstGuess("first_guess"),
    SecondClue("second_clue"),
    SecondGuess("second_guess"),
    /** Everyone has guessed: the clue giver's client tells the colour. */
    Reveal("reveal"),
    Result("result"),
    Final("final"),
    Closed("closed");

    /** Which of the two guesses is being made. */
    val guess
        get() = when (this) { FirstGuess -> 0; SecondGuess -> 1; else -> null }

    /** Which of the two clues is awaited. */
    val clue
        get() = when (this) { FirstClue -> 0; SecondClue -> 1; else -> null }

    val playing
        get() = this != Lobby && this != Final && this != Closed
}

internal data class Player(
    val user: String,
    val points: Int = 0,
    /** Rounds this player gave the clues in. */
    val given: Int = 0,
    /** The first round they play in: joining during a round waits for the next. */
    val since: Int = 0,
    /** Left the game or the call. Their points stay, for when they return. */
    val away: Boolean = false,
)

/** A guess. Without a cell it is placed, but not shown while others still guess. */
internal data class Guess(val player: Int, val guess: Int, val cell: Cell?)

internal sealed interface GameAction {
    data object Join : GameAction
    data object Leave : GameAction
    data class Start(val turns: Int) : GameAction
    /** No words: said out loud. */
    data class Clue(val words: String?) : GameAction
    data class Place(val cell: Cell) : GameAction
    data class Target(val cell: Cell) : GameAction
    /** Don't wait any longer for a clue, a guess or the colour. */
    data object Skip : GameAction
    data object Next : GameAction
    data object Again : GameAction
    data object Close : GameAction
}

/** A player's move, made in this round and phase: one that arrives late changes nothing. */
internal data class GameMove(val game: Long, val round: Int, val phase: Phase, val action: GameAction)

/** The clue as everyone sees it, if the rules allow it: one word first, then at most two. */
internal fun clue(words: String, which: Int): String? {
    val parts = words.split { Character.isSpaceChar(it) || it in '\t'..'\r' || it == '\u0085' }
    val text = parts.joinToString(" ")
    val hidden = { c: Char ->
        Character.isISOControl(c) || c in '\u200b'..'\u200f' || c in '\u202a'..'\u202e' || c in '\u2066'..'\u2069'
    }
    return text.takeIf {
        parts.size in 1..which + 1 && it.codePointCount(0, it.length) <= CLUE_LENGTH && it.none(hidden)
    }
}

private fun String.split(at: (Char) -> Boolean): List<String> {
    val parts = mutableListOf(StringBuilder())
    for (c in this) if (at(c)) parts += StringBuilder() else parts.last().append(c)
    return parts.map { it.toString() }.filter { it.isNotEmpty() }
}

/** UTF-8 order, as the desktop compares strings. */
internal fun String.before(other: String): Boolean {
    val a = encodeToByteArray()
    val b = other.encodeToByteArray()
    for (i in 0 until min(a.size, b.size)) if (a[i] != b[i]) return a[i].toUByte() < b[i].toUByte()
    return a.size < b.size
}

/**
 * The game, which one client in the call keeps: it applies everyone's moves and
 * sends the others the whole game after every change.
 */
internal data class Game(
    val id: Long,
    /** The LiveKit identity of the keeper, which alone sends the game. */
    val keeper: String,
    /** Goes up when another client takes over as keeper. */
    val term: Long = 0,
    /** Goes up with every change. */
    val revision: Long = 0,
    val phase: Phase = Phase.Lobby,
    /** Goes up with Play again, whose rounds count from 1 once more. */
    val rematch: Int = 0,
    val round: Int = 0,
    /** How often each player gives the clues. */
    val turns: Int = 1,
    /** The clue giver, in [players]. */
    val giver: Int = 0,
    val players: List<Player> = emptyList(),
    /** Null: said out loud. */
    val clues: List<String?> = emptyList(),
    val marks: List<Guess> = emptyList(),
    val target: Cell? = null,
) {
    fun player(user: String) = players.indexOfFirst { it.user == user }.takeIf { it >= 0 }

    /** The player [user] is now, unless they left. */
    fun active(user: String) = player(user)?.takeIf { !players[it].away }

    val count
        get() = players.count { !it.away }

    fun gives(player: Int) = phase.playing && giver == player

    /** Whether this player guesses in this round. */
    fun guesses(player: Int) =
        phase.playing && !gives(player) && !players[player].away && players[player].since <= round

    fun mark(player: Int, guess: Int) = marks.find { it.player == player && it.guess == guess }

    /** Whether this player can guess that colour: the second guess goes somewhere else than the first. */
    fun free(player: Int, cell: Cell) =
        cell in 0 until Board.CELLS && marks.none { it.player == player && it.cell == cell }

    /** Those whose guess the game waits for. */
    val awaited: List<Int>
        get() {
            val guess = phase.guess ?: return emptyList()
            return players.indices.filter { guesses(it) && mark(it, guess) == null }
        }

    /**
     * What each player got in this round, once the colour is known: 3 for the very colour, 2 next
     * to it, 1 a step further. The clue giver gets 1 for every guess at most a step away.
     */
    val gains: List<Int>
        get() {
            val gains = MutableList(players.size) { 0 }
            for (m in marks) {
                val off = Board.distance(m.cell ?: continue, target ?: break)
                gains[m.player] += max(0, 3 - off)
                if (off <= 1) gains[giver]++
            }
            return gains
        }

    /** The game after [user]'s move, or null if that changes nothing. */
    fun apply(user: String, sent: GameMove): Game? {
        if (sent.game != id || phase == Phase.Closed) return null
        val player = active(user)
        val changed = when {
            player == null -> if (sent.action == GameAction.Join) join(user) else null
            sent.action == GameAction.Leave -> leave(player)
            sent.round == round && sent.phase == phase -> play(player, sent.action)
            else -> null
        }
        return changed?.copy(revision = revision + 1)
    }

    private fun play(player: Int, action: GameAction): Game? {
        val gives = gives(player)
        return when (action) {
            is GameAction.Start ->
                if (phase == Phase.Lobby && count > 1)
                    copy(turns = action.turns.coerceIn(1, MAX_TURNS)).nextRound()
                else null
            is GameAction.Clue -> {
                val which = phase.clue ?: return null
                if (!gives) return null
                val words = action.words?.let { clue(it, which) ?: return null }
                copy(clues = clues + words,
                    phase = if (which == 0) Phase.FirstGuess else Phase.SecondGuess).settle()
            }
            is GameAction.Place -> {
                val guess = phase.guess ?: return null
                if (mark(player, guess) != null || !free(player, action.cell) || !guesses(player)) null
                else copy(marks = marks + Guess(player, guess, action.cell)).settle()
            }
            is GameAction.Target -> {
                if (!gives || phase != Phase.Reveal || action.cell !in 0 until Board.CELLS) return null
                val told = copy(target = action.cell, phase = Phase.Result)
                val gains = told.gains
                told.copy(players = players.mapIndexed { i, p ->
                    p.copy(points = min(p.points + gains[i], 65535))
                })
            }
            GameAction.Skip -> when {
                phase.guess != null -> guessed()
                phase.playing && phase != Phase.Result -> nextRound()
                else -> null
            }
            GameAction.Next -> if (phase == Phase.Result) nextRound() else null
            GameAction.Again ->
                if (phase != Phase.Final) null
                else clear().copy(players = players.filter { !it.away }.map { Player(it.user) },
                    rematch = (rematch + 1) and 0xffff, round = 0, giver = 0, phase = Phase.Lobby)
            GameAction.Close -> copy(phase = Phase.Closed)
            GameAction.Join, GameAction.Leave -> null
        }
    }

    private fun join(user: String): Game? {
        val since = if (phase.playing) round + 1 else 0
        val player = player(user)
        return when {
            player != null -> with(player) { it.copy(away = false, since = since) }
            players.size < MAX_PLAYERS -> copy(players = players + Player(user, since = since))
            else -> null
        }
    }

    private fun with(player: Int, change: (Player) -> Player) =
        copy(players = players.mapIndexed { i, p -> if (i == player) change(p) else p })

    private fun leave(player: Int): Game {
        if (phase == Phase.Lobby) {
            val left = players.filterIndexed { i, _ -> i != player }
            return copy(players = left, phase = if (left.isEmpty()) Phase.Closed else phase)
        }
        val left = with(player) { it.copy(away = true) }
        return when {
            left.count == 0 -> left.copy(phase = Phase.Closed)
            phase.playing && left.count < 2 -> left.copy(phase = Phase.Final)
            gives(player) && phase != Phase.Result -> left.nextRound()
            else -> left.settle()
        }
    }

    /** Players no longer in the call leave the game. */
    fun retain(present: (String) -> Boolean): Game {
        var game = this
        while (game.phase != Phase.Closed) {
            val gone = game.players.indexOfFirst { !it.away && !present(it.user) }
            if (gone < 0) break
            game = game.leave(gone)
        }
        return if (game === this) this else game.copy(revision = revision + 1)
    }

    /** Go on once everyone has guessed. */
    private fun settle() = if (phase.guess != null && awaited.isEmpty()) guessed() else this

    private fun guessed() =
        copy(phase = if (phase == Phase.FirstGuess) Phase.SecondClue else Phase.Reveal)

    private fun clear() = copy(clues = emptyList(), marks = emptyList(), target = null)

    /**
     * The next clue giver is whoever gave the fewest; the game ends when everybody had their turns.
     */
    private fun nextRound(): Game {
        val fresh = clear().copy(round = min(round + 1, 65535))
        val next = players.indices.filter { !players[it].away && players[it].given < turns }
            .minByOrNull { players[it].given }
        return if (next == null || count < 2) fresh.copy(phase = Phase.Final)
        else fresh.with(next) { it.copy(given = it.given + 1) }.copy(giver = next, phase = Phase.FirstClue)
    }

    /** The game as the others may see it: guesses still being made stay with the keeper. */
    fun public() = copy(marks = marks.map { if (it.guess == phase.guess) it.copy(cell = null) else it })

    /**
     * Become the keeper of a game whose keeper is gone. It took the guesses nobody had seen yet with
     * it: their players send them again.
     */
    fun takeOver(keeper: String) =
        copy(keeper = keeper, term = term + 1, revision = revision + 1, marks = marks.filter { it.cell != null })

    /**
     * Whether [other] is a later state of this game, or the one of two games started at once that
     * everyone keeps.
     */
    fun yieldsTo(other: Game): Boolean {
        if (id == other.id) return when {
            term != other.term -> other.term > term
            keeper != other.keeper -> other.keeper.before(keeper)
            else -> other.revision > revision
        }
        fun rank(g: Game) = when (g.phase) { Phase.Closed -> 0; Phase.Final -> 1; Phase.Lobby -> 2; else -> 3 }
        val (theirs, ours) = rank(other) to rank(this)
        return theirs > 0 && (theirs > ours || theirs == ours && other.id < id)
    }

    /** Whether a game from another client makes sense. */
    val valid: Boolean
        get() =
            players.size <= MAX_PLAYERS &&
                (giver in players.indices || phase == Phase.Closed) &&
                turns in 1..MAX_TURNS &&
                players.withIndex().all { (i, p) -> p.user.encodeToByteArray().size <= 255 && player(p.user) == i } &&
                clues.size <= 2 &&
                clues.withIndex().all { (which, words) -> words == null || clue(words, which) == words } &&
                marks.size <= 2 * players.size &&
                marks.all { it.player in players.indices && it.guess < 2 && (it.cell ?: 0) < Board.CELLS } &&
                marks.distinctBy { it.player to it.guess }.size == marks.size &&
                (target ?: 0) < Board.CELLS &&
                (phase != Phase.Result || target != null)

    fun json() = buildJsonObject {
        put("id", id)
        put("keeper", keeper)
        put("term", term)
        put("revision", revision)
        put("phase", phase.wire)
        put("rematch", rematch)
        put("round", round)
        put("turns", turns)
        put("giver", giver)
        putJsonArray("players") {
            for (p in players) addJsonObject {
                put("user", p.user)
                put("points", p.points)
                put("given", p.given)
                put("since", p.since)
                put("away", p.away)
            }
        }
        putJsonArray("clues") { for (words in clues) add(words) }
        putJsonArray("marks") {
            for (m in marks) addJsonObject {
                put("player", m.player)
                put("guess", m.guess)
                put("cell", m.cell)
            }
        }
        put("target", target)
    }
}

/** What clients send each other: the whole game, or a move for its keeper. */
internal sealed interface GamePacket {
    data class State(val game: Game) : GamePacket
    data class Move(val move: GameMove) : GamePacket

    fun encode(): ByteArray = when (this) {
        is State -> buildJsonObject { put("game", game.json()) }
        is Move -> buildJsonObject {
            putJsonObject("move") {
                put("game", move.game)
                put("round", move.round)
                put("phase", move.phase.wire)
                put("action", move.action.json())
            }
        }
    }.toString().encodeToByteArray()

    companion object {
        /** Far above the largest game: ten players with the longest Matrix IDs. */
        const val LIMIT = 12_000

        fun decode(data: ByteArray): GamePacket? {
            if (data.size > LIMIT) return null
            return runCatching {
                val (kind, value) = Json.parseToJsonElement(data.decodeToString(throwOnInvalidSequence = true))
                    .jsonObject.entries.single()
                when (kind) {
                    "game" -> State(value.jsonObject.game())
                    "move" -> Move(value.jsonObject.move())
                    else -> null
                }
            }.getOrNull()
        }

        private fun GameAction.json(): JsonElement = when (this) {
            is GameAction.Start -> buildJsonObject { putJsonObject("start") { put("turns", turns) } }
            is GameAction.Clue -> buildJsonObject { put("clue", words) }
            is GameAction.Place -> buildJsonObject { put("place", cell) }
            is GameAction.Target -> buildJsonObject { put("target", cell) }
            GameAction.Join -> JsonPrimitive("join")
            GameAction.Leave -> JsonPrimitive("leave")
            GameAction.Skip -> JsonPrimitive("skip")
            GameAction.Next -> JsonPrimitive("next")
            GameAction.Again -> JsonPrimitive("again")
            GameAction.Close -> JsonPrimitive("close")
        }

        // As strict as the desktop: whole numbers within their type, no stand-ins.
        private const val BYTE = 0xffL
        private const val SHORT = 0xffffL
        private const val INT = 0xffffffffL

        private fun JsonElement.number(max: Long): Long {
            val value = jsonPrimitive.also { require(!it.isString) }.content.toLong()
            require(value in 0..max)
            return value
        }
        private fun JsonElement.words() = jsonPrimitive.also { require(it.isString) }.content
        private fun JsonObject.number(name: String, max: Long) = getValue(name).number(max)
        private fun JsonObject.small(name: String, max: Long) = number(name, max).toInt()
        private fun JsonObject.phase() = getValue("phase").words().let { name -> Phase.entries.first { it.wire == name } }
        private fun JsonObject.cell(name: String) =
            this[name]?.takeUnless { it is JsonNull }?.number(SHORT)?.toInt()

        private fun JsonObject.game() = Game(
            id = number("id", INT),
            keeper = getValue("keeper").words(),
            term = number("term", INT),
            revision = number("revision", INT),
            phase = phase(),
            rematch = small("rematch", SHORT),
            round = small("round", SHORT),
            turns = small("turns", BYTE),
            giver = small("giver", BYTE),
            players = getValue("players").jsonArray.map {
                val p = it.jsonObject
                Player(p.getValue("user").words(), p.small("points", SHORT), p.small("given", BYTE),
                    p.small("since", SHORT), p.getValue("away").jsonPrimitive.also { b -> require(!b.isString) }.boolean)
            },
            clues = getValue("clues").jsonArray.map { if (it is JsonNull) null else it.words() },
            marks = getValue("marks").jsonArray.map {
                val m = it.jsonObject
                Guess(m.small("player", BYTE), m.small("guess", BYTE), m.cell("cell"))
            },
            target = cell("target"),
        )

        private fun JsonObject.move() = GameMove(
            number("game", INT), small("round", SHORT), phase(), getValue("action").action())

        private fun JsonElement.action(): GameAction {
            if (this !is JsonObject) return when (words()) {
                "join" -> GameAction.Join
                "leave" -> GameAction.Leave
                "skip" -> GameAction.Skip
                "next" -> GameAction.Next
                "again" -> GameAction.Again
                "close" -> GameAction.Close
                else -> error("Unknown action")
            }
            val (name, value) = entries.single()
            return when (name) {
                "start" -> GameAction.Start(value.jsonObject.small("turns", BYTE))
                "clue" -> GameAction.Clue(if (value is JsonNull) null else value.words())
                "place" -> GameAction.Place(value.number(SHORT).toInt())
                "target" -> GameAction.Target(value.number(SHORT).toInt())
                else -> error("Unknown action")
            }
        }
    }
}
