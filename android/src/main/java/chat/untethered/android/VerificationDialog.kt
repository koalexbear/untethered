package chat.untethered.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

@Composable internal fun VerificationDialog(verification: EmojiVerification) {
    val step = verification.step
    if (step == VerificationStep.Idle) return
    AlertDialog(
        // A stray Back or outside tap must not approve or abandon a comparison.
        onDismissRequest = { if (step is VerificationStep.Ended) verification.dismiss() },
        title = { Text(if (step is VerificationStep.Compare && step.emoji) "Compare emoji" else "Device verification") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                when (step) {
                    VerificationStep.Idle -> Unit
                    VerificationStep.Requesting -> Text("Finding your other devices…")
                    VerificationStep.Waiting -> Text("Open a verified device signed in to this account and accept the verification request.")
                    is VerificationStep.Incoming -> {
                        Text("Another device on your account wants to verify.")
                        Text(listOf(step.name, step.deviceId).filter { it.isNotBlank() }.joinToString(" · "))
                    }
                    VerificationStep.Starting -> Text("Preparing the comparison with your other device…")
                    is VerificationStep.Compare -> {
                        Text(if (step.emoji) "Check all seven emoji on both devices, in this order."
                            else "Check that these numbers appear in the same order on both devices.")
                        step.entries.forEachIndexed { index, entry ->
                            Text("${index + 1}.  $entry", style = MaterialTheme.typography.titleMedium)
                        }
                    }
                    VerificationStep.Confirming -> Text("Waiting for the comparison to finish on both devices…")
                    VerificationStep.Stopping -> Text("Ending verification…")
                    is VerificationStep.Ended -> Text(step.message)
                }
            }
        },
        confirmButton = {
            when (step) {
                is VerificationStep.Incoming -> Button(enabled = !verification.busy, onClick = verification::accept) { Text("Accept") }
                is VerificationStep.Compare -> Button(enabled = !verification.busy, onClick = { verification.compare(step, true) }) { Text("They match") }
                is VerificationStep.Ended -> ActionButton(enabled = !verification.busy, onClick = verification::dismiss) { Text("Done") }
                else -> Unit
            }
        },
        dismissButton = {
            when (step) {
                is VerificationStep.Compare -> ActionButton(enabled = !verification.busy, destructive = true, onClick = { verification.compare(step, false) }) {
                    Text("They don’t match")
                }
                is VerificationStep.Ended -> Unit
                else -> ActionButton(enabled = !verification.busy, onClick = verification::cancel) { Text("Cancel") }
            }
        }
    )
}
