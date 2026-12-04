package chat.untethered.android

import android.os.SystemClock
import androidx.compose.runtime.*
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.matrix.rustcomponents.sdk.*

internal sealed interface VerificationStep {
    data object Idle : VerificationStep
    data object Requesting : VerificationStep
    data object Waiting : VerificationStep
    data class Incoming(val name: String, val deviceId: String) : VerificationStep
    data object Starting : VerificationStep
    data class Compare(val entries: List<String>, val emoji: Boolean) : VerificationStep
    data object Confirming : VerificationStep
    data object Stopping : VerificationStep
    data class Ended(val message: String) : VerificationStep
}

/** One controller and delegate for the lifetime of a signed-in client. */
internal class EmojiVerification(private val client: Client, parent: CoroutineScope) :
    SessionVerificationControllerDelegate, AutoCloseable {
    private val scope = CoroutineScope(parent.coroutineContext + SupervisorJob(parent.coroutineContext[Job]))
    private val user = client.userId()
    private val commands = Mutex()
    private var controller: SessionVerificationController? = null
    private var initializing: Job? = null
    private var lastListenAttempt: Long? = null
    var step by mutableStateOf<VerificationStep>(VerificationStep.Idle)
        private set
    var busy by mutableStateOf(false)
        private set

    // Called under commands. The identity can be missing locally immediately after sign-in.
    private suspend fun attach(): SessionVerificationController {
        controller?.let { return it }
        val attached = matrixIo {
            client.encryption().use { encryption ->
                encryption.waitForE2eeInitializationTasks()
                encryption.userIdentity(user, true)?.close()
            }
            client.getSessionVerificationController()
        }
        attached.setDelegate(this)
        controller = attached
        return attached
    }

    fun listen() {
        if (controller != null || initializing?.isActive == true) return
        val now = SystemClock.elapsedRealtime()
        if (lastListenAttempt?.let { now - it < 30_000 } == true) return
        lastListenAttempt = now
        initializing = scope.launch {
            try { commands.withLock { attach() } }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { /* Sync retries after connectivity or cross-signing becomes available. */ }
        }
    }

    private fun command(error: String, run: suspend (SessionVerificationController) -> Unit) {
        scope.launch {
            commands.withLock {
                busy = true
                try { run(attach()) }
                catch (e: CancellationException) { throw e }
                catch (_: Exception) {
                    if (step !is VerificationStep.Ended) {
                        step = VerificationStep.Ended(error)
                        cancelAfterFailure()
                    }
                } finally { busy = false }
            }
        }
    }

    fun request() {
        if (step != VerificationStep.Idle) return
        step = VerificationStep.Requesting
        command("Couldn’t request verification. Open a verified device, or use your recovery key.") { c ->
            val available = matrixIo { client.encryption().use { it.hasDevicesToVerifyAgainst() } }
            if (!available) {
                step = VerificationStep.Ended("No verified device is available. You can still use your recovery key.")
            } else {
                step = VerificationStep.Waiting
                matrixIo { c.requestDeviceVerification() }
            }
        }
    }

    override fun didReceiveVerificationRequest(details: SessionVerificationRequestDetails) {
        if (details.senderProfile.userId != user) return
        scope.launch {
            if (step != VerificationStep.Idle) return@launch
            step = VerificationStep.Incoming(details.deviceDisplayName.orEmpty(), details.deviceId)
            command("This verification request is no longer available.") { c ->
                matrixIo { c.acknowledgeVerificationRequest(user, details.flowId) }
            }
        }
    }

    fun accept() {
        if (step !is VerificationStep.Incoming || busy) return
        step = VerificationStep.Starting
        command("Couldn’t accept the verification request.") { c -> matrixIo { c.acceptVerificationRequest() } }
    }

    override fun didAcceptVerificationRequest() {
        scope.launch {
            if (step != VerificationStep.Waiting) return@launch
            step = VerificationStep.Starting
            command("Couldn’t start the emoji comparison.") { c -> matrixIo { c.startSasVerification() } }
        }
    }

    override fun didStartSasVerification() {
        scope.launch { if (step == VerificationStep.Waiting) step = VerificationStep.Starting }
    }

    override fun didReceiveVerificationData(data: SessionVerificationData) {
        val challenge = try {
            when (data) {
                is SessionVerificationData.Emojis ->
                    VerificationStep.Compare(data.emojis.map { "${it.symbol()} ${it.description()}" }, true)
                is SessionVerificationData.Decimals ->
                    VerificationStep.Compare(data.values.map { it.toString() }, false)
            }
        } finally { data.destroy() }
        scope.launch { if (step == VerificationStep.Starting) step = challenge }
    }

    fun compare(displayed: VerificationStep.Compare, matches: Boolean) {
        if (step !== displayed || busy) return
        step = if (matches) VerificationStep.Confirming else VerificationStep.Stopping
        command("Couldn’t finish the comparison. Start a new verification.") { c ->
            matrixIo { if (matches) c.approveVerification() else c.declineVerification() }
            if (!matches) step = VerificationStep.Ended("The codes didn’t match. Nothing was verified.")
        }
    }

    fun cancel() {
        if (step == VerificationStep.Idle || step is VerificationStep.Ended || busy) return
        step = VerificationStep.Stopping
        command("Couldn’t cancel the verification. Start again on both devices.") { c ->
            matrixIo { c.cancelVerification() }
            step = VerificationStep.Ended("Verification cancelled.")
        }
    }

    private fun end(message: String) {
        scope.launch {
            if (step != VerificationStep.Idle && step != VerificationStep.Stopping && step !is VerificationStep.Ended)
                step = VerificationStep.Ended(message)
        }
    }

    override fun didCancel() = end("Verification was cancelled or expired. Nothing was verified.")
    private suspend fun cancelAfterFailure() {
        try { controller?.let { c -> matrixIo { c.cancelVerification() } } }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { /* The peer may already have ended the flow. */ }
    }

    override fun didFail() {
        scope.launch {
            if (step == VerificationStep.Idle || step is VerificationStep.Ended) return@launch
            step = VerificationStep.Ended("Verification failed. Start again on both devices.")
            command("Verification failed.") { cancelAfterFailure() }
        }
    }
    override fun didFinish() = end("Verification complete.")

    fun dismiss() {
        if (step is VerificationStep.Ended && !busy) step = VerificationStep.Idle
    }

    override fun close() {
        scope.cancel()
        controller?.setDelegate(null)
        controller?.close()
    }
}
