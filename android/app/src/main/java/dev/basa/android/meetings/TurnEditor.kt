package dev.basa.android.meetings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import dev.basa.android.R
import dev.basa.android.ui.LocalBasaColors
import kotlin.math.max

/** Edit one saved turn: speaker labels, or splitting or merging turns without touching the page's marks. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TurnEditor(
    draft: TurnDraft,
    onSave: (Change) -> Unit,
    onCancel: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val line = draft.content.transcript.getOrNull(draft.id) ?: return
    val boundaries = remember(line.text) { graphemeBoundaries(line.text) }
    val graphemeCount = (boundaries.size - 1).coerceAtLeast(0)
    val canSplit = graphemeCount > 1
    val canMerge = draft.content.canMerge(draft.id)
    val unknown = stringResource(R.string.meetings_unknown_speaker)

    var mode by remember(draft.id) { mutableStateOf(Mode.Speaker) }
    var name by remember(draft.id) { mutableStateOf(line.speaker ?: "") }
    var all by remember(draft.id) { mutableStateOf(false) }
    var boundary by remember(draft.id) {
        mutableIntStateOf(if (graphemeCount > 1) max(1, graphemeCount / 2).coerceAtMost(graphemeCount - 1) else 1)
    }
    val label = name.trim()
    val sameCount = draft.content.transcript.count { it.speaker == line.speaker }

    Dialog(onDismissRequest = onCancel) {
        Surface(
            shape = MaterialTheme.shapes.extraLarge,
            color = colors.canvas,
            contentColor = colors.ink,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 640.dp)
                    .verticalScroll(rememberScrollState())
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(
                    text = stringResource(R.string.meetings_turn_editor_title),
                    style = MaterialTheme.typography.titleLarge,
                )
                val options = buildList {
                    add(Mode.Speaker)
                    if (canSplit) add(Mode.Split)
                    if (canMerge) add(Mode.Merge)
                }
                SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
                    options.forEachIndexed { index, option ->
                        SegmentedButton(
                            selected = mode == option,
                            onClick = { mode = option },
                            shape = SegmentedButtonDefaults.itemShape(index = index, count = options.size),
                        ) {
                            Text(
                                text = stringResource(
                                    when (option) {
                                        Mode.Speaker -> R.string.meetings_speaker
                                        Mode.Split -> R.string.meetings_split
                                        Mode.Merge -> R.string.meetings_merge
                                    },
                                ),
                            )
                        }
                    }
                }
                when (mode) {
                    Mode.Speaker -> {
                        Text(
                            text = line.clock,
                            style = MaterialTheme.typography.labelLarge,
                            color = colors.secondary,
                        )
                        Text(text = line.text, style = MaterialTheme.typography.bodyLarge)
                        OutlinedTextField(
                            value = name,
                            onValueChange = { value ->
                                if (!value.contains('\n') && !value.contains('\r')) name = value
                            },
                            label = { Text(unknown) },
                            singleLine = true,
                            keyboardOptions = KeyboardOptions(
                                autoCorrectEnabled = false,
                                imeAction = ImeAction.Done,
                            ),
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            TextButton(onClick = { name = "" }) {
                                Text(unknown)
                            }
                            TextButton(onClick = { name = "Overlap" }) {
                                Text(stringResource(R.string.meetings_overlap))
                            }
                        }
                        if (sameCount > 1) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Checkbox(checked = all, onCheckedChange = { all = it })
                                Spacer(Modifier.width(8.dp))
                                Text(
                                    text = stringResource(
                                        R.string.meetings_all_turns_by,
                                        sameCount,
                                        line.speaker ?: unknown,
                                    ),
                                    style = MaterialTheme.typography.bodyMedium,
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                        Text(
                            text = stringResource(R.string.meetings_speaker_hint),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    }
                    Mode.Split -> {
                        val cut = boundaries.getOrElse(boundary) { line.text.length }
                        Text(
                            text = line.text.substring(0, cut.coerceIn(0, line.text.length)),
                            style = MaterialTheme.typography.bodyLarge,
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            IconButton(
                                onClick = { if (boundary > 1) boundary -= 1 },
                                enabled = boundary > 1,
                            ) {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                                    contentDescription = stringResource(R.string.meetings_split_earlier),
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                            Text(
                                text = stringResource(R.string.meetings_split_position, boundary),
                                style = MaterialTheme.typography.bodyMedium,
                                fontFamily = FontFamily.Monospace,
                                textAlign = TextAlign.Center,
                                modifier = Modifier.weight(1f),
                            )
                            IconButton(
                                onClick = { if (boundary < graphemeCount - 1) boundary += 1 },
                                enabled = boundary < graphemeCount - 1,
                            ) {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                                    contentDescription = stringResource(R.string.meetings_split_later),
                                    modifier = Modifier.size(20.dp).graphicsLayer { rotationZ = 180f },
                                )
                            }
                        }
                        Text(
                            text = line.text.substring(cut.coerceIn(0, line.text.length)),
                            style = MaterialTheme.typography.bodyLarge,
                        )
                        Text(
                            text = stringResource(R.string.meetings_split_footer, line.clock),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    }
                    Mode.Merge -> {
                        val next = draft.content.transcript.getOrNull(draft.id + 1)
                        if (next != null) {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(
                                    text = "${line.clock}  ${line.text}",
                                    style = MaterialTheme.typography.bodyLarge,
                                )
                                Text(
                                    text = "${next.clock}  ${next.speaker ?: unknown}: ${next.text}",
                                    style = MaterialTheme.typography.bodyLarge,
                                )
                            }
                            Text(
                                text = stringResource(R.string.meetings_merge_footer, line.speaker ?: unknown),
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.secondary,
                            )
                        }
                    }
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.End,
                ) {
                    TextButton(onClick = onCancel) {
                        Text(stringResource(R.string.foundation_cancel))
                    }
                    Spacer(Modifier.width(8.dp))
                    TextButton(
                        onClick = {
                            when (mode) {
                                Mode.Speaker -> onSave(Change.Rename(label, all))
                                Mode.Split -> onSave(Change.Split(boundary))
                                Mode.Merge -> onSave(Change.MergeNext)
                            }
                        },
                        enabled = mode != Mode.Speaker || label != (line.speaker ?: ""),
                    ) {
                        Text(stringResource(R.string.meetings_save))
                    }
                }
            }
        }
    }
}

private enum class Mode { Speaker, Split, Merge }
