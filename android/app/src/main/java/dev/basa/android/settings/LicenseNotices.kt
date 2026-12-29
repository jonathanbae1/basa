package dev.basa.android.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private sealed interface NoticesState {
    data object Loading : NoticesState
    data object Failed : NoticesState
    data class Ready(val text: String) : NoticesState
}

@Composable
fun LicenseNotices(onBack: () -> Unit) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    var state by remember { mutableStateOf<NoticesState>(NoticesState.Loading) }
    var reload by remember { mutableIntStateOf(0) }

    LaunchedEffect(reload) {
        state = NoticesState.Loading
        state = try {
            val text = withContext(Dispatchers.IO) {
                context.assets.open("legal/NOTICE.txt").bufferedReader(Charsets.UTF_8).use { it.readText() }
            }
            NoticesState.Ready(text)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            NoticesState.Failed
        }
    }

    Column(modifier = Modifier.fillMaxWidth().fillMaxHeight()) {
        SettingsHeader(title = stringResource(R.string.settings_notices), onBack = onBack)
        Box(modifier = Modifier.fillMaxWidth().weight(1f).padding(horizontal = Space.screen)) {
            when (val current = state) {
                NoticesState.Loading -> {
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(vertical = Space.end),
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ActivityMark(ActivityKind.Checking, Modifier.size(22.dp))
                        Spacer(Modifier.width(Space.inline))
                        Text(
                            stringResource(R.string.foundation_loading),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                    }
                }

                NoticesState.Failed -> {
                    Box(Modifier.fillMaxWidth()) {
                        FailureState(
                            message = context.getString(R.string.settings_notices_failed),
                            onRetry = { reload += 1 },
                        )
                    }
                }

                is NoticesState.Ready -> {
                    if (current.text.isEmpty()) {
                        Text(
                            text = stringResource(R.string.settings_notices_empty),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    } else {
                        val contentScroll = rememberScrollState()
                        Column(
                            modifier = Modifier.fillMaxWidth().verticalScroll(contentScroll).padding(bottom = Space.end),
                        ) {
                            Text(
                                text = stringResource(R.string.settings_notices_gpl),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.ink,
                                modifier = Modifier.fillMaxWidth().padding(bottom = Space.group),
                            )
                            SelectionContainer {
                                Text(
                                    text = current.text,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.ink,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
