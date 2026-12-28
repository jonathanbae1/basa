package dev.basa.android.ui

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View

enum class Feedback { Selection, Success, Warning, Error, Snap, Lift, Drop, Threshold }

fun View.feedback(kind: Feedback) {
    val constant = when (kind) {
        Feedback.Selection -> HapticFeedbackConstants.CONTEXT_CLICK
        Feedback.Success -> HapticFeedbackConstants.CONFIRM
        Feedback.Warning -> HapticFeedbackConstants.LONG_PRESS
        Feedback.Error -> HapticFeedbackConstants.REJECT
        Feedback.Snap -> HapticFeedbackConstants.CLOCK_TICK
        Feedback.Lift -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            HapticFeedbackConstants.GESTURE_START
        } else {
            HapticFeedbackConstants.VIRTUAL_KEY
        }
        Feedback.Drop -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            HapticFeedbackConstants.GESTURE_END
        } else {
            HapticFeedbackConstants.KEYBOARD_TAP
        }
        Feedback.Threshold -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE
        } else {
            HapticFeedbackConstants.LONG_PRESS
        }
    }
    performHapticFeedback(constant)
}
