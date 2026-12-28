package dev.basa.android.folders

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.graphics.Paint
import android.graphics.Rect
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas as ComposeCanvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.app.applyCommands
import dev.basa.android.editor.attachment
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.LocalBasaColors
import java.io.ByteArrayOutputStream
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.round
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal const val OUT_W = 1500
internal const val OUT_H = 480
internal const val PREVIEW_W = 480f
internal const val PREVIEW_H = 480f / (300f / 96f)
internal const val DISPLAY_EDGE = 1600
internal const val SOURCE_EDGE = 2400
internal const val MAX_PICTURE_FILE = 40L * 1024 * 1024
internal const val MAX_PICTURE_PIXELS = 40_000_000L
internal const val ZOOM_STEP = 0.25f
internal const val ZOOM_MAX = 4f
internal const val NUDGE = 24f

internal enum class PictureFit { Fill, Contain }

/** `x` and `y` are fractions of the spare room, like CSS `object-position`. */
internal data class Framing(
    val fit: PictureFit = PictureFit.Fill,
    val zoom: Float = 1f,
    val x: Float = 0.5f,
    val y: Float = 0.5f,
)

internal data class Placement(val left: Float, val top: Float, val width: Float, val height: Float)

internal fun placement(w: Float, h: Float, frame: Framing, boxW: Float, boxH: Float): Placement {
    val sx = boxW / w
    val sy = boxH / h
    val base = if (frame.fit == PictureFit.Fill) max(sx, sy) else min(sx, sy)
    val scale = base * frame.zoom
    val dw = w * scale
    val dh = h * scale
    return Placement((boxW - dw) * frame.x, (boxH - dh) * frame.y, dw, dh)
}

internal fun framingMoved(frame: Framing, width: Int, height: Int, dx: Float, dy: Float): Framing {
    val placed = placement(width.toFloat(), height.toFloat(), frame, PREVIEW_W, PREVIEW_H)
    val slackX = PREVIEW_W - placed.width
    val slackY = PREVIEW_H - placed.height
    var next = frame
    if (abs(slackX) > 0.5f) next = next.copy(x = (frame.x + dx / slackX).coerceIn(0f, 1f))
    if (abs(slackY) > 0.5f) next = next.copy(y = (frame.y + dy / slackY).coerceIn(0f, 1f))
    return next
}

internal fun framingZoomed(frame: Framing, delta: Float): Framing =
    frame.copy(zoom = (frame.zoom + delta).coerceIn(1f, ZOOM_MAX))

internal fun framingNudged(frame: Framing, width: Int, height: Int, dx: Float, dy: Float): Framing =
    framingMoved(frame, width, height, dx * NUDGE, dy * NUDGE)

internal sealed interface PictureFailure {
    data object Missing : PictureFailure
    data object TooLarge : PictureFailure
    data object Unsupported : PictureFailure
    data class Message(val text: String) : PictureFailure
}

internal class PictureDecodeException(val kind: PictureFailure) : RuntimeException()

/** Draws the framed picture at the stored size. */
internal fun bakePicture(source: Bitmap, frame: Framing): Bitmap {
    val bw = OUT_W.toFloat()
    val bh = OUT_H.toFloat()
    val w = source.width
    val h = source.height
    val placed = placement(w.toFloat(), h.toFloat(), frame, bw, bh)
    val output = Bitmap.createBitmap(OUT_W, OUT_H, Bitmap.Config.ARGB_8888)
    val scale = placed.width / w.toFloat()
    if (scale <= 0f || !scale.isFinite()) return output
    val x0 = floor(max(0f, placed.left)).toInt()
    val y0 = floor(max(0f, placed.top)).toInt()
    val x1 = ceil(min(bw, placed.left + placed.width)).toInt()
    val y1 = ceil(min(bh, placed.top + placed.height)).toInt()
    if (x1 <= x0 || y1 <= y0) return output
    val sx0 = floor(((x0 - placed.left) / scale).coerceAtLeast(0f)).toInt().coerceIn(0, w - 1)
    val sy0 = floor(((y0 - placed.top) / scale).coerceAtLeast(0f)).toInt().coerceIn(0, h - 1)
    val sx1 = ceil((x1 - placed.left) / scale).toInt().coerceIn(sx0 + 1, w)
    val sy1 = ceil((y1 - placed.top) / scale).toInt().coerceIn(sy0 + 1, h)
    val canvas = Canvas(output)
    val paint = Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG)
    canvas.drawBitmap(source, Rect(sx0, sy0, sx1, sy1), Rect(x0, y0, x1, y1), paint)
    return output
}

/** JPEG for an opaque picture, PNG when the frame has transparent edges. */
internal fun encodeBaked(picture: Bitmap): Pair<ByteArray, String> {
    val width = picture.width
    val height = picture.height
    val pixels = IntArray(width * height)
    picture.getPixels(pixels, 0, width, 0, 0, width, height)
    val opaque = pixels.all { ((it ushr 24) and 0xFF) == 0xFF }
    val out = ByteArrayOutputStream()
    val format = if (opaque) Bitmap.CompressFormat.JPEG else Bitmap.CompressFormat.PNG
    val quality = if (opaque) 86 else 100
    if (!picture.compress(format, quality, out)) throw PictureDecodeException(PictureFailure.Unsupported)
    return out.toByteArray() to (if (opaque) "jpg" else "png")
}

internal fun readBoundedPicture(stream: InputStream): ByteArray {
    val out = ByteArrayOutputStream()
    val buffer = ByteArray(64 * 1024)
    var total = 0L
    while (true) {
        val read = stream.read(buffer)
        if (read < 0) break
        if (read == 0) continue
        total += read
        if (total > MAX_PICTURE_FILE) throw PictureDecodeException(PictureFailure.TooLarge)
        out.write(buffer, 0, read)
    }
    return out.toByteArray()
}

/** Decodes a picture off the main thread with bounded size, orientation applied and longest edge capped. */
internal fun decodePictureBytes(bytes: ByteArray, edge: Int = SOURCE_EDGE): Bitmap {
    if (bytes.size > MAX_PICTURE_FILE) throw PictureDecodeException(PictureFailure.TooLarge)
    if (bytes.isEmpty()) throw PictureDecodeException(PictureFailure.Unsupported)
    val source = ImageDecoder.createSource(ByteBuffer.wrap(bytes))
    return try {
        ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val width = info.size.width
            val height = info.size.height
            if (width <= 0 || height <= 0) throw PictureDecodeException(PictureFailure.Unsupported)
            if (width.toLong() * height.toLong() > MAX_PICTURE_PIXELS) {
                throw PictureDecodeException(PictureFailure.TooLarge)
            }
            val longest = max(width, height)
            if (longest > edge) {
                val scale = edge.toFloat() / longest.toFloat()
                val targetW = max(1, round(width * scale).toInt())
                val targetH = max(1, round(height * scale).toInt())
                decoder.setTargetSize(targetW, targetH)
            }
            decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE)
        }
    } catch (error: PictureDecodeException) {
        throw error
    } catch (error: CancellationException) {
        throw error
    } catch (error: OutOfMemoryError) {
        throw PictureDecodeException(PictureFailure.TooLarge)
    } catch (error: Throwable) {
        throw PictureDecodeException(PictureFailure.Unsupported)
    }
}

internal suspend fun decodePickedPicture(context: Context, uri: Uri): Bitmap {
    val bytes = withContext(Dispatchers.IO) {
        try {
            val stream = context.contentResolver.openInputStream(uri)
                ?: throw PictureDecodeException(PictureFailure.Unsupported)
            stream.use { readBoundedPicture(it) }
        } catch (error: PictureDecodeException) {
            throw error
        } catch (error: CancellationException) {
            throw error
        } catch (error: FileNotFoundException) {
            throw PictureDecodeException(PictureFailure.Missing)
        } catch (error: SecurityException) {
            throw PictureDecodeException(PictureFailure.Unsupported)
        } catch (error: IOException) {
            throw PictureDecodeException(PictureFailure.Unsupported)
        }
    }
    return withContext(Dispatchers.Default) { decodePictureBytes(bytes, SOURCE_EDGE) }
}

/** Reads a vault attachment locally, without starting a network download. */
internal suspend fun loadVaultPicture(workspace: Workspace, path: String, edge: Int): Bitmap {
    val file = try {
        workspace.attachment(path, download = false)
    } catch (error: CancellationException) {
        throw error
    } catch (error: FileNotFoundException) {
        throw PictureDecodeException(PictureFailure.Missing)
    } catch (error: PictureDecodeException) {
        throw error
    } catch (error: Throwable) {
        throw PictureDecodeException(PictureFailure.Message(error.message.orEmpty()))
    }
    if (!file.exists()) throw PictureDecodeException(PictureFailure.Missing)
    if (file.length() > MAX_PICTURE_FILE) throw PictureDecodeException(PictureFailure.TooLarge)
    val bytes = withContext(Dispatchers.IO) {
        try {
            file.inputStream().use { readBoundedPicture(it) }
        } catch (error: PictureDecodeException) {
            throw error
        } catch (error: CancellationException) {
            throw error
        } catch (error: FileNotFoundException) {
            throw PictureDecodeException(PictureFailure.Missing)
        } catch (error: IOException) {
            throw PictureDecodeException(PictureFailure.Message(error.message.orEmpty()))
        }
    }
    return withContext(Dispatchers.Default) { decodePictureBytes(bytes, edge) }
}

@Composable
internal fun pictureFailureText(failure: PictureFailure): String = when (failure) {
    PictureFailure.Missing -> stringResource(R.string.home_folder_cover_not_on_device)
    PictureFailure.TooLarge -> stringResource(R.string.home_folder_cover_too_large)
    PictureFailure.Unsupported -> stringResource(R.string.home_folder_cover_unsupported)
    is PictureFailure.Message -> failure.text.ifBlank { stringResource(R.string.home_folder_picture_save_failed) }
}

internal enum class PictureStart { ChooseNew, AdjustCurrent, Remove }

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun PictureFrameSheet(
    workspace: Workspace,
    navigator: Navigator,
    folderId: String,
    hasFile: Boolean,
    pageCover: String?,
    pageRevision: String?,
    status: CoverStatus,
    start: PictureStart,
    onChanged: () -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var bitmap by remember { mutableStateOf<Bitmap?>(null) }
    var frame by remember { mutableStateOf(Framing()) }
    var loading by remember { mutableStateOf(start == PictureStart.AdjustCurrent && pageCover != null) }
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<PictureFailure?>(null) }
    var downloadFailed by remember { mutableStateOf(false) }
    var savingMessage by remember { mutableStateOf(false) }
    var layoutUnchanged by remember { mutableStateOf(false) }
    var confirmReplace by remember { mutableStateOf(false) }
    var confirmRemove by remember { mutableStateOf(start == PictureStart.Remove) }
    var launched by rememberSaveable { mutableStateOf(false) }
    HoldArrival(
        navigator,
        dirty = busy || confirmReplace || confirmRemove || (start != PictureStart.Remove && bitmap != null),
    )
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            scope.launch {
                loading = true
                failure = null
                bitmap = try {
                    val decoded = decodePickedPicture(context, uri)
                    frame = Framing()
                    decoded
                } catch (error: CancellationException) {
                    throw error
                } catch (error: PictureDecodeException) {
                    failure = error.kind
                    null
                } catch (error: Throwable) {
                    failure = PictureFailure.Message(error.message.orEmpty())
                    null
                } finally {
                    loading = false
                }
            }
        }
    }

    LaunchedEffect(Unit) {
        if (start == PictureStart.ChooseNew && !launched) {
            launched = true
            picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
        }
    }
    LaunchedEffect(Unit) {
        if (start == PictureStart.AdjustCurrent && bitmap == null && pageCover != null && loading) {
            try {
                bitmap = loadVaultPicture(workspace, pageCover, SOURCE_EDGE)
                failure = null
            } catch (error: CancellationException) {
                throw error
            } catch (error: PictureDecodeException) {
                failure = error.kind
            } catch (error: Throwable) {
                failure = PictureFailure.Message(error.message.orEmpty())
            } finally {
                loading = false
            }
        }
    }

    fun removeCover() {
        if (busy || pageCover == null) return
        busy = true
        failure = null
        scope.launch {
            try {
                workspace.pageAction {
                    val revision = if (hasFile) {
                        pageRevision ?: throw PictureDecodeException(PictureFailure.Message(""))
                    } else {
                        null
                    }
                    val command = command(
                        "page.setCover",
                        JSONObject().put("id", folderId).put("cover", JSONObject.NULL),
                    )
                    workspace.perform {
                        it.applyCommands(
                            listOf(command),
                            if (hasFile) mapOf(folderId to revision) else mapOf(folderId to null),
                        )
                    }
                }
                workspace.scheduleSync()
                onChanged()
                onDismiss()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                busy = false
                failure = if (error is PictureDecodeException) error.kind else PictureFailure.Message(error.message.orEmpty())
            }
        }
    }

    fun commit() {
        val source = bitmap ?: return
        if (busy) return
        confirmReplace = false
        busy = true
        failure = null
        savingMessage = true
        scope.launch {
            try {
                val encoded = withContext(Dispatchers.Default) {
                    val baked = bakePicture(source, frame)
                    encodeBaked(baked)
                }
                val layoutFailed = workspace.pageAction {
                    val revision = if (hasFile) {
                        pageRevision ?: throw PictureDecodeException(PictureFailure.Message(""))
                    } else {
                        null
                    }
                    val meta = workspace.perform {
                        it.storeFile("folder-cover.${encoded.second}", encoded.first)
                    }
                    val storedId = JSONObject(meta).optString("id")
                    if (storedId.isEmpty()) throw PictureDecodeException(PictureFailure.Message(""))
                    val commands = mutableListOf<JSONObject>()
                    if (!hasFile) {
                        commands.add(
                            command(
                                "page.setFolder",
                                JSONObject().put("id", folderId).put("folder", true),
                            ),
                        )
                    }
                    commands.add(
                        command(
                            "page.setCover",
                            JSONObject().put("id", folderId).put("cover", storedId),
                        ),
                    )
                    workspace.perform {
                        it.applyCommands(
                            commands,
                            if (hasFile) mapOf(folderId to revision) else mapOf(folderId to null),
                        )
                    }
                    var failed = false
                    try {
                        val record = workspace.perform {
                            it.folderLayouts(listOf(folderId)).firstOrNull { layout -> layout.folderId == folderId }
                        }
                        if (record?.error != null) throw IllegalStateException(record.error)
                        val raw = record?.sections ?: emptyList()
                        val current = resolveFolder(raw)
                        if (current.cover != FolderCover.Automatic) {
                            workspace.perform {
                                it.saveFolderLayout(folderId, raw, current.setCover(FolderCover.Automatic).encode())
                            }
                        }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        failed = true
                    }
                    failed
                }
                workspace.scheduleSync()
                savingMessage = false
                busy = false
                onChanged()
                if (layoutFailed) {
                    layoutUnchanged = true
                } else {
                    onDismiss()
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                savingMessage = false
                busy = false
                failure = if (error is PictureDecodeException) error.kind else PictureFailure.Message(error.message.orEmpty())
            }
        }
    }

    ModalBottomSheet(
        onDismissRequest = { if (!busy) onDismiss() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = stringResource(
                    if (start == PictureStart.Remove) R.string.home_folder_cover_label else R.string.home_folder_picture_title,
                ),
                style = MaterialTheme.typography.titleLarge,
                color = colors.ink,
            )
            if (status == CoverStatus.Gradient && start == PictureStart.AdjustCurrent) {
                Text(
                    text = stringResource(R.string.home_folder_cover_gradient),
                    color = colors.secondary,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            if (status == CoverStatus.Missing && start == PictureStart.AdjustCurrent) {
                Text(
                    text = stringResource(R.string.home_folder_cover_missing),
                    color = colors.secondary,
                    style = MaterialTheme.typography.bodyMedium,
                )
                OutlinedButton(
                    onClick = {
                        val path = pageCover ?: return@OutlinedButton
                        if (busy) return@OutlinedButton
                        busy = true
                        failure = null
                        downloadFailed = false
                        scope.launch {
                            try {
                                workspace.sync.download(path)
                                bitmap = loadVaultPicture(workspace, path, SOURCE_EDGE)
                                failure = null
                                onChanged()
                            } catch (error: CancellationException) {
                                throw error
                            } catch (error: PictureDecodeException) {
                                failure = error.kind
                            } catch (error: Throwable) {
                                downloadFailed = true
                            } finally {
                                busy = false
                            }
                        }
                    },
                    enabled = !busy,
                ) {
                    Text(
                        stringResource(
                            if (busy) R.string.home_folder_cover_downloading else R.string.home_folder_cover_download,
                        ),
                    )
                }
            }
            if (layoutUnchanged) {
                Text(
                    text = stringResource(R.string.home_folder_picture_saved_layout_unchanged),
                    color = colors.danger,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            if (downloadFailed) {
                Text(
                    text = stringResource(R.string.home_folder_cover_download_failed),
                    color = colors.danger,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            failure?.let {
                Text(
                    text = pictureFailureText(it),
                    color = colors.danger,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            if (start != PictureStart.Remove) {
                if (loading) {
                    Text(
                        text = stringResource(R.string.home_folder_cover_opening),
                        color = colors.secondary,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                } else if (bitmap != null) {
                    PicturePreview(bitmap = bitmap!!, frame = frame, onFrame = { frame = it })
                    Text(
                        text = stringResource(R.string.home_folder_picture_drag_hint),
                        color = colors.secondary,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        FilterChip(
                            selected = frame.fit == PictureFit.Fill,
                            onClick = { frame = frame.copy(fit = PictureFit.Fill) },
                            enabled = !busy,
                            label = { Text(stringResource(R.string.home_folder_picture_fill)) },
                        )
                        FilterChip(
                            selected = frame.fit == PictureFit.Contain,
                            onClick = { frame = frame.copy(fit = PictureFit.Contain) },
                            enabled = !busy,
                            label = { Text(stringResource(R.string.home_folder_picture_fit)) },
                        )
                        OutlinedButton(
                            onClick = { frame = framingZoomed(frame, -ZOOM_STEP) },
                            enabled = !busy && frame.zoom > 1f,
                        ) {
                            Text(stringResource(R.string.home_folder_picture_zoom_out))
                        }
                        Text(
                            text = stringResource(R.string.home_folder_picture_zoom_value, round(frame.zoom * 100f).toInt()),
                            color = colors.secondary,
                            style = MaterialTheme.typography.labelLarge,
                            modifier = Modifier.align(Alignment.CenterVertically),
                        )
                        OutlinedButton(
                            onClick = { frame = framingZoomed(frame, ZOOM_STEP) },
                            enabled = !busy && frame.zoom < ZOOM_MAX,
                        ) {
                            Text(stringResource(R.string.home_folder_picture_zoom_in))
                        }
                    }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        OutlinedButton(
                            onClick = { frame = framingNudged(frame, bitmap!!.width, bitmap!!.height, -1f, 0f) },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_picture_move_left))
                        }
                        OutlinedButton(
                            onClick = { frame = framingNudged(frame, bitmap!!.width, bitmap!!.height, 1f, 0f) },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_picture_move_right))
                        }
                        OutlinedButton(
                            onClick = { frame = framingNudged(frame, bitmap!!.width, bitmap!!.height, 0f, -1f) },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_picture_move_up))
                        }
                        OutlinedButton(
                            onClick = { frame = framingNudged(frame, bitmap!!.width, bitmap!!.height, 0f, 1f) },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_picture_move_down))
                        }
                        OutlinedButton(
                            onClick = { frame = Framing() },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_picture_reset_position))
                        }
                    }
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(
                            text = stringResource(R.string.home_folder_cover_description),
                            color = colors.secondary,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                        OutlinedButton(
                            onClick = {
                                failure = null
                                launched = true
                                picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                            },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_cover_choose_image))
                        }
                    }
                }
            }
            Row(
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End),
            ) {
                if (layoutUnchanged) {
                    Button(onClick = onDismiss) { Text(stringResource(R.string.home_folder_done)) }
                } else {
                    TextButton(onClick = onDismiss, enabled = !busy) {
                        Text(stringResource(R.string.home_folder_cancel))
                    }
                    if (start != PictureStart.Remove && bitmap != null) {
                        Button(
                            onClick = {
                                if (pageCover != null && start != PictureStart.AdjustCurrent) {
                                    confirmReplace = true
                                } else {
                                    commit()
                                }
                            },
                            enabled = !busy && !loading,
                        ) {
                            Text(
                                stringResource(
                                    if (savingMessage) R.string.home_folder_picture_saving else R.string.home_folder_picture_save,
                                ),
                            )
                        }
                    }
                }
            }
        }
    }

    if (confirmReplace) {
        val text = when (status) {
            CoverStatus.Gradient -> stringResource(R.string.home_folder_picture_confirm_replace_gradient)
            CoverStatus.Image -> stringResource(R.string.home_folder_picture_confirm_replace_picture)
            else -> stringResource(R.string.home_folder_picture_confirm_replace_other)
        }
        AlertDialog(
            onDismissRequest = { confirmReplace = false },
            title = { Text(stringResource(R.string.home_folder_picture_replace_title)) },
            text = { Text(text) },
            confirmButton = {
                TextButton(onClick = { commit() }) {
                    Text(stringResource(R.string.home_folder_picture_replace))
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmReplace = false }) {
                    Text(stringResource(R.string.home_folder_picture_keep))
                }
            },
        )
    }
    if (confirmRemove) {
        AlertDialog(
            onDismissRequest = { if (!busy) onDismiss() },
            text = { Text(stringResource(R.string.home_folder_picture_confirm_remove)) },
            confirmButton = {
                TextButton(onClick = { removeCover() }, enabled = !busy) {
                    Text(stringResource(R.string.home_folder_picture_remove), color = colors.danger)
                }
            },
            dismissButton = {
                TextButton(onClick = onDismiss, enabled = !busy) {
                    Text(stringResource(R.string.home_folder_picture_keep))
                }
            },
        )
    }
}

@Composable
private fun PicturePreview(bitmap: Bitmap, frame: Framing, onFrame: (Framing) -> Unit) {
    val colors = LocalBasaColors.current
    val image = remember(bitmap) { bitmap.asImageBitmap() }
    var canvasSize by remember { mutableStateOf(IntSize.Zero) }
    val currentFrame by rememberUpdatedState(frame)
    val currentOnFrame by rememberUpdatedState(onFrame)
    val currentBitmap by rememberUpdatedState(bitmap)
    val previewDescription = stringResource(R.string.home_folder_picture_preview_desc)
    val shape = RoundedCornerShape(8.dp)
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .aspectRatio(OUT_W.toFloat() / OUT_H.toFloat())
            .clip(shape)
            .background(colors.card)
            .semantics { contentDescription = previewDescription },
    ) {
        ComposeCanvas(
            modifier = Modifier
                .fillMaxWidth()
                .aspectRatio(OUT_W.toFloat() / OUT_H.toFloat())
                .clipToBounds()
                .onSizeChanged { canvasSize = it }
                .pointerInput(Unit) {
                    detectDragGestures { change, dragAmount ->
                        change.consume()
                        val width = canvasSize.width
                        val height = canvasSize.height
                        if (width <= 0 || height <= 0) return@detectDragGestures
                        val dx = dragAmount.x * PREVIEW_W / width.toFloat()
                        val dy = dragAmount.y * PREVIEW_H / height.toFloat()
                        currentOnFrame(
                            framingMoved(currentFrame, currentBitmap.width, currentBitmap.height, dx, dy),
                        )
                    }
                },
        ) {
            val scale = size.width / PREVIEW_W
            val placed = placement(bitmap.width.toFloat(), bitmap.height.toFloat(), frame, PREVIEW_W, PREVIEW_H)
            val dstLeft = round(placed.left * scale).toInt()
            val dstTop = round(placed.top * scale).toInt()
            val dstW = max(1, round(placed.width * scale).toInt())
            val dstH = max(1, round(placed.height * scale).toInt())
            drawImage(
                image = image,
                srcOffset = IntOffset.Zero,
                srcSize = IntSize(bitmap.width, bitmap.height),
                dstOffset = IntOffset(dstLeft, dstTop),
                dstSize = IntSize(dstW, dstH),
                filterQuality = FilterQuality.Medium,
            )
        }
    }
}
