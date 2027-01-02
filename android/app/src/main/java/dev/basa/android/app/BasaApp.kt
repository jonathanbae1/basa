package dev.basa.android.app

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.shell.Route
import dev.basa.android.shell.Shell
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.BasaMark
import dev.basa.android.ui.BasaTheme
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.canvasBackground
import kotlinx.coroutines.CancellationException

@Composable
fun BasaApp(application: BasaApplication) {
    val look by application.deviceSettings.look.collectAsState()
    BasaTheme(look) {
        val workspace = application.workspace
        val failure = application.openingFailure
        LaunchedEffect(Unit) {
            try {
                application.awaitWorkspace()
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                // openingFailure drives the retry screen.
            }
        }
        if (workspace != null) {
            LaunchedEffect(workspace.workspaceId) {
                application.pendingNavState?.let { state ->
                    application.pendingNavState = null
                    workspace.navigator.restore(state)
                }
            }
            val activity = LocalContext.current.findActivity()
            val route = workspace.navigator.route
            LaunchedEffect(workspace.workspaceId, route) {
                if (route == Route.Home && !application.fullyDrawnReported) {
                    application.fullyDrawnReported = true
                    activity?.reportFullyDrawn()
                }
            }
            val navigator = workspace.navigator
            LaunchedEffect(workspace.workspaceId, navigator.sheet, navigator.navigating) {
                if (navigator.sheet == null && !navigator.navigating && application.takeGuidePending()) {
                    navigator.show(Sheet.Guide)
                }
            }
            key(workspace.workspaceId) {
                Shell(workspace, workspace.navigator)
            }
        } else if (failure != null) {
            OpeningFailure(failure, onRetry = application::retryOpen)
        } else {
            Box(
                modifier = Modifier.fillMaxSize().canvasBackground(),
                contentAlignment = Alignment.Center,
            ) {
                DelayedActivityMark(
                    kind = ActivityKind.Waiting,
                    label = stringResource(R.string.foundation_workspace_opening),
                )
            }
        }
    }
}

@Composable
private fun OpeningFailure(message: String, onRetry: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxSize().canvasBackground().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        BasaMark(72.dp)
        Spacer(Modifier.height(16.dp))
        Text(
            text = stringResource(R.string.foundation_workspace_open_failed),
            style = MaterialTheme.typography.titleLarge,
            color = colors.ink,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            text = message,
            style = MaterialTheme.typography.bodyLarge,
            color = colors.secondary,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(20.dp))
        Button(onClick = onRetry) {
            Text(stringResource(R.string.foundation_retry))
        }
    }
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
