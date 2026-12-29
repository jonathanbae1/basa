package dev.basa.android.editor

import androidx.annotation.DrawableRes
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.glass
import dev.basa.android.ui.pressSwell
import kotlinx.coroutines.launch
import org.json.JSONObject

/**
 * Native formatting bar shown above the keyboard while the page body (or another field) has it: a capsule of glass with
 * the keys, and the button that hides the keyboard beside it.
 */
@Composable
fun FormatBar(host: EditorHost) {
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

    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.screen),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (state.focused) {
            val scrollState = rememberScrollState()
            Box(Modifier.weight(1f).height(48.dp).glass(elevation = 4.dp)) {
                Row(
                    modifier = Modifier.fadingEnds(scrollState).horizontalScroll(scrollState),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    FormatButton(
                        R.drawable.foundation_ic_add,
                        stringResource(R.string.foundation_format_insert),
                        enabled = state.block != "codeBlock",
                    ) {
                        submit("insert")
                    }
                    FormatButton(
                        R.drawable.editor_ic_todo,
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
                    FormatButton(R.drawable.foundation_ic_assistant, stringResource(R.string.foundation_format_ask_agent)) {
                        scope.launch {
                            val ok = host.formatAction("askAgent")
                            if (!ok) host.askAssistantForPage()
                        }
                    }
                    FormatButton(
                        R.drawable.editor_ic_bold,
                        stringResource(R.string.foundation_format_bold),
                        active = "bold" in state.marks,
                    ) {
                        submit("bold")
                    }
                    FormatButton(
                        R.drawable.editor_ic_italic,
                        stringResource(R.string.foundation_format_italic),
                        active = "italic" in state.marks,
                    ) {
                        submit("italic")
                    }
                    FormatButton(
                        R.drawable.editor_ic_undo,
                        stringResource(R.string.foundation_format_undo),
                        enabled = state.canUndo,
                    ) {
                        submit("undo")
                    }
                    FormatButton(
                        R.drawable.editor_ic_redo,
                        stringResource(R.string.foundation_format_redo),
                        enabled = state.canRedo,
                    ) {
                        submit("redo")
                    }
                    FormatButton(
                        R.drawable.editor_ic_strike,
                        stringResource(R.string.foundation_format_strike),
                        active = "strike" in state.marks,
                    ) {
                        submit("strike")
                    }
                    FormatButton(
                        R.drawable.editor_ic_code,
                        stringResource(R.string.foundation_format_code),
                        active = "code" in state.marks,
                    ) {
                        submit("code")
                    }
                    FormatButton(
                        R.drawable.editor_ic_link,
                        stringResource(R.string.foundation_format_link),
                        active = "link" in state.marks,
                    ) {
                        linkInitial = state.href
                        linkValue = state.href.orEmpty()
                        linkOpen = true
                    }
                    FormatButton(
                        R.drawable.foundation_ic_doc,
                        stringResource(R.string.foundation_format_page_link),
                        enabled = state.block != "codeBlock",
                    ) {
                        submit("pageLink")
                    }
                    FormatButton(
                        R.drawable.editor_ic_outdent,
                        stringResource(R.string.foundation_format_outdent),
                        enabled = state.canOutdent,
                    ) {
                        submit("outdent")
                    }
                    FormatButton(
                        R.drawable.editor_ic_indent,
                        stringResource(R.string.foundation_format_indent),
                        enabled = state.canIndent,
                    ) {
                        submit("indent")
                    }
                }
            }
        } else {
            Spacer(Modifier.weight(1f))
        }
        Box(Modifier.size(48.dp).glass(elevation = 4.dp)) {
            FormatButton(R.drawable.editor_ic_keyboard_hide, stringResource(R.string.foundation_format_hide_keyboard)) {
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

/**
 * Fades the content out at each end that has more to scroll to. The scroll position is read while drawing only: reading
 * it during composition recomposes the bar right after it appears, and that clears the web view's native focus.
 */
private fun Modifier.fadingEnds(scroll: ScrollState): Modifier = this
    .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
    .drawWithContent {
        drawContent()
        val fade = 24.dp.toPx()
        if (scroll.canScrollBackward) {
            drawRect(
                brush = Brush.horizontalGradient(listOf(Color.Transparent, Color.Black), startX = 0f, endX = fade),
                size = Size(fade, size.height),
                blendMode = BlendMode.DstIn,
            )
        }
        if (scroll.canScrollForward) {
            drawRect(
                brush = Brush.horizontalGradient(
                    listOf(Color.Black, Color.Transparent),
                    startX = size.width - fade,
                    endX = size.width,
                ),
                topLeft = Offset(size.width - fade, 0f),
                size = Size(fade, size.height),
                blendMode = BlendMode.DstIn,
            )
        }
    }

/** One key of the bar. Its name is semantic text rather than a description, so it reads as the button's label. */
@Composable
private fun FormatButton(
    @DrawableRes icon: Int,
    label: String,
    active: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    Box(
        modifier = Modifier
            .size(48.dp)
            .clickable(interactionSource = source, indication = null, enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { if (active) selected = true }
            .pressSwell(source, 0.88f)
            .drawBehind {
                if (active) drawCircle(colors.selection, radius = 20.dp.toPx())
                if (pressed) drawCircle(colors.ink.copy(alpha = 0.14f), radius = 20.dp.toPx())
            },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.semantics { text = AnnotatedString(label) }) {
            Icon(
                imageVector = ImageVector.vectorResource(icon),
                contentDescription = null,
                tint = if (active) colors.accent else colors.ink,
                modifier = Modifier.size(22.dp).alpha(if (enabled) 1f else 0.35f),
            )
        }
    }
}

@Composable
private fun BlockMenu(
    state: EditorFormatState,
    onTurnInto: (String, Int?) -> Unit,
    onStyle: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }

    fun turnInto(kind: String, level: Int? = null) {
        open = false
        onTurnInto(kind, level)
    }

    fun style(action: String) {
        open = false
        onStyle(action)
    }

    Box {
        FormatButton(
            R.drawable.editor_ic_blocks,
            stringResource(R.string.foundation_format_block_menu),
            enabled = state.block != "other",
        ) {
            open = true
        }
        BasaDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            MenuSection(stringResource(R.string.foundation_format_turn_into))
            MenuKind(R.drawable.editor_ic_paragraph, stringResource(R.string.foundation_format_paragraph), state.block == "paragraph") {
                turnInto("paragraph")
            }
            listOf(R.drawable.editor_ic_heading1, R.drawable.editor_ic_heading2, R.drawable.editor_ic_heading3)
                .forEachIndexed { index, icon ->
                    val level = index + 1
                    MenuKind(icon, stringResource(R.string.foundation_format_heading, level), state.block == "heading$level") {
                        turnInto("heading", level)
                    }
                }
            MenuKind(R.drawable.editor_ic_bullets, stringResource(R.string.foundation_format_bullet_list), state.block == "bulletList") {
                turnInto("bulletList")
            }
            MenuKind(R.drawable.editor_ic_numbers, stringResource(R.string.foundation_format_ordered_list), state.block == "orderedList") {
                turnInto("orderedList")
            }
            MenuKind(R.drawable.editor_ic_todo, stringResource(R.string.foundation_format_task_list), state.block == "taskList") {
                turnInto("taskList")
            }
            MenuKind(R.drawable.editor_ic_checklist, stringResource(R.string.foundation_format_checklist), state.block == "checklist") {
                turnInto("checklist")
            }
            MenuKind(R.drawable.editor_ic_toggle, stringResource(R.string.foundation_format_toggle), state.block == "toggle") {
                turnInto("toggle")
            }
            MenuKind(R.drawable.editor_ic_quote, stringResource(R.string.foundation_format_blockquote), state.block == "blockquote") {
                turnInto("blockquote")
            }
            MenuKind(R.drawable.editor_ic_code_block, stringResource(R.string.foundation_format_code_block), state.block == "codeBlock") {
                turnInto("codeBlock")
            }
            HorizontalDivider()
            MenuSection(stringResource(R.string.foundation_format_style))
            MenuKind(R.drawable.editor_ic_underline, stringResource(R.string.foundation_format_underline), "underline" in state.marks) {
                style("underline")
            }
            MenuKind(R.drawable.editor_ic_highlight, stringResource(R.string.foundation_format_highlight), "highlight" in state.marks) {
                style("highlight")
            }
        }
    }
}

@Composable
private fun MenuSection(title: String) {
    Text(
        text = title,
        style = MaterialTheme.typography.bodySmall,
        color = LocalBasaColors.current.secondary,
        modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading).semantics { heading() },
    )
}

/** A menu row; its icon gives way to a check mark while the caret is in that kind. */
@Composable
private fun MenuKind(@DrawableRes icon: Int, label: String, active: Boolean, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    DropdownMenuItem(
        text = { Text(label) },
        leadingIcon = {
            Icon(
                imageVector = ImageVector.vectorResource(if (active) R.drawable.foundation_ic_check else icon),
                contentDescription = null,
                tint = if (active) colors.accent else colors.secondary,
                modifier = Modifier.size(20.dp),
            )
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
            BasaTextField(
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
            Row {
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
