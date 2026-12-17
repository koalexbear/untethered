package chat.untethered.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

internal val ActionShape = RoundedCornerShape(12.dp)
internal val ActionFill: Color @Composable get() = lerp(Side, BrandText, .09f)
internal val ActionEdge: Color @Composable get() = lerp(Side, Muted, .36f)

/** Secondary actions have a visible target even before the first press. */
@Composable
internal fun ActionButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    active: Boolean = false,
    destructive: Boolean = false,
    content: @Composable RowScope.() -> Unit,
) {
    val ink = if (destructive) MaterialTheme.colorScheme.error else Strong
    Button(
        onClick = onClick,
        modifier = modifier.padding(2.dp).heightIn(min = 48.dp),
        enabled = enabled,
        shape = ActionShape,
        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
        border = if (!enabled || active) null else BorderStroke(1.dp, if (destructive) ink.copy(alpha = .55f) else ActionEdge),
        colors = ButtonDefaults.buttonColors(
            containerColor = when {
                active -> Accent
                destructive -> lerp(Side, ink, .10f)
                else -> ActionFill
            },
            contentColor = if (active) Color.White else ink,
        ),
        content = content,
    )
}

@Composable
internal fun ActionRow(
    label: String,
    icon: ImageVector,
    enabled: Boolean = true,
    opensPage: Boolean = false,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    ActionButton(onClick, Modifier.fillMaxWidth(), enabled, destructive = destructive) {
        Icon(icon, null, Modifier.size(20.dp))
        Spacer(Modifier.width(12.dp))
        Text(label, Modifier.weight(1f))
        if (opensPage) Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, Modifier.size(20.dp))
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ChoiceButtons(
    options: List<String>,
    current: String,
    enabled: Boolean = true,
    choose: (String) -> Unit,
) {
    FlowRow(Modifier.fillMaxWidth()) {
        for (option in options) {
            val chosen = option == current
            ActionButton(
                onClick = { choose(option) },
                modifier = Modifier.semantics { role = Role.Tab; selected = chosen },
                enabled = enabled,
                active = chosen,
            ) { Text(option) }
        }
    }
}
