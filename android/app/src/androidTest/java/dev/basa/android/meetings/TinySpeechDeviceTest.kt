package dev.basa.android.meetings

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.basa.android.requireIsolatedApplicationContext
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Loads the packaged `libbasa_speech.so`, transcribes a Korean recording pushed to the isolated test app's
 * external files directory, and checks that Hangul text and word times come back.
 *
 * Push `ko.tzf`, `silero_vad.onnx` and `sample.wav` (or raw `sample.pcm`) before running. The files are not
 * committed; the test fails with the expected paths when they are missing.
 */
@RunWith(AndroidJUnit4::class)
class TinySpeechDeviceTest {
    @Test
    fun transcribesPushedKoreanRecording() = runBlocking {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        requireIsolatedApplicationContext(context)
        val external = context.getExternalFilesDir(null) ?: context.filesDir
        val asr = File(external, "ko.tzf")
        val vad = File(external, "silero_vad.onnx")
        val pcm = File(external, "sample.pcm")
        val wav = File(external, "sample.wav")
        assertTrue(
            "Push ko.tzf to ${asr.absolutePath} (for example: adb push ko.tzf ${asr.absolutePath})",
            asr.isFile,
        )
        assertTrue(
            "Push silero_vad.onnx to ${vad.absolutePath}",
            vad.isFile,
        )
        assertTrue(
            "Push a recording to ${wav.absolutePath} or ${pcm.absolutePath}",
            wav.isFile || pcm.isFile,
        )

        val speechDir = File(context.noBackupFilesDir, "speech").apply { mkdirs() }
        copy(asr, File(speechDir, asr.name))
        copy(vad, File(speechDir, vad.name))

        val models = SpeechModel(context)
        models.refresh()
        val state = models.state("ko")
        val settled = withTimeout(30_000L) {
            if (state.value is ModelState.Checking) state.first { it !is ModelState.Checking } else state.value
        }
        assertTrue("Speech model was not ready: $settled", settled is ModelState.Ready)

        val source = if (pcm.isFile) pcm else wav
        val raw = File(context.cacheDir, "device-test.pcm")
        if (source == wav) writeRawPcmFromWav(wav, raw) else copy(pcm, raw)
        val checkpoint = File(context.cacheDir, "device-test.checkpoint.json").apply { delete() }
        val speech = TinySpeech(context)
        val lines = speech.transcribe(raw, "ko", checkpoint) {}
        assertTrue("transcription returned no lines", lines.isNotEmpty())
        val text = lines.joinToString(" ") { it.text }
        assertTrue(
            "expected Hangul in the transcript, got: $text",
            text.any { it in '\uAC00'..'\uD7A3' },
        )
        assertTrue(
            "expected monotonic start times, got: ${lines.map { it.startFrame }}",
            lines.zipWithNext().all { (first, second) -> first.startFrame <= second.startFrame },
        )
    }

    private fun copy(from: File, to: File) {
        if (to.isFile && to.length() == from.length()) return
        FileInputStream(from).use { input ->
            FileOutputStream(to, false).use { output ->
                input.copyTo(output)
                output.fd.sync()
            }
        }
    }

    private fun writeRawPcmFromWav(wav: File, target: File) {
        val bytes = wav.readBytes()
        require(bytes.size >= 12 && bytes.decodeToString(0, 4) == "RIFF" && bytes.decodeToString(8, 12) == "WAVE") {
            "Not a WAV file: ${wav.absolutePath}"
        }
        var offset = 12
        while (offset + 8 <= bytes.size) {
            val id = bytes.decodeToString(offset, offset + 4)
            val length = ByteBuffer.wrap(bytes, offset + 4, 4).order(ByteOrder.LITTLE_ENDIAN).int
            val body = offset + 8
            val end = (body + length).coerceAtMost(bytes.size)
            if (id == "data") {
                FileOutputStream(target, false).use { output ->
                    output.write(bytes, body, end - body)
                    output.fd.sync()
                }
                return
            }
            offset = end + (length and 1)
        }
        throw IllegalStateException("WAV has no data chunk: ${wav.absolutePath}")
    }
}
