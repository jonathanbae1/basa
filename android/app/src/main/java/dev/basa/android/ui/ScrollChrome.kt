package dev.basa.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.math.max
import kotlin.math.min

class ScrollChrome {
    var compact by mutableStateOf(false)
        private set
    var titleHidden by mutableStateOf(false)
        private set
    var topInset by mutableStateOf(0f)
        private set
    var bottomInset by mutableStateOf(0f)
        private set
    private var turningPoint = 0f

    fun setInsets(top: Float, bottom: Float) {
        if (top.isFinite() && top >= 0f) topInset = top
        if (bottom.isFinite() && bottom >= 0f) bottomInset = bottom
    }

    fun scrolled(top: Float) {
        if (!top.isFinite()) return
        val y = max(0f, top)
        if (y <= 16f) {
            reset()
            return
        }
        if (!titleHidden && y > 48f) titleHidden = true
        if (titleHidden && y < 36f) titleHidden = false
        if (compact) {
            turningPoint = max(turningPoint, y)
            if (turningPoint - y < 12f) return
            expand()
        } else {
            turningPoint = min(turningPoint, y)
            if (y <= 48f || y - turningPoint < 16f) return
            compact = true
        }
        turningPoint = y
    }

    fun expand() {
        compact = false
    }

    fun reset() {
        expand()
        titleHidden = false
        turningPoint = 0f
    }
}
