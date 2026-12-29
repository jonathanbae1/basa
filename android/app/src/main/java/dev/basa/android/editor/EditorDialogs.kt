package dev.basa.android.editor

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import java.text.BreakIterator
import java.util.Locale
import org.json.JSONObject

@Composable
fun EditorDialogs(host: EditorHost) {
    val active = host.dialog ?: return
    key(active.token) {
        val request = active.request
        when (request.optString("kind")) {
            "confirm" -> ConfirmDialog(host, request)
            "emoji" -> EmojiDialog(host, request)
            "math", "source" -> SourceDialog(host, request)
        }
    }
}

@Composable
private fun ConfirmDialog(host: EditorHost, request: JSONObject) {
    val colors = LocalBasaColors.current
    val title = (request.opt("title") as? String)?.ifEmpty { null }
        ?: stringResource(R.string.foundation_dialog_title)
    val body = request.opt("body") as? String ?: ""
    val confirmLabel = (request.opt("confirmLabel") as? String)?.ifEmpty { null }
        ?: stringResource(R.string.foundation_dialog_confirm)
    val danger = request.opt("danger") == true
    AlertDialog(
        onDismissRequest = { host.finishDialog(null) },
        properties = DialogProperties(dismissOnBackPress = true, dismissOnClickOutside = false),
        title = { Text(title) },
        text = { Text(body) },
        confirmButton = {
            TextButton(onClick = { host.finishDialog(true) }) {
                Text(confirmLabel, color = if (danger) colors.danger else colors.accent)
            }
        },
        dismissButton = {
            TextButton(onClick = { host.finishDialog(null) }) {
                Text(stringResource(R.string.foundation_dialog_cancel))
            }
        },
    )
}

@Composable
private fun EmojiDialog(host: EditorHost, request: JSONObject) {
    val colors = LocalBasaColors.current
    val title = (request.opt("title") as? String)?.ifEmpty { null }
        ?: stringResource(R.string.foundation_dialog_emoji)
    val current = request.opt("current") as? String
    var text by remember { mutableStateOf((request.opt("value") as? String) ?: current ?: "") }
    val emoji = firstEmojiGrapheme(text)
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(Unit) {
        focus.requestFocus()
        keyboard?.show()
    }
    AlertDialog(
        onDismissRequest = { host.finishDialog(current) },
        properties = DialogProperties(dismissOnBackPress = true, dismissOnClickOutside = false),
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Space.row)) {
                BasaTextField(
                    value = text,
                    onValueChange = { text = it },
                    singleLine = true,
                    textStyle = MaterialTheme.typography.headlineMedium.copy(textAlign = TextAlign.Center),
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                    keyboardOptions = KeyboardOptions(
                        autoCorrectEnabled = false,
                        capitalization = KeyboardCapitalization.None,
                        imeAction = ImeAction.Done,
                    ),
                    keyboardActions = KeyboardActions(onDone = {
                        val value = firstEmojiGrapheme(text)
                        if (value != null) host.finishDialog(value)
                    }),
                )
                if (current != null) {
                    TextButton(onClick = { host.finishDialog(null) }) {
                        Text(stringResource(R.string.foundation_dialog_delete), color = colors.danger)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { host.finishDialog(emoji) }, enabled = emoji != null) {
                Text(stringResource(R.string.foundation_save))
            }
        },
        dismissButton = {
            TextButton(onClick = { host.finishDialog(current) }) {
                Text(stringResource(R.string.foundation_dialog_cancel))
            }
        },
    )
}

@Composable
private fun SourceDialog(host: EditorHost, request: JSONObject) {
    val kind = request.optString("kind")
    val title = (request.opt("title") as? String)?.ifEmpty { null }
        ?: stringResource(if (kind == "math") R.string.foundation_dialog_math else R.string.foundation_dialog_source)
    var text by remember { mutableStateOf(request.opt("value") as? String ?: "") }
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(Unit) {
        focus.requestFocus()
        keyboard?.show()
    }
    AlertDialog(
        onDismissRequest = { host.finishDialog(null) },
        properties = DialogProperties(dismissOnBackPress = true, dismissOnClickOutside = false),
        title = { Text(title) },
        text = {
            BasaTextField(
                value = text,
                onValueChange = { text = it },
                singleLine = false,
                textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace, fontSize = 16.sp),
                modifier = Modifier.fillMaxWidth().heightIn(min = 160.dp, max = 320.dp).focusRequester(focus),
                keyboardOptions = KeyboardOptions(
                    autoCorrectEnabled = false,
                    capitalization = KeyboardCapitalization.None,
                    keyboardType = KeyboardType.Text,
                ),
            )
        },
        confirmButton = {
            TextButton(onClick = { host.finishDialog(text) }) {
                Text(stringResource(R.string.foundation_save))
            }
        },
        dismissButton = {
            TextButton(onClick = { host.finishDialog(null) }) {
                Text(stringResource(R.string.foundation_dialog_cancel))
            }
        },
    )
}

/** First extended grapheme cluster of `text` when it presents as an emoji. */
internal fun firstEmojiGrapheme(text: String): String? {
    if (text.isEmpty()) return null
    val iterator = BreakIterator.getCharacterInstance(Locale.ROOT)
    iterator.setText(text)
    val start = iterator.first()
    val end = iterator.next()
    if (start == BreakIterator.DONE || end == BreakIterator.DONE || end <= start) return null
    val grapheme = text.substring(start, end)
    var index = 0
    var emoji = false
    while (index < grapheme.length) {
        val codePoint = grapheme.codePointAt(index)
        if (codePoint == 0xFE0F || hasEmojiPresentation(codePoint)) emoji = true
        index += Character.charCount(codePoint)
    }
    return if (emoji) grapheme else null
}

private fun hasEmojiPresentation(codePoint: Int): Boolean =
    codePoint in 0x1F000..0x1FAFF ||
        codePoint in 0x2600..0x27BF ||
        codePoint in 0x2300..0x23FF ||
        codePoint in 0x2B00..0x2BFF ||
        codePoint == 0x2705 ||
        codePoint == 0x274C ||
        codePoint == 0x274E ||
        codePoint in 0x2753..0x2755 ||
        codePoint == 0x2757 ||
        codePoint in 0x2795..0x2797 ||
        codePoint == 0x27B0 ||
        codePoint == 0x27BF
