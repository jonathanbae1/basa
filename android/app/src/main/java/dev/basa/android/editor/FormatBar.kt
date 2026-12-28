package dev.basa.android.editor

import androidx.compose.foundation.horizontalScroll
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import dev.basa.android.R
import dev.basa.android.ui.BasaIconButton
import dev.basa.android.ui.LocalBasaColors
import kotlinx.coroutines.launch
import org.json.JSONObject

/** Native formatting bar shown above the keyboard while the page body (or another field) has it. */
@Composable
fun FormatBar(host: EditorHost) {
    val colors = LocalBasaColors.current
    val state = host.formatState
    val scope = rememberCoroutineScope()
    val keyboard = LocalSoftwareKeyboardController.current
    var linkOpen by remember { mutableStateOf(false) }
    var linkValue by remember { mutableStateOf("") }
    var linkInitial by remember { mutableStateOf<String?>(null) }
    var linkError by remember { mutableStateOf<String?>(null) }

    fun submit(action: String, fields: JSONObject? = null) {
        scope.launch { host.formatAction(action, fields) }
    }

    Surface(color = colors.elevated, tonalElevation = 2.dp, shadowElevation = 2.dp) {
        Row(
            modifier = Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (state.focused) {
                val scrollState = rememberScrollState()
                // Draw the edge fades in the draw phase: reading the scroll state during composition recomposes the
                // bar right after it appears, and that recomposition clears the web view's native focus on Android.
                Box(modifier = Modifier.weight(1f).drawWithContent {
                    drawContent()
                    val fade = 24.dp.toPx()
                    if (scrollState.canScrollBackward) {
                        drawRect(
                            brush = Brush.horizontalGradient(
                                listOf(colors.elevated, colors.elevated.copy(alpha = 0f)),
                                startX = 0f,
                                endX = fade,
                            ),
                            topLeft = Offset.Zero,
                            size = Size(fade, size.height),
                        )
                    }
                    if (scrollState.canScrollForward) {
                        drawRect(
                            brush = Brush.horizontalGradient(
                                listOf(colors.elevated.copy(alpha = 0f), colors.elevated),
                                startX = size.width - fade,
                                endX = size.width,
                            ),
                            topLeft = Offset(size.width - fade, 0f),
                            size = Size(fade, size.height),
                        )
                    }
                }) {
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(scrollState),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    ToolButton(stringResource(R.string.foundation_format_insert), enabled = state.block != "codeBlock") {
                        submit("insert")
                    }
                    ToolButton(
                        stringResource(R.string.foundation_format_todo),
                        active = state.block == "taskList",
                        enabled = state.block != "other",
                    ) {
                        submit(
                            "turnInto",
                            JSONObject().put(
                                "target",
                                JSONObject().put("kind", if (state.block == "taskList") "paragraph" else "taskList"),
                            ),
                        )
                    }
                    BlockMenu(
                        state = state,
                        onTurnInto = { kind, level ->
                            val target = JSONObject().put("kind", kind)
                            if (level != null) target.put("level", level)
                            submit("turnInto", JSONObject().put("target", target))
                        },
                        onStyle = { style -> submit(style) },
                    )
                    ToolButton(stringResource(R.string.foundation_format_ask_agent)) {
                        scope.launch {
                            val ok = host.formatAction("askAgent")
                            if (!ok) host.askAssistantForPage()
                        }
                    }
                    ToolButton(stringResource(R.string.foundation_format_bold), active = "bold" in state.marks) {
                        submit("bold")
                    }
                    ToolButton(stringResource(R.string.foundation_format_italic), active = "italic" in state.marks) {
                        submit("italic")
                    }
                    ToolButton(stringResource(R.string.foundation_format_undo), enabled = state.canUndo) {
                        submit("undo")
                    }
                    ToolButton(stringResource(R.string.foundation_format_redo), enabled = state.canRedo) {
                        submit("redo")
                    }
                    ToolButton(stringResource(R.string.foundation_format_strike), active = "strike" in state.marks) {
                        submit("strike")
                    }
                    ToolButton(stringResource(R.string.foundation_format_code), active = "code" in state.marks) {
                        submit("code")
                    }
                    ToolButton(stringResource(R.string.foundation_format_link), active = "link" in state.marks) {
                        linkInitial = state.href
                        linkValue = state.href.orEmpty()
                        linkOpen = true
                    }
                    ToolButton(
                        stringResource(R.string.foundation_format_page_link),
                        enabled = state.block != "codeBlock",
                    ) {
                        submit("pageLink")
                    }
                    ToolButton(stringResource(R.string.foundation_format_outdent), enabled = state.canOutdent) {
                        submit("outdent")
                    }
                    ToolButton(stringResource(R.string.foundation_format_indent), enabled = state.canIndent) {
                        submit("indent")
                    }
                }
                }
            } else {
                Spacer(Modifier.weight(1f))
            }
            BasaIconButton(
                icon = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                label = stringResource(R.string.foundation_format_hide_keyboard),
            ) {
                scope.launch {
                    host.formatAction("blur")
                    keyboard?.hide()
                }
            }
        }
    }

    if (linkOpen) {
        LinkDialog(
            initialHref = linkInitial,
            value = linkValue,
            onValueChange = { linkValue = it },
            onDismiss = { linkOpen = false },
            onSend = { href ->
                linkOpen = false
                scope.launch {
                    val ok = host.formatAction("link", JSONObject().put("href", href))
                    if (!ok) linkError = "invalid"
                }
            },
        )
    }
    if (linkError != null) {
        AlertDialog(
            onDismissRequest = { linkError = null },
            title = { Text(stringResource(R.string.foundation_format_link)) },
            text = { Text(stringResource(R.string.foundation_link_invalid)) },
            confirmButton = {
                TextButton(onClick = { linkError = null }) { Text(stringResource(R.string.foundation_ok)) }
            },
        )
    }
}

@Composable
private fun ToolButton(
    label: String,
    enabled: Boolean = true,
    active: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    TextButton(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.heightIn(min = 48.dp).widthIn(min = 48.dp),
        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
        colors = ButtonDefaults.textButtonColors(
            containerColor = if (active) colors.selection else colors.elevated,
            contentColor = if (active) colors.accent else colors.ink,
            disabledContainerColor = colors.elevated,
            disabledContentColor = colors.muted,
        ),
    ) {
        Text(label, maxLines = 1, style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
private fun BlockMenu(
    state: EditorFormatState,
    onTurnInto: (String, Int?) -> Unit,
    onStyle: (String) -> Unit,
) {
    val colors = LocalBasaColors.current
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(
            onClick = { open = true },
            enabled = state.block != "other",
            modifier = Modifier.heightIn(min = 48.dp).widthIn(min = 48.dp),
            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
            colors = ButtonDefaults.textButtonColors(
                containerColor = colors.elevated,
                contentColor = colors.ink,
                disabledContentColor = colors.muted,
                disabledContainerColor = colors.elevated,
            ),
        ) {
            Text(stringResource(R.string.foundation_format_block_menu), maxLines = 1, style = MaterialTheme.typography.labelMedium)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            MenuKind(stringResource(R.string.foundation_format_paragraph), state.block == "paragraph") {
                open = false
                onTurnInto("paragraph", null)
            }
            for (level in 1..3) {
                MenuKind(stringResource(R.string.foundation_format_heading, level), state.block == "heading$level") {
                    open = false
                    onTurnInto("heading", level)
                }
            }
            MenuKind(stringResource(R.string.foundation_format_bullet_list), state.block == "bulletList") {
                open = false
                onTurnInto("bulletList", null)
            }
            MenuKind(stringResource(R.string.foundation_format_ordered_list), state.block == "orderedList") {
                open = false
                onTurnInto("orderedList", null)
            }
            MenuKind(stringResource(R.string.foundation_format_task_list), state.block == "taskList") {
                open = false
                onTurnInto("taskList", null)
            }
            MenuKind(stringResource(R.string.foundation_format_checklist), state.block == "checklist") {
                open = false
                onTurnInto("checklist", null)
            }
            MenuKind(stringResource(R.string.foundation_format_toggle), state.block == "toggle") {
                open = false
                onTurnInto("toggle", null)
            }
            MenuKind(stringResource(R.string.foundation_format_blockquote), state.block == "blockquote") {
                open = false
                onTurnInto("blockquote", null)
            }
            MenuKind(stringResource(R.string.foundation_format_code_block), state.block == "codeBlock") {
                open = false
                onTurnInto("codeBlock", null)
            }
            HorizontalDivider()
            MenuKind(stringResource(R.string.foundation_format_underline), "underline" in state.marks) {
                open = false
                onStyle("underline")
            }
            MenuKind(stringResource(R.string.foundation_format_highlight), "highlight" in state.marks) {
                open = false
                onStyle("highlight")
            }
        }
    }
}

@Composable
private fun MenuKind(label: String, active: Boolean, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    DropdownMenuItem(
        text = { Text(label) },
        leadingIcon = if (active) {
            { Icon(ImageVector.vectorResource(R.drawable.foundation_ic_check), contentDescription = null, tint = colors.accent) }
        } else {
            null
        },
        onClick = onClick,
    )
}

@Composable
private fun LinkDialog(
    initialHref: String?,
    value: String,
    onValueChange: (String) -> Unit,
    onDismiss: () -> Unit,
    onSend: (String) -> Unit,
) {
    val urlLabel = stringResource(R.string.foundation_format_link)
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focusRequester.requestFocus() } }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.foundation_format_link)) },
        text = {
            OutlinedTextField(
                value = value,
                onValueChange = onValueChange,
                singleLine = true,
                placeholder = { Text(stringResource(R.string.foundation_link_placeholder)) },
                modifier = Modifier.fillMaxWidth().focusRequester(focusRequester).semantics { contentDescription = urlLabel },
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Uri,
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = {
                    if (value.trim().isNotEmpty()) onSend(value)
                }),
            )
        },
        confirmButton = {
            TextButton(
                onClick = { onSend(value) },
                enabled = value.trim().isNotEmpty(),
            ) {
                Text(
                    stringResource(
                        if (initialHref == null) R.string.foundation_link_add else R.string.foundation_save,
                    ),
                )
            }
        },
        dismissButton = {
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (initialHref != null) {
                    TextButton(onClick = { onSend("") }) {
                        Text(stringResource(R.string.foundation_link_remove))
                    }
                }
                TextButton(onClick = onDismiss) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            }
        },
    )
}
