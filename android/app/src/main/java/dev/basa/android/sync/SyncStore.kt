package dev.basa.android.sync

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences

class SyncStore(context: Context) {
    val data: DataStore<Preferences> get() = error("Unavailable")
}
