package dev.basa.android.capture

import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import dev.basa.android.R
import dev.basa.android.app.captureIntent

class CaptureTile : TileService() {
    override fun onStartListening() {
        super.onStartListening()
        val tile = qsTile ?: return
        tile.label = getString(R.string.assist_quick_capture)
        tile.contentDescription = getString(R.string.assist_quick_capture)
        tile.icon = Icon.createWithResource(this, R.drawable.assist_capture)
        tile.state = Tile.STATE_ACTIVE
        tile.updateTile()
    }

    override fun onClick() {
        super.onClick()
        unlockAndRun {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                startActivityAndCollapse(capturePendingIntent(this, task = false, requestCode = TILE_REQUEST_CODE))
            } else {
                val intent = captureIntent(this, task = false).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                // Android 13 and earlier have only the Intent overload.
                @Suppress("DEPRECATION", "StartActivityAndCollapseDeprecated")
                startActivityAndCollapse(intent)
            }
        }
    }

    private companion object {
        const val TILE_REQUEST_CODE = 4101
    }
}
