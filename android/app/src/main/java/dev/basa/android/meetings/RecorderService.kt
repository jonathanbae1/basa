package dev.basa.android.meetings

import android.app.Service
import android.content.Intent
import android.os.IBinder

class RecorderService : Service() {
    override fun onBind(intent: Intent): IBinder? = null
}
