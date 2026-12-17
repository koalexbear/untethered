package chat.untethered.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.MediaRecorder
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.findViewTreeLifecycleOwner
import kotlinx.coroutines.delay

private class Recording(val context: Context) {
    val file = StagedFiles.create(context, "Voice message.ogg")
    val samples = mutableListOf<Float>()
    val recorder = if (Build.VERSION.SDK_INT >= 31) MediaRecorder(context) else @Suppress("DEPRECATION") MediaRecorder()
    var started = 0L
    private var released = false
    fun start() {
        require(Build.VERSION.SDK_INT >= 29)
        recorder.setAudioSource(MediaRecorder.AudioSource.VOICE_RECOGNITION)
        recorder.setOutputFormat(MediaRecorder.OutputFormat.OGG)
        recorder.setAudioEncoder(MediaRecorder.AudioEncoder.OPUS)
        recorder.setAudioChannels(1); recorder.setAudioSamplingRate(48000); recorder.setAudioEncodingBitRate(24000)
        recorder.setOutputFile(file.path); recorder.prepare(); recorder.start()
        started = SystemClock.elapsedRealtime()
    }
    fun finish(): Uri {
        try { recorder.stop() } finally { recorder.release(); released = true }
        val duration = SystemClock.elapsedRealtime() - started
        val bars = List(100) { i ->
            val begin = i * samples.size / 100
            val end = ((i + 1) * samples.size / 100).coerceAtLeast(begin + 1).coerceAtMost(samples.size)
            samples.subList(begin, end).maxOrNull() ?: 0f
        }
        StagedFiles.finishVoice(file, duration, bars)
        return StagedFiles.uri(context, file)
    }
    fun cancel() {
        if (!released) { runCatching { recorder.stop() }; recorder.release(); released = true }
        file.parentFile?.deleteRecursively()
    }
}

@Composable internal fun RecordVoice(stage: (Uri) -> Unit, close: () -> Unit) {
    val context = LocalContext.current
    val owner = LocalView.current.findViewTreeLifecycleOwner()
    var recording by remember { mutableStateOf<Recording?>(null) }
    var error by remember { mutableStateOf("") }
    var elapsed by remember { mutableLongStateOf(0L) }
    var level by remember { mutableFloatStateOf(0f) }
    fun start() {
        if (Build.VERSION.SDK_INT < 29) { error = "Recording Ogg Opus requires Android 10 or later."; return }
        val clip = Recording(context)
        try { clip.start(); recording = clip }
        catch (_: Exception) { clip.cancel(); error = "Couldn’t open the microphone." }
    }
    fun cancel() { recording?.cancel(); recording = null; close() }
    fun finish() {
        val clip = recording ?: return
        try { val uri = clip.finish(); recording = null; stage(uri); close() }
        catch (_: Exception) { clip.cancel(); recording = null; error = "Recording was too short or interrupted." }
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (allowed) start() else error = "Microphone permission is required to record."
    }
    DisposableEffect(owner) {
        val observer = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_STOP && recording != null) cancel() }
        owner?.lifecycle?.addObserver(observer)
        onDispose { owner?.lifecycle?.removeObserver(observer); recording?.cancel() }
    }
    LaunchedEffect(recording) {
        val clip = recording ?: return@LaunchedEffect
        while (true) {
            elapsed = SystemClock.elapsedRealtime() - clip.started
            level = (runCatching { clip.recorder.maxAmplitude }.getOrDefault(0) / 32767f).coerceIn(0f,1f)
            clip.samples += level
            if (elapsed >= 900_000) { finish(); break }
            delay(100)
        }
    }
    AlertDialog(onDismissRequest = ::cancel, title = { Text("Voice message") }, text = {
        Column {
            if (error.isNotBlank()) Text(error)
            if (recording != null) { Text("Recording · ${elapsed / 1000}s"); LinearProgressIndicator(progress = { level }) }
            else Text("Record a voice note, review it in the composer, then send.")
        }
    }, confirmButton = {
        if (recording != null) Button(enabled = elapsed > 350, onClick = ::finish) { Text("Stage recording") }
        else Button(onClick = {
            if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) start()
            else permission.launch(Manifest.permission.RECORD_AUDIO)
        }) { Text("Record") }
    }, dismissButton = { ActionButton(onClick = ::cancel, destructive = true) { Text("Discard") } })
}
