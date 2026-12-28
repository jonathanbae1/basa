package dev.basa.android.sync

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import androidx.datastore.preferences.core.Preferences
import dev.basa.android.BuildConfig
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

class SyncStore(context: Context) {
    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    val data: DataStore<Preferences> = PreferenceDataStoreFactory.create(
        scope = scope,
        produceFile = { File(appContext.noBackupFilesDir, FILE_NAME) },
    )

    // Loopback is only for the disposable isolated test installation, never a debug build alone.
    internal val allowTestLoopback: Boolean =
        BuildConfig.DEBUG && appContext.packageName == "dev.basa.android.test"

    private companion object {
        const val FILE_NAME = "basa-sync.preferences_pb"
    }
}
