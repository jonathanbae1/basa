package dev.basa.android.sync

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.await
import androidx.work.workDataOf
import dev.basa.android.app.BasaApplication
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CancellationException

class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val key = inputData.getString(KEY_STATE) ?: return Result.failure()
        val app = applicationContext as? BasaApplication ?: return Result.failure()
        val workspace = try {
            app.awaitWorkspace()
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            return retryOrFail()
        }
        if (workspace.stateKey != key) return Result.success()
        val result = try {
            workspace.sync.synchronize(Trigger.WORKER)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            return retryOrFail()
        }
        return when (result) {
            SyncResult.RETRY, SyncResult.WAITING -> retryOrFail()
            SyncResult.ATTENTION -> Result.failure()
            SyncResult.DONE, SyncResult.LOCAL,
            SyncResult.HELD, SyncResult.PENDING -> Result.success()
        }
    }

    private fun retryOrFail(): Result =
        if (runAttemptCount + 1 < MAX_ATTEMPTS) Result.retry() else Result.failure()

    internal companion object {
        const val KEY_STATE = "stateKey"
        private const val MAX_ATTEMPTS = 3
    }
}

class SyncWork(context: Context) {
    private val appContext = context.applicationContext
    private val manager: WorkManager get() = WorkManager.getInstance(appContext)

    suspend fun schedule(key: String) {
        val request = PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES)
            .setConstraints(unmetered())
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, BACKOFF_MS, TimeUnit.MILLISECONDS)
            .setInputData(workDataOf(SyncWorker.KEY_STATE to key))
            .build()
        manager.enqueueUniquePeriodicWork(periodicName(key), ExistingPeriodicWorkPolicy.KEEP, request).await()
    }

    suspend fun catchUp(key: String) {
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setConstraints(unmetered())
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, BACKOFF_MS, TimeUnit.MILLISECONDS)
            .setInputData(workDataOf(SyncWorker.KEY_STATE to key))
            .build()
        manager.enqueueUniqueWork(catchUpName(key), ExistingWorkPolicy.KEEP, request).await()
    }

    suspend fun cancel(key: String) {
        var failure: Throwable? = null
        for (name in listOf(periodicName(key), catchUpName(key))) {
            try {
                manager.cancelUniqueWork(name).await()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (failure == null) failure = error
            }
        }
        failure?.let { throw it }
    }

    private fun unmetered() = Constraints.Builder()
        .setRequiredNetworkType(NetworkType.UNMETERED)
        .build()

    private fun periodicName(key: String) = "hub-periodic:$key"
    private fun catchUpName(key: String) = "hub-catchup:$key"

    private companion object {
        const val BACKOFF_MS = 30_000L
    }
}
