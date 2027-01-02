package dev.basa.android.app

import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.appcompat.app.AppCompatActivity
import dev.basa.android.BuildConfig
import dev.basa.android.capture.ShareActivity
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async
import kotlinx.coroutines.launch

class MainActivity : AppCompatActivity() {
    private lateinit var app: BasaApplication
    private var resumed = false
    private var pauseFlush: Deferred<Unit>? = null
    private var lastReceipt: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        app = application as BasaApplication
        enableEdgeToEdge()
        if (BuildConfig.DEBUG) WebView.setWebContentsDebuggingEnabled(true)
        if (savedInstanceState != null) {
            lastReceipt = savedInstanceState.getString(KEY_RECEIPT)
            if (app.workspace == null) app.pendingNavState = savedInstanceState.getBundle(KEY_NAV)
            val restored = lastReceipt
            if (restored != null) {
                reattachReceipt(intent, restored)
            }
        } else {
            consumeIntent(intent, restoredId = null)
        }
        setContent { BasaApp(app) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        consumeIntent(intent, restoredId = null)
    }

    private fun consumeIntent(intent: Intent?, restoredId: String?) {
        if (intent == null) return
        val receipt = try {
            ShareActivity.receive(this, intent, restoredId)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            app.reportWhenReady(error)
            null
        }
        if (receipt != null) {
            lastReceipt = receipt
            return
        }
        if (restoredId != null) return
        app.queueArrival(Intent(intent))
    }

    private fun reattachReceipt(intent: Intent?, receipt: String) {
        if (intent == null) return
        try {
            ShareActivity.receive(this, intent, receipt)?.let { lastReceipt = it }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            app.reportWhenReady(error)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        lastReceipt?.let { outState.putString(KEY_RECEIPT, it) }
        app.workspace?.navigator?.save()?.let { outState.putBundle(KEY_NAV, it) }
    }

    override fun onStart() {
        super.onStart()
        app.screen.started()
    }

    override fun onResume() {
        super.onResume()
        if (resumed) return
        resumed = true
        app.processScope.launch {
            try {
                val workspace = app.awaitWorkspace()
                workspace.activate()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                app.workspace?.report(error)
            }
        }
    }

    override fun onPause() {
        super.onPause()
        resumed = false
        val workspace = app.workspace ?: return
        pauseFlush = app.processScope.async {
            try {
                workspace.assistant.flushDraft()
                workspace.flushEditor()
                workspace.navigator.persistView()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                throw error
            }
        }
    }

    override fun onStop() {
        super.onStop()
        if (isChangingConfigurations) {
            pauseFlush = null
            return
        }
        app.screen.stopped()
        val flush = pauseFlush
        pauseFlush = null
        val workspace = app.workspace ?: return
        app.processScope.launch {
            try {
                if (flush != null) flush.await() else workspace.flushEditor()
                app.screen.ifHidden { workspace.sync.foreground(false) }
                workspace.sync.leaving()
                workspace.reminders.settle()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                // A failed flush is reported by the pause job; departure sync stays suppressed.
                if (flush == null) workspace.report(error)
            }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        window.decorView.requestLayout()
        window.decorView.invalidate()
        app.processScope.launch {
            val workspace = app.workspace ?: return@launch
            try {
                workspace.preferencesChanged()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    override fun onDestroy() {
        pauseFlush = null
        super.onDestroy()
    }

    private companion object {
        const val KEY_RECEIPT = "foundation.receipt"
        const val KEY_NAV = "foundation.nav"
    }
}
