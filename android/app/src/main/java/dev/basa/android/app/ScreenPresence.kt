package dev.basa.android.app

/**
 * Whether a screen of the app is showing. A process started for background work has none, so work that belongs to a
 * visible app, such as the sync poll, must not start there. Used on the main thread only.
 */
internal class ScreenPresence {
    private var shown = false

    fun started() {
        shown = true
    }

    /** Only a real departure: a stop that recreates the activity for a configuration change does not call this. */
    fun stopped() {
        shown = false
    }

    fun ifShown(block: () -> Unit) {
        if (shown) block()
    }

    /** For work that ends a departure: skipped when a screen came back while the departure was still finishing. */
    fun ifHidden(block: () -> Unit) {
        if (!shown) block()
    }
}
