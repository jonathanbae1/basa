package dev.basa.android.folders

import android.graphics.Bitmap
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.Image
import androidx.compose.ui.graphics.asImageBitmap
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PixelCell
import dev.basa.android.ui.folderTones
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal enum class CoverStatus { None, Image, Gradient, Missing, Unreadable, Loading }

internal sealed interface CoverPictureState {
    data object None : CoverPictureState
    data object Gradient : CoverPictureState
    data object Loading : CoverPictureState
    data class Ready(val bitmap: Bitmap) : CoverPictureState
    data class Failed(val status: CoverStatus) : CoverPictureState
}

internal fun CoverPictureState.status(): CoverStatus = when (this) {
    CoverPictureState.None -> CoverStatus.None
    CoverPictureState.Gradient -> CoverStatus.Gradient
    CoverPictureState.Loading -> CoverStatus.Loading
    is CoverPictureState.Ready -> CoverStatus.Image
    is CoverPictureState.Failed -> status
}

/** Reads the folder page's cover picture locally; network downloads happen only when a person asks. */
@Composable
internal fun rememberCoverPicture(
    workspace: Workspace,
    coverPath: String?,
    generation: ULong,
    sharedGeneration: Long,
    reload: Int = 0,
): CoverPictureState {
    val state by produceState<CoverPictureState>(
        initialValue = when {
            coverPath == null -> CoverPictureState.None
            coverPath.startsWith("gradient-") -> CoverPictureState.Gradient
            else -> CoverPictureState.Loading
        },
        coverPath,
        workspace.stateKey,
        generation,
        sharedGeneration,
        reload,
    ) {
        when {
            coverPath == null -> value = CoverPictureState.None
            coverPath.startsWith("gradient-") -> value = CoverPictureState.Gradient
            else -> {
                value = try {
                    CoverPictureState.Ready(loadVaultPicture(workspace, coverPath, DISPLAY_EDGE))
                } catch (error: CancellationException) {
                    throw error
                } catch (error: PictureDecodeException) {
                    CoverPictureState.Failed(
                        when (error.kind) {
                            PictureFailure.Missing -> CoverStatus.Missing
                            PictureFailure.TooLarge, PictureFailure.Unsupported, is PictureFailure.Message -> CoverStatus.Unreadable
                        },
                    )
                } catch (error: Throwable) {
                    CoverPictureState.Failed(CoverStatus.Unreadable)
                }
            }
        }
    }
    return state
}

@Composable
internal fun folderSceneLabel(scene: FolderScene): String = stringResource(
    when (scene) {
        FolderScene.Ridge -> R.string.home_folder_cover_mountains
        FolderScene.Shore -> R.string.home_folder_cover_sea
        FolderScene.Orbit -> R.string.home_folder_cover_planet
        FolderScene.Skyline -> R.string.home_folder_cover_city
        FolderScene.Meadow -> R.string.home_folder_cover_flowers
        FolderScene.Contour -> R.string.home_folder_cover_map
        FolderScene.Weave -> R.string.home_folder_cover_cloth
    },
)

private data class CoverKey(val scene: FolderScene, val ink: FolderInk, val seed: UInt, val cols: Int, val rows: Int)

private class CoverGeometry(val paths: List<Path>) {
    companion object {
        fun build(art: FolderArt, cols: Int, rows: Int): CoverGeometry {
            val packed = coverCells(art, cols, rows)
            val side = if (art.ink == FolderInk.Pixel) 4f else 6f
            val paths = List(FolderTone.entries.size) { Path() }
            for (index in packed.indices) {
                val level = cellLevel(packed[index])
                if (level <= 0) continue
                val tone = cellTone(packed[index])
                val x = (index % cols) * side
                val y = (index / cols) * side
                if (art.ink == FolderInk.Pixel) {
                    paths[tone.ordinal].addRect(
                        androidx.compose.ui.geometry.Rect(x, y, x + side - 1f, y + side - 1f),
                    )
                } else {
                    PixelCell.add(paths[tone.ordinal], level, Offset(x, y), side)
                }
            }
            return CoverGeometry(paths)
        }
    }
}

private object CoverCache {
    private const val MAX_ENTRIES = 96
    private const val MAX_BYTES = 4 * 1024 * 1024
    private val entries = object : LinkedHashMap<CoverKey, CoverGeometry>(16, 0.75f, true) {}
    private var bytes = 0

    private fun sizeOf(key: CoverKey): Int = key.cols * key.rows * 8

    @Synchronized
    fun get(key: CoverKey): CoverGeometry? = entries[key]

    @Synchronized
    fun put(key: CoverKey, value: CoverGeometry) {
        entries[key]?.let { bytes -= sizeOf(key) }
        entries[key] = value
        bytes += sizeOf(key)
        val iterator = entries.entries.iterator()
        while ((entries.size > MAX_ENTRIES || bytes > MAX_BYTES) && iterator.hasNext()) {
            val oldest = iterator.next()
            if (oldest.key == key) continue
            bytes -= sizeOf(oldest.key)
            iterator.remove()
        }
    }
}

/** Draws one folder cover from cached geometry, generating cells off the main thread for visible sizes only. */
@Composable
internal fun FolderCoverView(
    folderId: String,
    art: FolderArt,
    height: Dp,
    modifier: Modifier = Modifier,
) {
    val toneColors = folderTones(folderPaletteIndex(folderId))
    val density = LocalDensity.current
    val side = if (art.ink == FolderInk.Pixel) 4f else 6f
    BoxWithConstraints(
        modifier = modifier.fillMaxWidth().height(height).clipToBounds().clearAndSetSemantics {},
    ) {
        val sidePx = with(density) { side.dp.toPx() }
        val widthPx = with(density) { maxWidth.toPx() }
        val heightPx = with(density) { maxHeight.toPx() }
        val cols = (widthPx / sidePx).toInt()
        val rows = (heightPx / sidePx).toInt()
        var geometry by remember(art, cols, rows) {
            mutableStateOf(if (cols > 0 && rows > 0) CoverCache.get(CoverKey(art.scene, art.ink, art.seed, cols, rows)) else null)
        }
        LaunchedEffect(art, cols, rows) {
            if (geometry == null && cols > 0 && rows > 0) {
                val key = CoverKey(art.scene, art.ink, art.seed, cols, rows)
                val built = withContext(Dispatchers.Default) { CoverGeometry.build(art, cols, rows) }
                CoverCache.put(key, built)
                geometry = built
            }
        }
        val drawing = geometry
        if (drawing != null) {
            val pixelDensity = density.density
            Canvas(Modifier.fillMaxSize()) {
                val gridWidth = cols * sidePx
                val gridHeight = rows * sidePx
                val left = ((size.width - gridWidth) / 2f).toInt().toFloat()
                val top = ((size.height - gridHeight) / 2f).toInt().toFloat()
                withTransform({
                    translate(left, top)
                    scale(pixelDensity, pixelDensity, pivot = Offset.Zero)
                }) {
                    drawing.paths.forEachIndexed { index, path ->
                        drawPath(path, toneColors.getOrElse(index) { toneColors.last() })
                    }
                }
            }
        }
    }
}

/** The page's cover picture drawn as a cover; the caller supplies a ready bitmap. */
@Composable
internal fun FolderCoverImage(bitmap: Bitmap, modifier: Modifier = Modifier) {
    Image(
        bitmap = bitmap.asImageBitmap(),
        contentDescription = null,
        contentScale = ContentScale.Crop,
        modifier = modifier.clearAndSetSemantics {},
    )
}

/** The choose-a-drawn-cover section of the customize panel: seven scenes in the chosen ink, and no cover. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun DrawnCoverPicker(folderId: String, current: FolderCover, onChoose: (FolderCover) -> Unit) {
    val colors = LocalBasaColors.current
    val opened = (current as? FolderCover.Drawn)?.art
    var ink by remember(folderId) { mutableStateOf(opened?.ink ?: FolderInk.Pixel) }
    var batch by remember(folderId) { mutableStateOf(0u) }
    val offers = remember(folderId, ink, batch, opened) { FolderArt.offers(folderId, ink, batch, opened) }
    val selectedArt = (current as? FolderCover.Drawn)?.art

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            FilterChip(
                selected = ink == FolderInk.Pixel,
                onClick = { ink = FolderInk.Pixel },
                label = { Text(stringResource(R.string.home_folder_cover_pixels)) },
            )
            FilterChip(
                selected = ink == FolderInk.Character,
                onClick = { ink = FolderInk.Character },
                label = { Text(stringResource(R.string.home_folder_cover_characters)) },
            )
            if (batch > 0u) {
                OutlinedButton(onClick = { batch -= 1u }) {
                    Text(stringResource(R.string.home_folder_cover_previous))
                }
            }
            OutlinedButton(onClick = { batch += 1u }) {
                Text(stringResource(R.string.home_folder_cover_shuffle))
            }
        }
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val columns = if (maxWidth >= 480.dp) 4 else 2
            val tiles: List<Pair<FolderCover, FolderArt?>> =
                offers.map { FolderCover.Drawn(it) to it } + (FolderCover.Hidden to null)
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (row in tiles.chunked(columns)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        for ((cover, _) in row) {
                            val label = when (cover) {
                                is FolderCover.Drawn -> folderSceneLabel(cover.art.scene)
                                FolderCover.Hidden -> stringResource(R.string.home_folder_cover_none)
                                FolderCover.Automatic -> stringResource(R.string.home_folder_cover)
                            }
                            val isSelected = when (cover) {
                                is FolderCover.Drawn -> selectedArt == cover.art
                                FolderCover.Hidden -> current == FolderCover.Hidden
                                FolderCover.Automatic -> false
                            }
                            Surface(
                                shape = RoundedCornerShape(8.dp),
                                color = colors.card,
                                border = BorderStroke(
                                    if (isSelected) 2.dp else 1.dp,
                                    if (isSelected) colors.accent else colors.line,
                                ),
                                modifier = Modifier
                                    .weight(1f)
                                    .height(78.dp)
                                    .semantics {
                                        contentDescription = label
                                        selected = isSelected
                                    }
                                    .clickable { onChoose(cover) },
                            ) {
                                Column(
                                    modifier = Modifier.fillMaxSize().padding(6.dp),
                                    verticalArrangement = Arrangement.spacedBy(4.dp),
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                ) {
                                    when (cover) {
                                        is FolderCover.Drawn -> FolderCoverView(
                                            folderId = folderId,
                                            art = cover.art,
                                            height = 48.dp,
                                            modifier = Modifier.weight(1f),
                                        )
                                        FolderCover.Hidden, FolderCover.Automatic -> Box(
                                            modifier = Modifier.weight(1f).fillMaxWidth(),
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            Text(
                                                text = stringResource(R.string.home_folder_cover_none),
                                                color = colors.secondary,
                                                style = MaterialTheme.typography.bodySmall,
                                                textAlign = TextAlign.Center,
                                            )
                                        }
                                    }
                                    Text(
                                        text = label,
                                        color = colors.secondary,
                                        style = MaterialTheme.typography.labelSmall,
                                        maxLines = 1,
                                    )
                                }
                            }
                        }
                        repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }
}
