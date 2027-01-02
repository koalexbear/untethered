package chat.untethered.android

import android.content.res.Configuration
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat

/**
 * The short sign of each player's guesses: their initial, numbered where two share it. The same on
 * everyone's board, so it comes from our own name too.
 */
internal fun signs(names: List<String>): List<String> {
    val initials = names.map { name ->
        val first = name.codePoints().filter(Character::isLetterOrDigit).findFirst()
        if (first.isPresent) String(Character.toChars(first.asInt)).uppercase() else "?"
    }
    return initials.mapIndexed { i, sign ->
        if (initials.count { it == sign } == 1) sign else sign + (initials.take(i).count { it == sign } + 1)
    }
}

/** "Ann", "Ann and Bo", "Ann, Bo and Cy". */
internal fun listed(names: List<String>) =
    if (names.size < 2) names.firstOrNull().orEmpty()
    else names.dropLast(1).joinToString(", ") + " and " + names.last()

private fun points(count: Int) = if (count == 1) "1 point" else "$count points"

private class Scene(call: AndroidCall, val game: Game) {
    val seat = call.game
    val hand = seat.table.hand
    private val own = game.player(seat.table.user)

    /** Us, while we play. */
    val me = game.active(seat.table.user)
    private val real = game.players.map { call.name(it.user) }
    val signs = signs(real)
    val names = real.mapIndexed { i, name -> if (i == own) "You" else name }
    val gives = me != null && game.gives(me)

    /** Which guess we still have to make. */
    val turn = game.phase.guess?.takeIf { me != null && me in game.awaited && hand.guesses[it] == null }

    /** Our first guess of this round, which the second can't repeat. */
    val used = me?.let { game.mark(it, 0)?.cell } ?: hand.guesses[0]
    val pick = seat.pick?.takeIf { it != used }

    /** How many rounds there will be, as it stands. */
    val rounds = game.round + game.players.filter { !it.away }.sumOf { maxOf(0, game.turns - it.given) }

    /** The game waits for us. */
    val waits = turn != null || gives && game.phase.clue != null && (hand.target != null || game.phase == Phase.FirstClue)
}

/** Opens the game from the call's panel, or brings it back. */
@Composable
internal fun GameEntry(call: AndroidCall, opened: () -> Unit) {
    val seat = call.game
    ActionButton(onClick = { seat.show(); opened() }, modifier = Modifier.fillMaxWidth(),
        enabled = call.live && seat.table.connected) {
        Icon(painterResource(R.drawable.ic_dice), null, Modifier.size(20.dp))
        Spacer(Modifier.width(12.dp))
        Text(if (seat.table.game == null) "Play $GAME_NAME" else "Show $GAME_NAME", Modifier.weight(1f))
        Text("Colour guessing game", color = Muted, style = MaterialTheme.typography.bodySmall)
    }
}

/** Above the call's bar: an invitation, or a game going on without its board on the screen. */
@Composable
internal fun GameNotice(call: AndroidCall) {
    val seat = call.game
    val game = seat.table.game ?: return
    val scene = Scene(call, game)
    if (seat.open || scene.me == null && seat.dismissed == game.id) return
    Row(Modifier.fillMaxWidth().background(Input).padding(start = 12.dp, end = 8.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(painterResource(R.drawable.ic_dice), null, Modifier.size(20.dp), tint = Strong)
        Text(when {
            scene.me != null -> if (scene.waits) "$GAME_NAME: your turn" else "$GAME_NAME is going on"
            game.phase == Phase.Lobby -> "${scene.names.first()} invited everyone to $GAME_NAME"
            else -> "$GAME_NAME is going on in this call"
        }, Modifier.weight(1f), color = Strong, style = MaterialTheme.typography.bodyMedium)
        if (scene.me == null) ActionButton(onClick = seat::dismiss) { Text("Not now") }
        ActionButton(onClick = seat::show, active = true) { Text(if (scene.me == null) "Have a look" else "Show") }
    }
}

/** The game over the whole screen, while it's open. Back only hides it. */
@Composable
internal fun GameScreen(call: AndroidCall) {
    val seat = call.game
    val game = seat.table.game ?: return
    if (!seat.open) return
    Dialog(onDismissRequest = seat::hide) {
        // As in ShareViewer: let WindowManager size the dialog to the space there is.
        val window = (LocalView.current.parent as DialogWindowProvider).window
        val light = LocalPalette.current == PhoneTheme.Light
        val rail = Rail.toArgb()
        LaunchedEffect(window, light) {
            window.setLayout(MATCH_PARENT, MATCH_PARENT)
            // Shrink for the keyboard. Android would push the clue out of
            // sight on a phone on its side.
            @Suppress("DEPRECATION")
            window.setSoftInputMode(SOFT_INPUT_ADJUST_RESIZE)
            // The app's own background shows behind the clock, and below.
            window.setDimAmount(0f)
            @Suppress("DEPRECATION")
            window.navigationBarColor = rail
            WindowCompat.getInsetsController(window, window.decorView).apply {
                isAppearanceLightStatusBars = light
                isAppearanceLightNavigationBars = light
            }
        }
        val scene = Scene(call, game)
        val upright = LocalConfiguration.current.orientation != Configuration.ORIENTATION_LANDSCAPE
        Surface(Modifier.fillMaxSize(), color = Chat) {
            val frame = Modifier.fillMaxSize().safeDrawingPadding().imePadding().padding(8.dp)
            val board = @Composable { modifier: Modifier -> SceneBoard(scene, upright, modifier) }
            if (!game.phase.playing) Column(frame, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Header(call, scene)
                Players(scene)
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
                    if (game.phase == Phase.Lobby) Lobby() else Standings(scene)
                }
                // Always in sight: the rules are longer than a phone on its side.
                if (scene.me != null) Between(scene)
            } else if (upright) Column(frame, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Header(call, scene)
                Players(scene)
                Prompt(scene)
                board(Modifier.weight(1f).fillMaxWidth())
            } else Row(frame, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Column(Modifier.width(300.dp).fillMaxHeight().verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Header(call, scene)
                    Players(scene)
                    Prompt(scene)
                }
                board(Modifier.weight(1f).fillMaxHeight())
            }
        }
    }
}

@Composable
private fun Header(call: AndroidCall, scene: Scene) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(painterResource(R.drawable.ic_dice), null, tint = Strong)
        Column(Modifier.weight(1f)) {
            Text(GAME_NAME, color = Strong, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            Text(when (scene.game.phase) {
                Phase.Lobby -> "A colour guessing game"
                Phase.Final -> "The game is over"
                else -> "Round ${scene.game.round} of ${scene.rounds}"
            }, color = Muted, style = MaterialTheme.typography.bodySmall)
        }
        Microphone(call, Modifier.size(48.dp), compact = true)
        IconButton(onClick = scene.seat::hide) { Icon(Icons.Default.Close, "Hide the game", tint = Strong) }
    }
}

@Composable
private fun Players(scene: Scene) {
    val game = scene.game
    val awaited = game.awaited
    val gains = game.gains
    Row(verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            game.players.forEachIndexed { i, player ->
                val next = !player.away && game.phase.playing && player.since > game.round
                Row(Modifier.clip(CircleShape).background(ActionFill).padding(start = 5.dp, end = 10.dp, top = 5.dp, bottom = 5.dp)
                    .semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(Modifier.size(22.dp).background(Color.White, CircleShape), contentAlignment = Alignment.Center) {
                        Text(scene.signs[i], color = Color.Black, fontSize = 11.sp, lineHeight = 12.sp, fontWeight = FontWeight.Bold)
                    }
                    Text(scene.names[i], Modifier.widthIn(max = 120.dp), color = if (player.away || next) Muted else Strong,
                        fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (game.phase != Phase.Lobby) Text("${player.points}", color = Strong, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                    when {
                        player.away -> Text("left", color = Muted, fontSize = 12.sp)
                        next -> Text("next round", color = Muted, fontSize = 12.sp)
                        game.phase == Phase.Result -> Text("+${gains[i]}", color = Good, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                        game.gives(i) -> Icon(Icons.Default.Edit, "gives the clues", Modifier.size(15.dp), tint = Strong)
                        game.phase.guess != null && i !in awaited ->
                            Icon(Icons.Default.Check, "has guessed", Modifier.size(16.dp), tint = Good)
                    }
                }
            }
        }
        if (scene.me != null) ActionButton(onClick = { scene.seat.act(GameAction.Leave) }) { Text("Leave") }
        else ActionButton(onClick = { scene.seat.act(GameAction.Join) }, active = true,
            enabled = game.players.size < MAX_PLAYERS || game.player(scene.seat.table.user) != null) { Text("Join") }
    }
}

private val Good: Color
    @Composable get() = if (LocalPalette.current == PhoneTheme.Light) Color(0xff1a7f45) else Color(0xff3bb981)

@Composable
private fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) =
    Column(modifier.fillMaxWidth().clip(ActionShape).background(Side).border(1.dp, ActionEdge, ActionShape).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp), content = content)

@Composable
private fun Headline(text: String) = Text(text, Modifier.semantics { heading() }, color = Strong,
    style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)

@Composable
private fun Lobby() = Card {
    Headline("How it goes")
    for (line in listOf(
        "One of you secretly gets a colour and gives a clue of one word, such as “ocean”. Everyone else guesses which colour on the board it is.",
        "Then comes a second clue of one or two words, and a second guess somewhere else.",
        "The very colour is worth 3 points, one right next to it 2, and one a step further 1. The clue giver gets a point for every guess that is at most a step away.",
        "Clues don’t name colours, and don’t say where on the board to look.",
    )) Text(line, color = Normal)
}

/** What a player can do before and after a game. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Between(scene: Scene) = FlowRow {
    val act = scene.seat::act
    if (scene.game.phase == Phase.Final) {
        ActionButton(onClick = { act(GameAction.Again) }, active = true) { Text("Play again") }
        ActionButton(onClick = { act(GameAction.Close) }) { Text("Close the game") }
    } else if (scene.game.count < 2) Text("Waiting for someone to join…", Modifier.padding(8.dp), color = Muted)
    else {
        ActionButton(onClick = { act(GameAction.Start(1)) }, active = true) { Text("Start, one turn each") }
        ActionButton(onClick = { act(GameAction.Start(2)) }) { Text("Start, two turns each") }
    }
}

@Composable
private fun Standings(scene: Scene) = Card {
    val players = scene.game.players.indices.sortedByDescending { scene.game.players[it].points }
    val best = players.firstOrNull()?.let { scene.game.players[it].points } ?: 0
    val winners = players.filter { scene.game.players[it].points == best }.map { scene.names[it] }
    Headline(when {
        best == 0 -> "Nobody got a point"
        winners == listOf("You") -> "You win with ${points(best)}"
        winners.size == 1 -> "${winners[0]} wins with ${points(best)}"
        else -> "${listed(winners)} win with ${points(best)}"
    })
    for (i in players) Row {
        Text(scene.names[i], Modifier.weight(1f), color = Normal)
        Text("${scene.game.players[i].points}", color = Strong, fontWeight = FontWeight.Bold)
    }
}

/** What happens now, and what we can do about it. */
@Composable
private fun Prompt(scene: Scene) {
    val game = scene.game
    val plays = scene.me != null
    val giver = scene.names[game.giver]
    val clues = game.clues.map { if (it == null) "said out loud" else "“$it”" }
    val skip = @Composable { label: String ->
        if (plays) ActionButton(onClick = { scene.seat.act(GameAction.Skip) }) { Text(label) }
    }
    Card {
        when (game.phase) {
            Phase.FirstClue, Phase.SecondClue -> if (scene.gives) GiveClue(scene, clues, skip) else {
                Said("$giver is thinking of a clue…", clues.firstOrNull()?.let { "First clue: $it" }) { skip("Skip this round") }
            }
            Phase.FirstGuess, Phase.SecondGuess -> {
                val before = if (clues.size > 1) " First clue: ${clues[0]}." else ""
                val headline = when {
                    game.clues.lastOrNull() != null -> clues.last()
                    scene.gives -> "You said the clue out loud"
                    else -> "$giver said the clue out loud"
                }
                if (scene.turn != null) {
                    val ask = if (scene.turn == 0) "Tap the colour you think it is. Slide to adjust." else "Guess again, somewhere else."
                    Said(headline, ask + before) {
                        scene.pick?.let { Patch(it) }
                        ActionButton(onClick = scene.seat::place, enabled = scene.pick != null, active = scene.pick != null) {
                            Text(scene.pick?.let { "Guess ${Board.name(it)}" } ?: "Guess")
                        }
                    }
                } else {
                    val awaited = game.awaited.filter { it != scene.me }.map { scene.names[it] }
                    Said(headline, if (awaited.isEmpty()) before.trim() else "Waiting for ${listed(awaited)}.$before") {
                        if (awaited.isNotEmpty()) skip("Don’t wait")
                    }
                }
            }
            Phase.Result -> {
                val target = game.target ?: 0
                val got = scene.me?.let { "You got ${points(game.gains[it])}. " }.orEmpty()
                Said("It was ${Board.name(target)}", got + if (clues.isEmpty()) "" else "Clues: ${listed(clues)}") {
                    Patch(target)
                    if (plays) ActionButton(onClick = { scene.seat.act(GameAction.Next) }, active = true) {
                        Text(if (scene.rounds > game.round) "Next round" else "See who won")
                    }
                }
            }
            else -> Said(if (scene.gives) "Waiting for your colour…" else "Waiting for $giver’s colour…") { skip("Skip this round") }
        }
    }
}

/** What to know, with what to do beside it: below, it would move the board. */
@Composable
private fun Said(headline: String, detail: String? = null, actions: @Composable RowScope.() -> Unit = {}) = Row(
    Modifier.heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
) {
    Column(Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }) {
        Headline(headline)
        if (!detail.isNullOrEmpty()) Text(detail, color = Muted, style = MaterialTheme.typography.bodySmall)
    }
    actions()
}

@Composable
private fun GiveClue(scene: Scene, clues: List<String>, skip: @Composable (String) -> Unit) {
    val first = scene.game.phase == Phase.FirstClue
    val target = scene.hand.target
    when {
        target == null && !first -> {
            Said("This phone doesn’t know your colour", "You picked it on another device, or before you left the call.") { skip("Skip this round") }
            return
        }
        target == null -> Said("Pick a colour to give clues for", "Only you can see these four.")
        first -> Said("Your colour is ${Board.name(target)}", "Give a clue of one word. Don’t name a colour.")
        else -> Said("Second clue: one or two words", "Your colour is ${Board.name(target)}. First clue: ${clues.firstOrNull().orEmpty()}")
    }
    if (first) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (cell in scene.hand.card) {
            val chosen = cell == target
            Box(Modifier.weight(1f).height(48.dp).clip(ActionShape)
                .border(if (chosen) 3.dp else 1.dp, if (chosen) Strong else ActionEdge, ActionShape)
                .padding(if (chosen) 5.dp else 1.dp).background(Color(Board.colour(cell)), RoundedCornerShape(8.dp))
                .clickable(role = Role.RadioButton) { scene.seat.table.choose(cell) }
                .semantics { contentDescription = "Colour ${Board.name(cell)}"; selected = chosen })
        }
    }
    if (target == null) return
    val which = if (first) 0 else 1
    val ready = clue(scene.seat.clue, which) != null
    OutlinedTextField(scene.seat.clue, { scene.seat.clue = it }, Modifier.fillMaxWidth(), singleLine = true,
        placeholder = { Text(if (first) "One word" else "One or two words") },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
        keyboardActions = KeyboardActions(onSend = { scene.seat.tell(aloud = false) }))
    Row {
        ActionButton(onClick = { scene.seat.tell(aloud = false) }, Modifier.weight(1f), enabled = ready, active = ready) { Text("Give clue") }
        ActionButton(onClick = { scene.seat.tell(aloud = true) }, Modifier.weight(1f)) {
            Text("I said it out loud", textAlign = TextAlign.Center)
        }
    }
}

@Composable
private fun Patch(cell: Cell) =
    Box(Modifier.size(40.dp).background(Color(Board.colour(cell)), RoundedCornerShape(8.dp)).border(1.dp, ActionEdge, RoundedCornerShape(8.dp)))

@Composable
private fun SceneBoard(scene: Scene, upright: Boolean, modifier: Modifier) {
    val game = scene.game
    val marks = game.marks.mapNotNull { m ->
        val own = m.player == scene.me
        // Ours shows at once; the others' once everyone has guessed.
        val cell = m.cell.takeIf { own || game.phase.guess != m.guess } ?: scene.hand.guesses[m.guess].takeIf { own }
        cell?.let { it to scene.signs[m.player] }
    }
    GameBoard(
        upright = upright,
        picks = scene.turn != null,
        used = scene.used.takeIf { scene.turn != null },
        pick = scene.pick.takeIf { scene.turn != null },
        marks = marks,
        target = game.target ?: scene.hand.target.takeIf { scene.gives },
        card = if (scene.gives && game.phase == Phase.FirstClue) scene.hand.card else emptyList(),
        solved = game.target != null,
        modifier = modifier,
        onPick = { scene.seat.pick = it },
    )
}
