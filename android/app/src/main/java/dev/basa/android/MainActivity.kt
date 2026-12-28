package dev.basa.android

import android.os.Bundle
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.lifecycleScope
import java.io.File
import uniffi.basa_ffi.FfiPageNode
import uniffi.basa_ffi.VaultHandle

/** The first milestone: two pages of a disposable workspace in the shared editor, saved by the Rust core. */
class MainActivity : ComponentActivity() {
    private lateinit var host: EditorHost

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG)
        val root = File(filesDir, "workspace")
        for (name in listOf("Typing test.md", "Long page.md")) {
            val file = File(root, name)
            if (!file.exists()) {
                root.mkdirs()
                assets.open("prototype/$name").use { from -> file.outputStream().use(from::copyTo) }
            }
        }
        val vault = VaultHandle.openIn(root.path, File(filesDir, "state").path)
        val pages = vault.pageTree()
        host = EditorHost(this, lifecycleScope, vault)
        pages.firstOrNull { it.path == "Typing test.md" }?.let { host.open(it.id) }
        setContent { MaterialTheme { Prototype(host, pages) } }
    }

    override fun onPause() {
        super.onPause()
        host.leave()
    }
}

@androidx.compose.runtime.Composable
private fun Prototype(host: EditorHost, pages: List<FfiPageNode>) {
    Column(Modifier.fillMaxSize().background(colorResource(R.color.canvas)).safeDrawingPadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp)) {
            for (page in pages) {
                TextButton(onClick = { host.open(page.id) }) {
                    Text(page.title, fontWeight = if (page.id == host.openPage) FontWeight.Bold else FontWeight.Normal)
                }
            }
        }
        host.failure?.let { Text(it, Modifier.padding(horizontal = 20.dp, vertical = 8.dp), color = MaterialTheme.colorScheme.error) }
        AndroidView(factory = { host.view }, modifier = Modifier.fillMaxWidth().weight(1f))
    }
}
