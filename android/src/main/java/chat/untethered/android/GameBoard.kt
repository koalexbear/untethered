package chat.untethered.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import kotlin.math.floor

/**
 * Where the colours are: square cells, with the rows' letters and the columns' numbers beside them.
 * Thirty columns are too narrow to tap across an upright phone, so there the board is turned: its
 * columns run down the screen. The names stay the same for everyone.
 */
internal data class BoardGrid(val size: Size, val upright: Boolean) {
    private val across = if (upright) Board.ROWS else Board.COLUMNS
    private val down = if (upright) Board.COLUMNS else Board.ROWS
    val cell = minOf(size.width / (across + 1), size.height / (down + 1)).coerceAtLeast(1f)
    val left = (size.width - (across + 1) * cell) / 2 + cell
    val top = (size.height - (down + 1) * cell) / 2 + cell

    fun rect(at: Cell): Rect {
        val (column, row) = at % Board.COLUMNS to at / Board.COLUMNS
        val corner = if (upright) Offset(row * cell, column * cell) else Offset(column * cell, row * cell)
        return Rect(corner + Offset(left, top), Size(cell, cell))
    }

    fun hit(at: Offset): Cell? {
        val x = floor((at.x - left) / cell).toInt()
        val y = floor((at.y - top) / cell).toInt()
        if (x !in 0 until across || y !in 0 until down) return null
        return if (upright) x * Board.COLUMNS + y else y * Board.COLUMNS + x
    }
}

private val Ink = Color(0xff101114)

@Composable
internal fun GameBoard(
    upright: Boolean,
    picks: Boolean,
    used: Cell?,
    pick: Cell?,
    marks: List<Pair<Cell, String>>,
    target: Cell?,
    card: List<Cell>,
    solved: Boolean,
    modifier: Modifier,
    onPick: (Cell) -> Unit,
) {
    val words = rememberTextMeasurer(64)
    val labels = Muted
    var finger by remember { mutableStateOf<Offset?>(null) }
    val choose by rememberUpdatedState(onPick)
    val touch = if (!picks) Modifier else Modifier.pointerInput(upright, used) {
        awaitEachGesture {
            val down = awaitFirstDown()
            val grid = BoardGrid(Size(size.width.toFloat(), size.height.toFloat()), upright)
            down.consume()
            finger = down.position
            try {
                while (true) {
                    val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                    if (change.isConsumed) break
                    change.consume()
                    finger = change.position
                    if (!change.pressed) {
                        grid.hit(change.position)?.takeIf { it != used }?.let(choose)
                        break
                    }
                }
            } finally { finger = null }
        }
    }
    Box(modifier.then(touch).semantics {
        contentDescription = "Colour board"
        pick?.let { stateDescription = "${Board.name(it)} picked" }
    }) {
        // The colours stay in a layer of their own while a finger moves over them.
        Canvas(Modifier.fillMaxSize().graphicsLayer {}) {
            val grid = BoardGrid(size, upright)
            val gap = .5.dp.toPx()
            for (cell in 0 until Board.CELLS) {
                val at = grid.rect(cell).deflate(gap)
                drawRect(Color(Board.colour(cell)), at.topLeft, at.size)
            }
            val tall = (grid.cell * .42f).coerceIn(7.dp.toPx(), 12.dp.toPx())
            // With the keyboard open there isn't room for all of them.
            val every = if (grid.cell < tall * 1.4f) 5 else 1
            for (column in 0 until Board.COLUMNS) if ((column + 1) % every == 0) {
                val at = grid.rect(column).center
                label(words, "${column + 1}", if (upright) Offset(grid.left - grid.cell / 2, at.y) else Offset(at.x, grid.top - grid.cell / 2), tall, labels)
            }
            for (row in 0 until Board.ROWS) if (row % every == 0) {
                val at = grid.rect(row * Board.COLUMNS).center
                label(words, "${'A' + row}", if (upright) Offset(at.x, grid.top - grid.cell / 2) else Offset(grid.left - grid.cell / 2, at.y), tall, labels)
            }
        }
        Canvas(Modifier.fillMaxSize()) {
            val grid = BoardGrid(size, upright)
            for (cell in card) frame(grid.rect(cell), 1.5f)
            if (pick != null) frame(grid.rect(pick), 3f)
            if (target != null) {
                if (solved) {
                    edge(grid, target, 2, 1f)
                    edge(grid, target, 1, 2f)
                }
                frame(grid.rect(target), 3f)
            }
            marks.forEachIndexed { i, (cell, sign) ->
                // Guesses on the same colour stand side by side.
                val before = marks.take(i).count { it.first == cell }
                val all = marks.count { it.first == cell }
                val at = grid.rect(cell).center + Offset((before - (all - 1) / 2f) * grid.cell * .8f, 0f)
                val radius = maxOf(grid.cell * .4f, 6.dp.toPx())
                drawCircle(Ink, radius + 1.5.dp.toPx(), at)
                drawCircle(Color.White, radius, at)
                label(words, sign, at, radius * if (sign.length > 1) 1f else 1.3f, Ink, bold = true)
            }
            finger?.let { at ->
                val cell = grid.hit(at)?.takeIf { it != used } ?: return@let
                frame(grid.rect(cell), 2f)
                lens(words, cell, at)
            }
        }
    }
}

private fun DrawScope.label(words: TextMeasurer, text: String, at: Offset, size: Float, color: Color, bold: Boolean = false) {
    val style = TextStyle(color, size.toSp(), fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal)
    val laid = words.measure(text, style, softWrap = false)
    drawText(laid, topLeft = at - Offset(laid.size.width / 2f, laid.size.height / 2f))
}

/** A frame that reads on any colour. */
private fun DrawScope.frame(at: Rect, width: Float) {
    for ((color, wide) in listOf(Ink to width + 2, Color.White to width))
        drawRect(color, at.topLeft, at.size, style = Stroke(wide.dp.toPx()))
}

/**
 * The edge around every cell at most [steps] from the target. It stays open at the board's sides,
 * where it goes on at the other one.
 */
private fun DrawScope.edge(grid: BoardGrid, target: Cell, steps: Int, width: Float) {
    fun inside(cell: Cell) = cell in 0 until Board.CELLS && Board.distance(cell, target) <= steps
    val lines = mutableListOf<Pair<Offset, Offset>>()
    for (cell in 0 until Board.CELLS) if (inside(cell)) {
        val r = grid.rect(cell)
        val first = cell - cell % Board.COLUMNS
        fun beside(by: Int) = first + (cell + by) % Board.COLUMNS
        val above = r.topLeft to if (grid.upright) r.bottomLeft else r.topRight
        val below = (if (grid.upright) r.topRight else r.bottomLeft) to r.bottomRight
        val before = r.topLeft to if (grid.upright) r.topRight else r.bottomLeft
        val after = (if (grid.upright) r.bottomLeft else r.topRight) to r.bottomRight
        if (!inside(cell - Board.COLUMNS)) lines += above
        if (!inside(cell + Board.COLUMNS)) lines += below
        if (!inside(beside(Board.COLUMNS - 1))) lines += before
        if (!inside(beside(1))) lines += after
    }
    for ((color, wide) in listOf(Ink to width + 2, Color.White to width))
        for ((from, to) in lines) drawLine(color, from, to, wide.dp.toPx(), StrokeCap.Round)
}

/** The colour under the finger, above it where it can be seen. */
private fun DrawScope.lens(words: TextMeasurer, cell: Cell, finger: Offset) {
    val box = Size(72.dp.toPx(), 56.dp.toPx())
    val edge = 3.dp.toPx()
    val above = finger.y - 44.dp.toPx() - box.height
    val x = (finger.x - box.width / 2).coerceIn(0f, maxOf(0f, size.width - box.width))
    // Near the top there is no room above the finger: show it beside.
    val corner = if (above >= -box.height / 2) Offset(x, above)
    else Offset(if (finger.x > size.width / 2) finger.x - 44.dp.toPx() - box.width else finger.x + 44.dp.toPx(), maxOf(0f, finger.y - box.height / 2))
    val color = Color(Board.colour(cell))
    val round = CornerRadius(12.dp.toPx())
    drawRoundRect(Ink, corner - Offset(edge + 2, edge + 2), Size(box.width + 2 * edge + 4, box.height + 2 * edge + 4), round)
    drawRoundRect(Color.White, corner - Offset(edge, edge), Size(box.width + 2 * edge, box.height + 2 * edge), round)
    drawRoundRect(color, corner, box, round)
    label(words, Board.name(cell), corner + Offset(box.width / 2, box.height / 2), 18.dp.toPx(),
        if (color.luminance() > .3f) Ink else Color.White, bold = true)
}
