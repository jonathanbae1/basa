package dev.basa.android.capture

import android.content.Context
import android.content.Intent
import android.net.Uri
import dev.basa.android.app.BasaApplication

/** Delegate for the share-target activity alias; the app keeps one activity. */
object ShareActivity {
    /**
     * Takes ownership of a share synchronously before any workspace wait. A restored receipt is
     * reattached by its local id and never restaged from the intent. Returns null for any other intent.
     */
    fun receive(context: Context, intent: Intent, restoredId: String?): String? {
        val application = context.applicationContext as? BasaApplication ?: return null
        val action = intent.action ?: return null
        if (action != Intent.ACTION_SEND && action != Intent.ACTION_SEND_MULTIPLE) return null
        if (restoredId != null) {
            if (!validCaptureId(restoredId) || !CaptureQueue.hasRecord(restoredId)) return null
            CaptureQueue.reattach(restoredId)
            return restoredId
        }
        val payload = parsePayload(intent) ?: return null
        return CaptureQueue.enqueueShare(application, payload)
    }

    private fun parsePayload(intent: Intent): SharedPayload? {
        val legacyTexts = ArrayList<String>()
        for (value in charSequenceParts(intent, Intent.EXTRA_TEXT)) {
            val text = value.toString()
            if (text.isEmpty()) continue
            if (legacyTexts.lastOrNull() == text) continue
            legacyTexts.add(text)
        }
        val legacyUris = uriParts(intent, Intent.EXTRA_STREAM)
        val legacyTextCounts = HashMap<String, Int>()
        for (text in legacyTexts) legacyTextCounts[text] = (legacyTextCounts[text] ?: 0) + 1
        val legacyUriCounts = HashMap<String, Int>()
        for (uri in legacyUris) {
            val key = uri.toString()
            legacyUriCounts[key] = (legacyUriCounts[key] ?: 0) + 1
        }
        val content = ArrayList<SharedItem>()
        for (text in legacyTexts) content.add(SharedItem.Text(text))
        for (uri in legacyUris) content.add(SharedItem.Attachment(uri, null))
        val clip = intent.clipData
        if (clip != null) {
            for (index in 0 until clip.itemCount) {
                val item = clip.getItemAt(index) ?: continue
                item.text?.let { raw ->
                    val text = raw.toString()
                    if (text.isNotEmpty()) {
                        val remaining = legacyTextCounts[text] ?: 0
                        if (remaining > 0) {
                            legacyTextCounts[text] = remaining - 1
                        } else if (content.lastOrNull() != SharedItem.Text(text)) {
                            content.add(SharedItem.Text(text))
                        }
                    }
                }
                item.uri?.let { uri ->
                    val key = uri.toString()
                    val remaining = legacyUriCounts[key] ?: 0
                    if (remaining > 0) {
                        legacyUriCounts[key] = remaining - 1
                    } else {
                        content.add(SharedItem.Attachment(uri, null))
                    }
                }
            }
        }
        val textParts = ArrayList<String>()
        val attachments = ArrayList<SharedAttachment>()
        for (item in content) {
            when (item) {
                is SharedItem.Text -> addTextPart(textParts, item.value)
                is SharedItem.Attachment -> {
                    val uri = item.uri
                    val problem = item.problem
                    if (problem != null || uri == null) {
                        attachments.add(SharedAttachment(null, problem ?: CaptureProblem.Unsupported))
                        continue
                    }
                    val scheme = uri.scheme?.lowercase()
                    when (scheme) {
                        "http", "https" -> {
                            if (uri.host.isNullOrBlank()) {
                                attachments.add(SharedAttachment(null, CaptureProblem.Unsupported))
                            } else {
                                addTextPart(textParts, uri.toString())
                            }
                        }
                        "content" -> attachments.add(SharedAttachment(uri, null))
                        else -> attachments.add(SharedAttachment(null, CaptureProblem.Unsupported))
                    }
                }
            }
        }
        val subject = intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT)?.toString()?.trim()?.takeIf { it.isNotEmpty() }
        if (subject != null) {
            if (textParts.isEmpty()) {
                // A shared file with a subject and no text keeps the subject as its note.
                textParts.add(subject)
            } else {
                val joined = textParts.joinToString("\n")
                if (!joined.trimStart().startsWith(subject)) textParts.add(0, subject)
            }
        }
        val text = textParts.joinToString("\n")
        if (text.contains('\u0000')) return null
        if (text.isBlank() && attachments.isEmpty()) return null
        return SharedPayload(text, attachments)
    }

    private fun addTextPart(parts: MutableList<String>, value: String) {
        if (value.isEmpty()) return
        if (parts.lastOrNull() == value) return
        parts.add(value)
    }

    private fun charSequenceParts(intent: Intent, key: String): List<CharSequence> {
        val extras = intent.extras ?: return emptyList()
        @Suppress("DEPRECATION")
        val raw = extras.get(key) ?: return emptyList()
        return when (raw) {
            is CharSequence -> listOf(raw)
            is Array<*> -> raw.filterIsInstance<CharSequence>()
            is Iterable<*> -> raw.filterIsInstance<CharSequence>()
            else -> emptyList()
        }
    }

    private fun uriParts(intent: Intent, key: String): List<Uri> {
        val extras = intent.extras ?: return emptyList()
        @Suppress("DEPRECATION")
        val raw = extras.get(key) ?: return emptyList()
        return when (raw) {
            is Uri -> listOf(raw)
            is Array<*> -> raw.filterIsInstance<Uri>()
            is Iterable<*> -> raw.filterIsInstance<Uri>()
            else -> emptyList()
        }
    }
}
