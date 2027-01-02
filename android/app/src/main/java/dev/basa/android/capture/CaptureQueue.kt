package dev.basa.android.capture

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.snapshotFlow
import dev.basa.android.R
import dev.basa.android.app.BasaApplication
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONException
import uniffi.basa_ffi.FfiCaptureFile
import uniffi.basa_ffi.VaultException

enum class CaptureStage { Receiving, Draft, Ready, Delivered }

enum class CaptureSlotStage { Waiting, Copying, Ready, Failed }

enum class CaptureProblem {
    Unsupported,
    LostAccess,
    Interrupted,
    TooLarge,
    TooManyParts,
    NoSpace,
    Unreadable,
    MissingParent,
    DeliveryFailed,
    StorageFailed,
    Unavailable,
}

@Immutable
data class CaptureSlot(
    val index: Int,
    val displayName: String,
    val bytes: Long,
    val totalBytes: Long?,
    val progress: Float,
    val problem: CaptureProblem?,
    val stage: CaptureSlotStage,
    val uri: Uri?,
)

@Immutable
data class CaptureDraft(
    val id: String,
    val originalText: String,
    val text: String,
    val task: Boolean,
    val incoming: Boolean,
    val parentId: String?,
    val slots: List<CaptureSlot>,
    val stage: CaptureStage,
    val problem: CaptureProblem?,
    val savedPageId: String?,
)

internal class CaptureException(message: String, cause: Throwable? = null) : Exception(message, cause)

internal class SharedPayload(
    val text: String,
    val attachments: List<SharedAttachment>,
)

internal class SharedAttachment(
    val uri: Uri?,
    val problem: CaptureProblem?,
)

internal sealed interface SharedItem {
    data class Text(val value: String) : SharedItem
    data class Attachment(val uri: Uri?, val problem: CaptureProblem?) : SharedItem
}

private const val VAULT_EXTENSION_CHARS = 9

/** The vault's own rule: everything but ASCII letters and digits is dropped from the extension first. */
internal fun isPageName(name: String): Boolean {
    val dot = name.lastIndexOf('.')
    if (dot <= 0) return false
    val extension = name.substring(dot + 1)
        .filter { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' }
        .take(VAULT_EXTENSION_CHARS)
        .lowercase()
    return extension == "md" || extension == "canvas"
}

/**
 * Process-owned capture controller. Drafts arrive before a vault opens; only an explicit
 * save binds one to a workspace and queues it for replay.
 */
object CaptureQueue {
    private const val BUFFER_SIZE = 64 * 1024
    private const val PROGRESS_INTERVAL_NS = 80_000_000L
    private const val MAX_DISPLAY_NAME = 200

    @Volatile private var app: BasaApplication? = null
    @Volatile private var store: CaptureStore? = null
    @Volatile private var activeWorkspace: Workspace? = null
    @Volatile private var activeNavigator: Navigator? = null
    @Volatile private var presenterNav: Navigator? = null
    private var presenterJob: Job? = null

    private val flows = ConcurrentHashMap<String, MutableStateFlow<CaptureDraft>>()
    private val records = ConcurrentHashMap<String, CaptureReceipt>()
    private val stateLocks = ConcurrentHashMap<String, Any>()
    private val opLocks = ConcurrentHashMap<String, Mutex>()
    private val copyTokens = ConcurrentHashMap<String, AtomicLong>()
    private val copyJobs = ConcurrentHashMap<String, Job>()
    private val shareJobs = ConcurrentHashMap<String, Job>()
    private val liveParts = ConcurrentHashMap.newKeySet<String>()
    private val persistedDrafts = ConcurrentHashMap.newKeySet<String>()
    private val tokenSource = AtomicLong()
    private val drainMutex = Mutex()
    private val pendingErrors = ConcurrentLinkedQueue<Throwable>()
    private val reportedUnreadable = ConcurrentHashMap.newKeySet<String>()
    private val reportedCleanup = ConcurrentHashMap.newKeySet<String>()

    private val queueLock = Any()
    private val activationQueue = LinkedHashSet<String>()
    private val activationSeen = HashSet<String>()

    private sealed interface DeliverOutcome {
        data object Delivered : DeliverOutcome
        data class MissingParent(val error: VaultException.PageNotFound) : DeliverOutcome
        data class Queued(val failure: Throwable?) : DeliverOutcome
    }

    private class SlotFailure(val problem: CaptureProblem) : Exception()

    fun init(context: Context) {
        val application = context.applicationContext as? BasaApplication ?: return
        if (app === application) return
        app = application
        store = CaptureStore(File(application.noBackupFilesDir, "captures"))
    }

    fun begin(task: Boolean): String {
        val store = store ?: error("Unavailable")
        val id = allocateId(store)
        val draft = CaptureDraft(
            id = id,
            originalText = "",
            text = "",
            task = task,
            incoming = false,
            parentId = null,
            slots = emptyList(),
            stage = CaptureStage.Draft,
            problem = null,
            savedPageId = null,
        )
        flows[id] = MutableStateFlow(draft)
        records[id] = CaptureReceipt(
            id = id,
            status = CaptureStatus.Draft,
            incoming = false,
            task = task,
            originalText = "",
            text = "",
            parentId = null,
            vault = null,
            title = null,
            nowMs = null,
            createdMs = System.currentTimeMillis(),
            parts = emptyList(),
            problem = null,
        )
        return id
    }

    internal fun enqueueShare(application: BasaApplication, payload: SharedPayload): String {
        val store = store ?: error("Unavailable")
        val id = allocateId(store)
        val fallback = application.getString(R.string.assist_attachment_numbered)
        val now = System.currentTimeMillis()
        val truncated = payload.attachments.size > CAPTURE_MAX_PARTS
        val attachments = if (truncated) payload.attachments.take(CAPTURE_MAX_PARTS) else payload.attachments
        val manifestProblem = if (truncated) CaptureProblem.TooManyParts else null
        val parts = ArrayList<CapturePart>(attachments.size)
        val slots = ArrayList<CaptureSlot>(attachments.size)
        attachments.forEachIndexed { index, attachment ->
            val name = fallback.format(index + 1)
            if (attachment.uri == null || attachment.problem != null) {
                val problem = attachment.problem ?: CaptureProblem.Unsupported
                parts.add(CapturePart(index, name, 0, null, false, problem))
                slots.add(CaptureSlot(index, name, 0, null, 0f, problem, CaptureSlotStage.Failed, null))
            } else {
                parts.add(CapturePart(index, name, 0, null, false, null))
                slots.add(CaptureSlot(index, name, 0, null, 0f, null, CaptureSlotStage.Waiting, attachment.uri))
            }
        }
        val draft = CaptureDraft(
            id = id,
            originalText = payload.text,
            text = payload.text,
            task = false,
            incoming = true,
            parentId = null,
            slots = slots,
            stage = CaptureStage.Receiving,
            problem = manifestProblem,
            savedPageId = null,
        )
        flows[id] = MutableStateFlow(draft)
        records[id] = CaptureReceipt(
            id = id,
            status = CaptureStatus.Draft,
            incoming = true,
            task = false,
            originalText = payload.text,
            text = payload.text,
            parentId = null,
            vault = null,
            title = null,
            nowMs = null,
            createdMs = now,
            parts = parts,
            problem = manifestProblem,
        )
        // Written before returning: a process killed right after a share still holds it at the next launch.
        try {
            store.createDraft(records.getValue(id))
            persistedDrafts.add(id)
            shareJobs[id] = application.processScope.launch(Dispatchers.IO) {
                stageShare(application, id)
            }
        } catch (error: Exception) {
            synchronized(stateLock(id)) {
                val flow = flows.getValue(id)
                val next = flow.value.copy(stage = CaptureStage.Draft, problem = CaptureProblem.StorageFailed)
                flow.value = next
                records[id] = receiptFor(next, records[id])
            }
            reportError(application, localized(application, R.string.assist_capture_storage_failed, error))
        }
        offerPresentation(id)
        return id
    }

    internal fun hasRecord(id: String): Boolean {
        if (!validCaptureId(id)) return false
        val flow = flows[id]
        if (flow != null) return flow.value.stage != CaptureStage.Delivered
        return store?.exists(id) == true
    }

    internal fun reattach(id: String) {
        draft(id)
    }

    internal fun report(context: Context, error: Throwable) {
        val application = context.applicationContext as? BasaApplication ?: return
        reportError(application, error)
    }

    fun draft(id: String): StateFlow<CaptureDraft> {
        flows[id]?.let { return it }
        val created = MutableStateFlow(emptyDraft(id))
        val existing = flows.putIfAbsent(id, created)
        if (existing != null) return existing
        val application = app
        val store = store
        if (application == null || store == null || !validCaptureId(id)) {
            created.value = created.value.copy(stage = CaptureStage.Draft, problem = CaptureProblem.Unavailable)
            return created
        }
        application.processScope.launch(Dispatchers.IO) {
            val record = try {
                store.readReconciled(id)
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                null
            }
            if (record != null) {
                adopt(record)
            } else {
                created.update { draft ->
                    if (draft.slots.isEmpty() && draft.originalText.isEmpty()) {
                        draft.copy(stage = CaptureStage.Draft, problem = CaptureProblem.Unavailable)
                    } else {
                        draft
                    }
                }
            }
        }
        return created
    }

    suspend fun replace(id: String, slot: Int, uri: Uri) {
        val application = app ?: throw IllegalStateException("Unavailable")
        val flow = flows[id] ?: throw localized(application, R.string.assist_capture_unavailable)
        val key = slotKey(id, slot)
        copyJobs.remove(key)?.cancel()
        opLock(id).withLock {
            synchronized(stateLock(id)) {
                val current = flow.value
                if (current.stage == CaptureStage.Ready || current.stage == CaptureStage.Delivered) {
                    throw localized(application, R.string.assist_capture_incomplete)
                }
                if (current.slots.none { it.index == slot }) throw IllegalArgumentException("Unknown slot")
                val nextSlot = current.slots.map { item ->
                    if (item.index == slot) {
                        item.copy(
                            stage = CaptureSlotStage.Waiting,
                            bytes = 0,
                            totalBytes = null,
                            progress = 0f,
                            problem = null,
                            uri = uri,
                        )
                    } else {
                        item
                    }
                }
                val next = current.copy(slots = nextSlot, stage = CaptureStage.Receiving, problem = null)
                flow.value = next
                records[id] = receiptFor(next, records[id])
            }
        }
        val job = application.processScope.launch(Dispatchers.IO) {
            copySlot(application, id, slot, uri)
        }
        copyJobs[key] = job
        job.invokeOnCompletion { copyJobs.remove(key, job) }
        job.join()
    }

    suspend fun remove(id: String, slot: Int) {
        val application = app ?: return
        val store = store ?: return
        val flow = flows[id] ?: throw localized(application, R.string.assist_capture_unavailable)
        val key = slotKey(id, slot)
        opLock(id).withLock {
            withContext(Dispatchers.IO) {
                var failure: Throwable? = null
                synchronized(stateLock(id)) {
                    val current = flow.value
                    if (current.stage == CaptureStage.Ready || current.stage == CaptureStage.Delivered) {
                        throw localized(application, R.string.assist_capture_unavailable)
                    }
                    if (current.slots.none { it.index == slot }) throw IllegalArgumentException("Unknown slot")
                    copyTokens[key]?.set(tokenSource.incrementAndGet())
                    val nextSlots = current.slots.filterNot { it.index == slot }
                    val running = nextSlots.any { it.stage == CaptureSlotStage.Waiting || it.stage == CaptureSlotStage.Copying }
                    val next = current.copy(
                        slots = nextSlots,
                        stage = when {
                            running -> CaptureStage.Receiving
                            current.stage == CaptureStage.Receiving -> CaptureStage.Draft
                            else -> current.stage
                        },
                    )
                    val record = receiptFor(next, records[id])
                    flow.value = next
                    records[id] = record
                    failure = writeDraftLocked(id, record)
                }
                copyJobs.remove(key)?.cancel()
                store.slotFile(id, slot).delete()
                for (part in store.listPartFiles(id, slot)) part.delete()
                failure?.let { reportError(application, localized(application, R.string.assist_capture_storage_failed, it)) }
            }
        }
    }

    suspend fun discard(id: String) {
        if (!validCaptureId(id)) return
        val application = app ?: return
        val store = store ?: return
        val flow = flows[id]
        if (flow?.value?.stage == CaptureStage.Delivered) return
        opLock(id).withLock {
            synchronized(queueLock) {
                activationQueue.remove(id)
                activationSeen.remove(id)
            }
            val jobs = ArrayList<Job>()
            shareJobs.remove(id)?.let { jobs.add(it) }
            val prefix = "$id#"
            for (key in copyJobs.keys.filter { it.startsWith(prefix) }) {
                copyJobs.remove(key)?.let { jobs.add(it) }
            }
            for (key in copyTokens.keys.filter { it.startsWith(prefix) }) {
                copyTokens[key]?.set(tokenSource.incrementAndGet())
            }
            for (job in jobs) job.cancel()
            for (job in jobs) job.join()
            withContext(Dispatchers.IO) {
                synchronized(stateLock(id)) {
                    flows.remove(id)
                    records.remove(id)
                    persistedDrafts.remove(id)
                }
                val clean = try {
                    store.discard(id)
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                    false
                }
                if (!clean) reportError(application, localized(application, R.string.assist_capture_cleanup_failed))
            }
        }
    }

    suspend fun save(w: Workspace, id: String, text: String, task: Boolean, parentId: String?): String {
        val application = app ?: throw IllegalStateException("Unavailable")
        val store = store ?: throw IllegalStateException("Unavailable")
        if (!validCaptureId(id)) throw localized(application, R.string.assist_capture_unavailable)
        val flow = flows[id] ?: throw localized(application, R.string.assist_capture_unavailable)
        if (flow.value.stage == CaptureStage.Delivered) return id
        opLock(id).withLock {
            val current = flow.value
            if (current.stage == CaptureStage.Delivered) return@withLock
            if (current.stage == CaptureStage.Ready) return@withLock
            val existing = records[id]
            if (current.slots.any { it.stage != CaptureSlotStage.Ready }) {
                throw localized(application, R.string.assist_capture_incomplete)
            }
            if (text.contains('\u0000') || (text.isBlank() && current.slots.isEmpty())) {
                throw localized(application, R.string.assist_capture_invalid_text)
            }
            if (existing?.vault != null && existing.vault != w.stateKey) {
                throw localized(application, R.string.assist_capture_wrong_vault)
            }
            val fallback = application.getString(if (task) R.string.assist_task else R.string.assist_note)
            val filesOnly = text.isBlank() && current.slots.isNotEmpty()
            val body = if (filesOnly) current.slots.first().displayName else text
            val title = captureTitle(body, fallback)
            val next = current.copy(
                text = body,
                task = task,
                parentId = parentId,
                stage = CaptureStage.Ready,
                problem = null,
            )
            val record = receiptFor(next, existing).copy(
                status = CaptureStatus.Ready,
                vault = w.stateKey,
                title = title,
                nowMs = System.currentTimeMillis().toDouble(),
                problem = null,
            )
            try {
                withContext(Dispatchers.IO) { store.freeze(record) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                throw localized(application, R.string.assist_capture_storage_failed, error)
            }
            synchronized(stateLock(id)) {
                flow.value = next
                records[id] = record
            }
            persistedDrafts.remove(id)
        }
        synchronized(queueLock) {
            activationQueue.remove(id)
            activationSeen.remove(id)
        }
        val outcomes = drain(application, w, onlyId = null)
        val outcome = outcomes[id] ?: when (flow.value.stage) {
            CaptureStage.Delivered -> DeliverOutcome.Delivered
            else -> DeliverOutcome.Queued(null)
        }
        return when (outcome) {
            is DeliverOutcome.Delivered -> id
            is DeliverOutcome.MissingParent -> throw outcome.error
            is DeliverOutcome.Queued -> {
                outcome.failure?.let { w.report(it) }
                ""
            }
        }
    }

    suspend fun activate(w: Workspace, nav: Navigator) {
        val application = app ?: return
        val store = store ?: return
        val workspaceKey = w.stateKey
        withContext(Dispatchers.Main.immediate) {
            activeWorkspace = w
            activeNavigator = nav
            if (presenterNav !== nav) startPresenter(application, nav)
            synchronized(queueLock) {
                activationSeen.clear()
                val sheet = nav.sheet
                if (sheet is Sheet.Capture) {
                    activationSeen.add(sheet.id)
                    activationQueue.remove(sheet.id)
                }
                val iterator = activationQueue.iterator()
                while (iterator.hasNext()) {
                    val id = iterator.next()
                    val stage = flows[id]?.value?.stage
                    if (stage != CaptureStage.Draft && stage != CaptureStage.Receiving) iterator.remove()
                }
            }
        }
        try {
            publishCaptureShortcuts(application)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportError(application, error)
        }
        val scan = try {
            withContext(Dispatchers.IO) { store.scan { it.absolutePath in liveParts } }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportError(application, localized(application, R.string.assist_capture_unreadable, error))
            return
        }
        reportUnreadable(application, scan.unreadable)
        cleanupDelivered(application, store, scan.delivered)
        val drafts = ArrayList<String>()
        for (record in scan.receipts) {
            when (record.status) {
                CaptureStatus.Draft -> {
                    if (record.vault == null || record.vault == workspaceKey) {
                        if (!records.containsKey(record.id)) adopt(record)
                        drafts.add(record.id)
                    }
                }
                CaptureStatus.Ready -> if (record.vault == workspaceKey && !records.containsKey(record.id)) {
                    adopt(record)
                }
                CaptureStatus.Delivered -> Unit
            }
        }
        flushPendingErrors(w)
        val outcomes = drain(application, w, onlyId = null)
        for ((id, outcome) in outcomes) {
            when (outcome) {
                is DeliverOutcome.Delivered -> Unit
                is DeliverOutcome.MissingParent -> {
                    reportError(application, localized(application, R.string.assist_capture_missing_parent))
                    drafts.add(id)
                }
                is DeliverOutcome.Queued -> outcome.failure?.let { reportError(application, it) }
            }
        }
        withContext(Dispatchers.Main.immediate) {
            if (activeNavigator === nav) {
                synchronized(queueLock) {
                    for (id in drafts) {
                        val draft = flows[id]?.value ?: continue
                        if (draft.stage != CaptureStage.Draft) continue
                        if (id in activationSeen) continue
                        if (id !in activationQueue) activationQueue.add(id)
                    }
                }
                presentNext()
            }
        }
    }

    private suspend fun stageShare(application: BasaApplication, id: String) {
        try {
            val slots = flows[id]?.value?.slots.orEmpty()
            for (slot in slots) {
                val uri = slot.uri ?: continue
                if (slot.stage != CaptureSlotStage.Waiting && slot.stage != CaptureSlotStage.Copying) continue
                copySlot(application, id, slot.index, uri)
            }
            finishReceiving(id)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            synchronized(stateLock(id)) {
                val flow = flows[id] ?: return
                val current = flow.value
                if (current.stage == CaptureStage.Receiving) {
                    val next = current.copy(stage = CaptureStage.Draft, problem = current.problem ?: CaptureProblem.StorageFailed)
                    flow.value = next
                    records[id] = receiptFor(next, records[id])
                }
            }
            reportError(application, localized(application, R.string.assist_capture_storage_failed, error))
        } finally {
            shareJobs.remove(id)
        }
    }

    private suspend fun finishReceiving(id: String) {
        val application = app ?: return
        val flow = flows[id] ?: return
        var failure: Throwable? = null
        synchronized(stateLock(id)) {
            val current = flow.value
            if (current.stage != CaptureStage.Receiving) return
            val running = current.slots.any { it.stage == CaptureSlotStage.Waiting || it.stage == CaptureSlotStage.Copying }
            val updated = current.copy(stage = if (running) CaptureStage.Receiving else CaptureStage.Draft)
            if (updated != current) {
                val record = receiptFor(updated, records[id])
                flow.value = updated
                records[id] = record
                failure = writeDraftLocked(id, record)
            }
        }
        failure?.let { reportError(application, localized(application, R.string.assist_capture_storage_failed, it)) }
    }

    private suspend fun copySlot(application: BasaApplication, id: String, slotIndex: Int, uri: Uri) {
        val store = store ?: return
        val flow = flows[id] ?: return
        val key = slotKey(id, slotIndex)
        val token = tokenSource.incrementAndGet()
        copyTokens.getOrPut(key) { AtomicLong() }.set(token)
        if (flow.value.slots.none { it.index == slotIndex }) return
        val fallbackName = application.getString(R.string.assist_attachment_numbered, slotIndex + 1)
        val resolver = application.contentResolver
        var part: File? = null
        var livePartPath: String? = null
        try {
            synchronized(stateLock(id)) {
                if (!tokenMatches(key, token)) return
                val current = flow.value
                val target = current.slots.firstOrNull { it.index == slotIndex } ?: return
                flow.value = current.copy(
                    slots = current.slots.map {
                        if (it.index == slotIndex) {
                            target.copy(
                                stage = CaptureSlotStage.Copying,
                                bytes = 0,
                                totalBytes = null,
                                progress = 0f,
                                problem = null,
                                uri = uri,
                            )
                        } else {
                            it
                        }
                    },
                    stage = CaptureStage.Receiving,
                    problem = null,
                )
            }
            val scheme = uri.scheme?.lowercase()
            if (scheme != "content") throw SlotFailure(CaptureProblem.Unsupported)
            val authority = uri.authority
            if (authority.isNullOrBlank()) throw SlotFailure(CaptureProblem.Unsupported)
            if (authority == "${application.packageName}.files") throw SlotFailure(CaptureProblem.Unsupported)
            val providerPackage = try {
                application.packageManager.resolveContentProvider(authority, 0)?.packageName
            } catch (error: SecurityException) {
                throw SlotFailure(CaptureProblem.LostAccess)
            } catch (_: RuntimeException) {
                null
            }
            if (providerPackage == application.packageName) throw SlotFailure(CaptureProblem.Unsupported)
            val mime = try {
                resolver.getType(uri)
            } catch (error: SecurityException) {
                throw SlotFailure(CaptureProblem.LostAccess)
            } catch (error: RuntimeException) {
                if (error is CancellationException) throw error
                null
            }
            var rawName: String? = null
            var declared: Long? = null
            try {
                resolver.query(
                    uri,
                    arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE),
                    null,
                    null,
                    null,
                )?.use { cursor ->
                    if (cursor.moveToFirst()) {
                        val nameIndex = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        if (nameIndex >= 0 && !cursor.isNull(nameIndex)) rawName = cursor.getString(nameIndex)
                        val sizeIndex = cursor.getColumnIndex(OpenableColumns.SIZE)
                        if (sizeIndex >= 0 && !cursor.isNull(sizeIndex)) {
                            val value = cursor.getLong(sizeIndex)
                            if (value >= 0) declared = value
                        }
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: SecurityException) {
                throw SlotFailure(CaptureProblem.LostAccess)
            } catch (error: RuntimeException) {
                if (error is CancellationException) throw error
                // Display name and size are optional metadata; the copy still checks the bytes.
            }
            var displayName = sanitizeDisplayName(rawName, fallbackName, mime)
            if (isPageName(displayName)) displayName = "$displayName.txt"
            val knownTotal = declared
            if (knownTotal != null && knownTotal > CAPTURE_MAX_ATTACHMENT_BYTES) throw SlotFailure(CaptureProblem.TooLarge)
            updateSlot(id, slotIndex, token) { item -> item.copy(displayName = displayName, totalBytes = knownTotal) }
            val input = try {
                resolver.openInputStream(uri)
            } catch (error: SecurityException) {
                throw SlotFailure(CaptureProblem.LostAccess)
            } catch (error: java.io.FileNotFoundException) {
                throw SlotFailure(CaptureProblem.LostAccess)
            } catch (error: IOException) {
                throw SlotFailure(CaptureProblem.LostAccess)
            } ?: throw SlotFailure(CaptureProblem.LostAccess)
            val directory = store.slotFile(id, slotIndex).parentFile
                ?: throw SlotFailure(CaptureProblem.StorageFailed)
            if (!directory.isDirectory && !directory.mkdirs() && !directory.isDirectory) {
                throw SlotFailure(CaptureProblem.StorageFailed)
            }
            val partFile = store.partFile(id, slotIndex, token)
            livePartPath = partFile.absolutePath
            liveParts.add(partFile.absolutePath)
            part = partFile
            var bytes = 0L
            input.use { source ->
                FileOutputStream(partFile).use { out ->
                    val buffer = ByteArray(BUFFER_SIZE)
                    var lastPublished = 0L
                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val read = source.read(buffer)
                        if (read < 0) break
                        if (read == 0) continue
                        bytes += read
                        if (bytes > CAPTURE_MAX_ATTACHMENT_BYTES) throw SlotFailure(CaptureProblem.TooLarge)
                        out.write(buffer, 0, read)
                        val now = System.nanoTime()
                        if (now - lastPublished >= PROGRESS_INTERVAL_NS || (knownTotal != null && bytes == knownTotal)) {
                            lastPublished = now
                            publishProgress(id, slotIndex, token, bytes, knownTotal)
                        }
                    }
                    out.fd.sync()
                }
            }
            if (knownTotal != null && bytes < knownTotal) throw SlotFailure(CaptureProblem.Unreadable)
            publishProgress(id, slotIndex, token, bytes, knownTotal)
            val bin = store.slotFile(id, slotIndex)
            var committed = false
            var storageError: Throwable? = null
            synchronized(stateLock(id)) {
                if (tokenMatches(key, token)) {
                    val current = flow.value
                    if (current.stage != CaptureStage.Ready && current.stage != CaptureStage.Delivered &&
                        current.slots.any { it.index == slotIndex }
                    ) {
                        Files.move(
                            partFile.toPath(),
                            bin.toPath(),
                            StandardCopyOption.ATOMIC_MOVE,
                            StandardCopyOption.REPLACE_EXISTING,
                        )
                        part = null
                        val nextSlots = current.slots.map { item ->
                            if (item.index == slotIndex) {
                                item.copy(
                                    stage = CaptureSlotStage.Ready,
                                    bytes = bytes,
                                    totalBytes = bytes,
                                    progress = 1f,
                                    problem = null,
                                    uri = null,
                                )
                            } else {
                                item
                            }
                        }
                        val running = nextSlots.any { it.stage == CaptureSlotStage.Waiting || it.stage == CaptureSlotStage.Copying }
                        var next = current.copy(
                            slots = nextSlots,
                            stage = when {
                                running -> CaptureStage.Receiving
                                current.stage == CaptureStage.Receiving || current.stage == CaptureStage.Draft -> CaptureStage.Draft
                                else -> current.stage
                            },
                        )
                        var record = receiptFor(next, records[id])
                        val failure = writeDraftLocked(id, record)
                        if (failure != null) {
                            next = next.copy(problem = next.problem ?: CaptureProblem.StorageFailed)
                            record = record.copy(problem = record.problem ?: CaptureProblem.StorageFailed)
                            storageError = failure
                        }
                        flow.value = next
                        records[id] = record
                        committed = true
                    }
                }
            }
            if (!committed) return
            storageError?.let { reportError(application, localized(application, R.string.assist_capture_storage_failed, it)) }
        } catch (error: CancellationException) {
            part?.delete()
            throw error
        } catch (error: SlotFailure) {
            part?.delete()
            failSlot(application, id, slotIndex, token, error.problem)
        } catch (error: Throwable) {
            part?.delete()
            val problem = when {
                error is SecurityException -> CaptureProblem.LostAccess
                isNoSpace(error) -> CaptureProblem.NoSpace
                else -> CaptureProblem.Unreadable
            }
            failSlot(application, id, slotIndex, token, problem)
        } finally {
            part?.delete()
            livePartPath?.let { liveParts.remove(it) }
        }
    }

    private suspend fun publishProgress(id: String, slotIndex: Int, token: Long, bytes: Long, declared: Long?) {
        updateSlot(id, slotIndex, token) { item ->
            val progress = if (declared != null && declared > 0) (bytes.toFloat() / declared.toFloat()).coerceIn(0f, 1f) else 0f
            item.copy(bytes = bytes, totalBytes = declared, progress = progress)
        }
    }

    private fun updateSlot(id: String, slotIndex: Int, token: Long, transform: (CaptureSlot) -> CaptureSlot) {
        val flow = flows[id] ?: return
        synchronized(stateLock(id)) {
            if (!tokenMatches(slotKey(id, slotIndex), token)) return
            val current = flow.value
            val item = current.slots.firstOrNull { it.index == slotIndex } ?: return
            val next = transform(item)
            if (next == item) return
            flow.value = current.copy(slots = current.slots.map { if (it.index == slotIndex) next else it })
        }
    }

    private fun failSlot(application: BasaApplication, id: String, slotIndex: Int, token: Long, problem: CaptureProblem) {
        var failure: Throwable? = null
        synchronized(stateLock(id)) {
            val flow = flows[id] ?: return
            if (!tokenMatches(slotKey(id, slotIndex), token)) return
            val current = flow.value
            val item = current.slots.firstOrNull { it.index == slotIndex } ?: return
            val keepUri = when (problem) {
                CaptureProblem.LostAccess, CaptureProblem.Unreadable, CaptureProblem.NoSpace, CaptureProblem.Interrupted -> item.uri
                else -> null
            }
            val nextSlots = current.slots.map { slot ->
                if (slot.index == slotIndex) {
                    slot.copy(
                        stage = CaptureSlotStage.Failed,
                        problem = problem,
                        progress = 0f,
                        uri = keepUri,
                    )
                } else {
                    slot
                }
            }
            val running = nextSlots.any { it.stage == CaptureSlotStage.Waiting || it.stage == CaptureSlotStage.Copying }
            val next = current.copy(
                slots = nextSlots,
                stage = when {
                    running -> CaptureStage.Receiving
                    current.stage == CaptureStage.Receiving || current.stage == CaptureStage.Draft -> CaptureStage.Draft
                    else -> current.stage
                },
            )
            val record = receiptFor(next, records[id])
            flow.value = next
            records[id] = record
            failure = writeDraftLocked(id, record)
        }
        failure?.let { reportError(application, localized(application, R.string.assist_capture_storage_failed, it)) }
    }

    private suspend fun drain(
        application: BasaApplication,
        w: Workspace,
        onlyId: String?,
    ): Map<String, DeliverOutcome> {
        val store = store ?: return emptyMap()
        val outcomes = LinkedHashMap<String, DeliverOutcome>()
        var deliveredAny = false
        drainMutex.withLock {
            val scan = try {
                withContext(Dispatchers.IO) { store.scan { it.absolutePath in liveParts } }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                reportError(application, localized(application, R.string.assist_capture_unreadable, error))
                return outcomes
            }
            reportUnreadable(application, scan.unreadable)
            cleanupDelivered(application, store, scan.delivered)
            val ready = scan.receipts.filter {
                it.status == CaptureStatus.Ready && it.vault == w.stateKey && (onlyId == null || it.id == onlyId)
            }
            for (record in ready) {
                if (!records.containsKey(record.id)) adopt(record)
                val outcome = deliverOne(application, w, record)
                outcomes[record.id] = outcome
                if (outcome is DeliverOutcome.Delivered) deliveredAny = true
            }
        }
        if (deliveredAny) {
            try {
                w.refresh()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                w.report(error)
            }
        }
        return outcomes
    }

    private suspend fun deliverOne(application: BasaApplication, w: Workspace, record: CaptureReceipt): DeliverOutcome {
        val store = store ?: return DeliverOutcome.Queued(null)
        val title = record.title ?: return DeliverOutcome.Queued(null)
        val now = record.nowMs ?: return DeliverOutcome.Queued(null)
        val parts = record.parts
        try {
            w.perform { vault ->
                if (parts.isEmpty()) {
                    vault.capture(record.id, title, record.text, record.task, now, record.parentId)
                } else {
                    vault.captureWithFiles(
                        record.id,
                        title,
                        record.text,
                        record.task,
                        now,
                        record.parentId,
                        parts.map { part ->
                            FfiCaptureFile(
                                path = store.slotFile(record.id, part.index).absolutePath,
                                name = part.displayName,
                            )
                        },
                    )
                }
            }
            val delivered = try {
                withContext(Dispatchers.IO) { store.acknowledge(record.id) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                val failure = localized(application, R.string.assist_capture_storage_failed, error)
                markQueued(record.id, CaptureProblem.StorageFailed)
                return DeliverOutcome.Queued(failure)
            }
            val cleaned = try {
                withContext(Dispatchers.IO) { store.cleanup(record.id) }
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                false
            }
            if (!cleaned) {
                reportCleanup(application, record.id)
            } else {
                reportedCleanup.remove(record.id)
            }
            markDelivered(delivered)
            return DeliverOutcome.Delivered
        } catch (error: CancellationException) {
            throw error
        } catch (error: VaultException.PageNotFound) {
            revertMissingParent(application, record)
            return DeliverOutcome.MissingParent(error)
        } catch (error: Throwable) {
            val failure = localized(application, R.string.assist_capture_delivery_failed, error)
            markQueued(record.id, CaptureProblem.DeliveryFailed)
            return DeliverOutcome.Queued(failure)
        }
    }

    private suspend fun revertMissingParent(application: BasaApplication, record: CaptureReceipt) {
        val store = store ?: return
        val draftRecord = record.copy(status = CaptureStatus.Draft, problem = CaptureProblem.MissingParent)
        try {
            withContext(Dispatchers.IO) { store.writeDraft(draftRecord) }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportError(application, localized(application, R.string.assist_capture_storage_failed, error))
        }
        val flow = flows.getOrPut(record.id) { MutableStateFlow(draftView(draftRecord)) }
        synchronized(stateLock(record.id)) {
            val current = flow.value
            flow.value = current.copy(
                stage = CaptureStage.Draft,
                problem = CaptureProblem.MissingParent,
                parentId = record.parentId,
                text = record.text,
                task = record.task,
                slots = current.slots.map {
                    it.copy(stage = CaptureSlotStage.Ready, problem = null, progress = 1f, uri = null)
                },
            )
            records[record.id] = draftRecord
        }
        persistedDrafts.add(record.id)
    }

    private fun markQueued(id: String, problem: CaptureProblem) {
        val flow = flows[id] ?: return
        synchronized(stateLock(id)) {
            val current = flow.value
            if (current.stage != CaptureStage.Ready) return
            flow.value = current.copy(problem = problem)
            records[id] = records[id]?.copy(problem = problem) ?: return
        }
    }

    private fun markDelivered(delivered: CaptureReceipt) {
        val flow = flows.getOrPut(delivered.id) { MutableStateFlow(draftView(delivered)) }
        synchronized(stateLock(delivered.id)) {
            val current = flow.value
            flow.value = current.copy(
                stage = CaptureStage.Delivered,
                problem = null,
                savedPageId = delivered.id,
                slots = current.slots.map {
                    it.copy(stage = CaptureSlotStage.Ready, problem = null, progress = 1f, uri = null)
                },
            )
            records[delivered.id] = delivered.copy(problem = null)
        }
        persistedDrafts.remove(delivered.id)
        synchronized(queueLock) {
            activationQueue.remove(delivered.id)
            activationSeen.remove(delivered.id)
        }
    }

    private fun adopt(record: CaptureReceipt) {
        if (records.containsKey(record.id)) return
        records[record.id] = record
        val flow = flows.getOrPut(record.id) { MutableStateFlow(draftView(record)) }
        synchronized(stateLock(record.id)) {
            flow.value = draftView(record)
        }
        if (record.status == CaptureStatus.Draft && record.incoming) persistedDrafts.add(record.id)
    }

    private fun receiptFor(draft: CaptureDraft, existing: CaptureReceipt?): CaptureReceipt {
        val status = when (draft.stage) {
            CaptureStage.Receiving, CaptureStage.Draft -> CaptureStatus.Draft
            CaptureStage.Ready -> CaptureStatus.Ready
            CaptureStage.Delivered -> CaptureStatus.Delivered
        }
        val base = existing ?: CaptureReceipt(
            id = draft.id,
            status = status,
            incoming = draft.incoming,
            task = draft.task,
            originalText = draft.originalText,
            text = draft.text,
            parentId = draft.parentId,
            vault = null,
            title = null,
            nowMs = null,
            createdMs = System.currentTimeMillis(),
            parts = emptyList(),
            problem = draft.problem,
        )
        val parts = draft.slots.map { slot ->
            CapturePart(
                index = slot.index,
                displayName = slot.displayName,
                bytes = slot.bytes,
                totalBytes = slot.totalBytes,
                complete = slot.stage == CaptureSlotStage.Ready,
                problem = if (slot.stage == CaptureSlotStage.Failed) {
                    slot.problem ?: CaptureProblem.Unreadable
                } else {
                    null
                },
            )
        }
        return base.copy(
            status = status,
            incoming = draft.incoming,
            task = draft.task,
            originalText = draft.originalText,
            text = draft.text,
            parentId = draft.parentId,
            parts = parts,
            problem = draft.problem,
        )
    }

    private fun draftView(record: CaptureReceipt): CaptureDraft {
        val stage = when (record.status) {
            CaptureStatus.Draft -> CaptureStage.Draft
            CaptureStatus.Ready -> CaptureStage.Ready
            CaptureStatus.Delivered -> CaptureStage.Delivered
        }
        val slots = record.parts.map { part ->
            val complete = part.complete && part.problem == null
            CaptureSlot(
                index = part.index,
                displayName = part.displayName,
                bytes = part.bytes,
                totalBytes = part.totalBytes,
                progress = if (complete) 1f else 0f,
                problem = if (complete) null else (part.problem ?: CaptureProblem.Interrupted),
                stage = if (complete) CaptureSlotStage.Ready else CaptureSlotStage.Failed,
                uri = null,
            )
        }
        return CaptureDraft(
            id = record.id,
            originalText = record.originalText,
            text = record.text,
            task = record.task,
            incoming = record.incoming,
            parentId = record.parentId,
            slots = slots,
            stage = stage,
            problem = record.problem,
            savedPageId = if (record.status == CaptureStatus.Delivered) record.id else null,
        )
    }

    private fun emptyDraft(id: String) = CaptureDraft(
        id = id,
        originalText = "",
        text = "",
        task = false,
        incoming = false,
        parentId = null,
        slots = emptyList(),
        stage = CaptureStage.Receiving,
        problem = null,
        savedPageId = null,
    )

    private fun reportUnreadable(application: BasaApplication, unreadable: List<File>) {
        for (file in unreadable) {
            if (reportedUnreadable.add(file.absolutePath)) {
                reportError(application, localized(application, R.string.assist_capture_unreadable))
            }
        }
    }

    private suspend fun cleanupDelivered(
        application: BasaApplication,
        store: CaptureStore,
        delivered: List<CaptureReceipt>,
    ) {
        for (record in delivered) {
            val cleaned = try {
                withContext(Dispatchers.IO) { store.cleanup(record.id) }
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                false
            }
            if (cleaned) {
                reportedCleanup.remove(record.id)
                synchronized(stateLock(record.id)) {
                    val flow = flows[record.id]
                    if (flow != null && flow.value.stage == CaptureStage.Delivered) {
                        records.remove(record.id)
                    }
                }
            } else {
                reportCleanup(application, record.id)
            }
        }
    }

    private fun reportCleanup(application: BasaApplication, id: String) {
        if (reportedCleanup.add(id)) {
            reportError(application, localized(application, R.string.assist_capture_cleanup_failed))
        }
    }

    private fun reportError(application: BasaApplication, error: Throwable) {
        if (error is CancellationException) throw error
        val workspace = activeWorkspace ?: application.workspace
        if (workspace != null) {
            workspace.report(error)
        } else {
            pendingErrors.add(error)
        }
    }

    private fun flushPendingErrors(w: Workspace) {
        while (true) {
            val error = pendingErrors.poll() ?: break
            w.report(error)
        }
    }

    private fun startPresenter(application: BasaApplication, nav: Navigator) {
        presenterJob?.cancel()
        presenterNav = nav
        presenterJob = application.processScope.launch(Dispatchers.Main.immediate) {
            snapshotFlow { nav.sheet }.collect { sheet ->
                if (sheet == null) {
                    presentNext()
                } else if (sheet is Sheet.Capture) {
                    synchronized(queueLock) {
                        activationSeen.add(sheet.id)
                        activationQueue.remove(sheet.id)
                    }
                }
            }
        }
    }

    private fun offerPresentation(id: String) {
        val application = app ?: return
        synchronized(queueLock) {
            if (id !in activationSeen && id !in activationQueue) activationQueue.add(id)
        }
        application.processScope.launch(Dispatchers.Main.immediate) { presentNext() }
    }

    private fun presentNext() {
        val nav = activeNavigator ?: return
        val sheet = nav.sheet
        if (sheet is Sheet.Capture) {
            synchronized(queueLock) {
                activationSeen.add(sheet.id)
                activationQueue.remove(sheet.id)
            }
            return
        }
        if (sheet != null) return
        val id = synchronized(queueLock) {
            var chosen = ""
            while (activationQueue.isNotEmpty()) {
                val candidate = activationQueue.first()
                activationQueue.remove(candidate)
                if (candidate in activationSeen) continue
                val draft = flows[candidate]?.value ?: continue
                if (draft.stage != CaptureStage.Draft && draft.stage != CaptureStage.Receiving) continue
                activationSeen.add(candidate)
                chosen = candidate
                break
            }
            chosen
        }
        if (id.isEmpty()) return
        nav.arrive { nav.show(Sheet.Capture(id)) }
    }

    private fun allocateId(store: CaptureStore): String {
        repeat(16) {
            val id = newCaptureId()
            if (!store.exists(id) && !flows.containsKey(id)) return id
        }
        throw IllegalStateException("Cannot allocate capture id")
    }

    private fun sanitizeDisplayName(raw: String?, fallback: String, mime: String?): String {
        var name = raw.orEmpty()
            .substringAfterLast('/')
            .substringAfterLast('\\')
        name = buildString {
            for (char in name) {
                if (!char.isISOControl()) append(char)
            }
        }
        name = name.replace(Regex("\\s+"), " ").trim()
        if (name.length > MAX_DISPLAY_NAME) {
            val extension = extensionOf(name)
            val baseLength = (MAX_DISPLAY_NAME - extension.length).coerceAtLeast(1)
            name = name.take(baseLength) + extension
        }
        if (name.isEmpty() || name == "." || name == "..") name = fallback
        if (extensionOf(name).isEmpty() && !mime.isNullOrBlank()) {
            val inferred = try {
                MimeTypeMap.getSingleton().getExtensionFromMimeType(mime)?.lowercase()
            } catch (error: RuntimeException) {
                if (error is CancellationException) throw error
                null
            }
            if (!inferred.isNullOrBlank() && inferred.length <= 10 && inferred.all { it.isLetterOrDigit() }) {
                name = "$name.$inferred"
            }
        }
        return name
    }

    private fun extensionOf(name: String): String {
        val dot = name.lastIndexOf('.')
        if (dot <= 0 || dot == name.length - 1) return ""
        val extension = name.substring(dot)
        return if (extension.length <= 12 && extension.drop(1).all { it.isLetterOrDigit() }) extension else ""
    }

    private fun isNoSpace(error: Throwable): Boolean {
        var current: Throwable? = error
        while (current != null) {
            val message = current.message.orEmpty()
            if (message.contains("ENOSPC", ignoreCase = true) || message.contains("No space left", ignoreCase = true)) {
                return true
            }
            current = current.cause
        }
        return false
    }

    private fun localized(application: BasaApplication, resource: Int, cause: Throwable? = null, vararg arguments: Any): CaptureException {
        val message = try {
            if (arguments.isEmpty()) application.getString(resource) else application.getString(resource, *arguments)
        } catch (error: RuntimeException) {
            if (error is CancellationException) throw error
            application.getString(R.string.assist_capture_unavailable)
        }
        return CaptureException(message, cause)
    }

    private fun writeDraftLocked(id: String, record: CaptureReceipt): Throwable? {
        if (id !in persistedDrafts) return null
        val captureStore = store ?: return null
        return try {
            captureStore.writeDraft(record)
            null
        } catch (error: Throwable) {
            if (error is CancellationException) throw error
            error
        }
    }

    private fun stateLock(id: String): Any = stateLocks.getOrPut(id) { Any() }

    private fun opLock(id: String): Mutex = opLocks.getOrPut(id) { Mutex() }

    private fun slotKey(id: String, slot: Int): String = "$id#$slot"

    private fun tokenMatches(key: String, token: Long): Boolean = copyTokens[key]?.get() == token
}
