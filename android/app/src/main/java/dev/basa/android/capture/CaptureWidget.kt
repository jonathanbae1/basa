package dev.basa.android.capture

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.widget.RemoteViews
import dev.basa.android.R

class CaptureWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, appWidgetManager: AppWidgetManager, appWidgetIds: IntArray) {
        for (appWidgetId in appWidgetIds) {
            val views = RemoteViews(context.packageName, R.layout.assist_capture_widget)
            views.setOnClickPendingIntent(
                R.id.assist_capture_widget_root,
                capturePendingIntent(context, task = false, requestCode = WIDGET_REQUEST_BASE + appWidgetId),
            )
            appWidgetManager.updateAppWidget(appWidgetId, views)
        }
    }

    private companion object {
        const val WIDGET_REQUEST_BASE = 4200
    }
}
