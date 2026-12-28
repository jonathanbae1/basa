package dev.basa.android.editor

import android.content.Context
import android.net.Uri
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Visit
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.LocalBasaColors
import org.json.JSONObject

@Composable
fun PageScreen(workspace: Workspace, navigator: Navigator, visit: Visit, pageId: String) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val services = remember(context) { BasicEditorServices(context) }
    val host = remember(visit.id, pageId) { EditorHost(workspace, visit, services) }
    DisposableEffect(host) {
        workspace.attachEditor(host)
        onDispose { host.release() }
    }
    Box(Modifier.fillMaxSize().background(colors.canvas)) {
        AndroidView(
            factory = { viewContext ->
                EditorWebView(viewContext, host, services).also { host.mount(it) }
            },
            modifier = Modifier.fillMaxSize(),
        )
        val failure = host.failure
        if (failure != null) {
            Surface(
                modifier = Modifier.align(Alignment.TopCenter).padding(12.dp),
                color = colors.elevated,
                shape = RoundedCornerShape(12.dp),
                tonalElevation = 3.dp,
                shadowElevation = 4.dp,
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = failure,
                        modifier = Modifier.weight(1f, fill = false),
                        color = colors.ink,
                    )
                    TextButton(onClick = { host.retry() }) {
                        Text(stringResource(R.string.foundation_retry))
                    }
                }
            }
        } else if (host.openPageId != pageId) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                DelayedActivityMark(
                    kind = ActivityKind.Waiting,
                    label = stringResource(R.string.foundation_editor_loading),
                )
            }
        }
    }
}

@Composable
fun WarmEditor(workspace: Workspace) = Unit

private class BasicEditorServices(context: Context) : EditorServices {
    override val filesBase: String = "https://files.basa.invalid/"
    override val embedBase: String = "https://embed.basa.invalid/"
    override val pendingImports: Int = 0
    override fun intercept(request: WebResourceRequest): WebResourceResponse? = null
    override fun allowFrame(uri: Uri): Boolean = false
    override suspend fun request(type: String, body: JSONObject): Any? = error("Unavailable")
    override fun positionPlayer(body: JSONObject) = Unit
    override fun reset() = Unit
    override fun close() = Unit
}
