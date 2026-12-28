package dev.basa.android.assistant

import dev.basa.android.app.LocalSecrets
import dev.basa.android.app.Workspace
import java.io.File
import java.io.FileOutputStream
import java.net.URI
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.UUID
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal sealed class AssistantKeyState {
    object Absent : AssistantKeyState()
    data class Present(val generation: String) : AssistantKeyState()
    data class Mismatch(val endpoint: String) : AssistantKeyState()
    data class Unreadable(val detail: String?) : AssistantKeyState()
}

/**
 * One credential per vault, sealed with a device key and bound to the exact endpoint it was saved for.
 * The plaintext never leaves the device key store and is never written into preferences, logs or sync.
 */
internal class AssistantKeys(private val workspace: Workspace) {
    private val hash: String by lazy {
        val digest = MessageDigest.getInstance("SHA-256").digest(workspace.stateKey.toByteArray(Charsets.UTF_8))
        digest.joinToString("") { "%02x".format(it) }
    }
    private val directory: File
        get() = File(workspace.application.noBackupFilesDir, "assistant")
    private val file: File
        get() = File(directory, "$hash.key")
    private val alias: String
        get() = "dev.basa.android.assistant.$hash"

    private fun binding(endpoint: String): String = "assistant|${workspace.stateKey}|$endpoint"

    private fun isHttps(endpoint: String): Boolean =
        runCatching { URI(endpoint).scheme }.getOrNull()?.lowercase(Locale.ROOT) == "https"

    private data class Stored(val endpoint: String, val generation: String, val sealed: String)

    private fun readStored(): Stored? {
        val target = file
        if (!target.exists()) return null
        val text = target.readText(Charsets.UTF_8)
        val json = JSONObject(text)
        if (json.optInt("version", 0) != 1) throw IllegalStateException("Unsupported credential version.")
        val endpoint = json.optString("endpoint", "")
        val generation = json.optString("generation", "")
        val sealed = json.optString("sealed", "")
        if (endpoint.isEmpty() || generation.isEmpty() || sealed.isEmpty()) {
            throw IllegalStateException("The saved credential is incomplete.")
        }
        return Stored(endpoint, generation, sealed)
    }

    suspend fun inspect(endpoint: String): AssistantKeyState = withContext(Dispatchers.IO) {
        if (!isHttps(endpoint)) return@withContext AssistantKeyState.Absent
        val stored = try {
            readStored()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            return@withContext AssistantKeyState.Unreadable(sanitizeDetail(error.message, null))
        } ?: return@withContext AssistantKeyState.Absent
        if (stored.endpoint != endpoint) return@withContext AssistantKeyState.Mismatch(stored.endpoint)
        try {
            val secret = LocalSecrets.unseal(alias, binding(endpoint), stored.sealed)
            if (secret.isEmpty()) return@withContext AssistantKeyState.Unreadable("The saved key is empty.")
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            return@withContext AssistantKeyState.Unreadable(sanitizeDetail(error.message, null))
        }
        AssistantKeyState.Present(stored.generation)
    }

    suspend fun read(endpoint: String): String? = withContext(Dispatchers.IO) {
        if (!isHttps(endpoint)) return@withContext null
        val stored = readStored() ?: return@withContext null
        if (stored.endpoint != endpoint) return@withContext null
        val key = LocalSecrets.unseal(alias, binding(endpoint), stored.sealed)
        if (key.isEmpty()) throw IllegalStateException("The saved key is empty.")
        key
    }

    suspend fun store(endpoint: String, key: String?): String? = withContext(Dispatchers.IO) {
        if (key == null) {
            try {
                Files.deleteIfExists(file.toPath())
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                throw AssistantSettingsException(
                    AssistantSettingsProblem.KEY_UNAVAILABLE,
                    sanitizeDetail(error.message, null),
                )
            }
            try {
                LocalSecrets.remove(alias)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                throw AssistantSettingsException(
                    AssistantSettingsProblem.KEY_UNAVAILABLE,
                    sanitizeDetail(error.message, null),
                )
            }
            return@withContext null
        }
        if (!isHttps(endpoint) || assistantEndpointProblem(endpoint, true) != null) {
            throw AssistantSettingsException(AssistantSettingsProblem.KEY_REQUIRES_HTTPS)
        }
        val generation = UUID.randomUUID().toString()
        val sealed = try {
            LocalSecrets.seal(alias, binding(endpoint), key)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantSettingsException(
                AssistantSettingsProblem.KEY_UNAVAILABLE,
                sanitizeDetail(error.message, key),
            )
        }
        val json = JSONObject()
            .put("version", 1)
            .put("endpoint", endpoint)
            .put("generation", generation)
            .put("sealed", sealed)
        writeAtomically(json.toString().toByteArray(Charsets.UTF_8))
        generation
    }

    suspend fun readRaw(): String? = withContext(Dispatchers.IO) {
        val target = file
        if (!target.exists()) return@withContext null
        try {
            target.readText(Charsets.UTF_8)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantSettingsException(
                AssistantSettingsProblem.KEY_UNAVAILABLE,
                sanitizeDetail(error.message, null),
            )
        }
    }

    suspend fun writeRaw(raw: String?) = withContext(Dispatchers.IO) {
        try {
            if (raw == null) {
                Files.deleteIfExists(file.toPath())
            } else {
                writeAtomically(file, raw.toByteArray(Charsets.UTF_8))
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            if (error is AssistantSettingsException) throw error
            throw AssistantSettingsException(
                AssistantSettingsProblem.KEY_UNAVAILABLE,
                sanitizeDetail(error.message, null),
            )
        }
    }

    suspend fun sealRaw(endpoint: String, key: String): String = withContext(Dispatchers.IO) {
        if (!isHttps(endpoint) || assistantEndpointProblem(endpoint, true) != null) {
            throw AssistantSettingsException(AssistantSettingsProblem.KEY_REQUIRES_HTTPS)
        }
        val generation = UUID.randomUUID().toString()
        val sealed = try {
            LocalSecrets.seal(alias, binding(endpoint), key)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantSettingsException(
                AssistantSettingsProblem.KEY_UNAVAILABLE,
                sanitizeDetail(error.message, key),
            )
        }
        JSONObject()
            .put("version", 1)
            .put("endpoint", endpoint)
            .put("generation", generation)
            .put("sealed", sealed)
            .toString()
    }

    suspend fun removeAlias() = withContext(Dispatchers.IO) {
        try {
            LocalSecrets.remove(alias)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantSettingsException(
                AssistantSettingsProblem.KEY_UNAVAILABLE,
                sanitizeDetail(error.message, null),
            )
        }
    }

    private val pendingFile: File get() = File(directory, "$hash.pending")

    suspend fun readPending(): String? = withContext(Dispatchers.IO) {
        val target = pendingFile
        if (!target.exists()) return@withContext null
        target.readText(Charsets.UTF_8)
    }

    suspend fun writePending(text: String) = withContext(Dispatchers.IO) {
        writeAtomically(pendingFile, text.toByteArray(Charsets.UTF_8))
    }

    suspend fun clearPending() = withContext(Dispatchers.IO) {
        Files.deleteIfExists(pendingFile.toPath())
    }

    private fun writeAtomically(bytes: ByteArray) = writeAtomically(file, bytes)

    private fun writeAtomically(target: File, bytes: ByteArray) {
        try {
            if (!directory.exists() && !directory.mkdirs()) {
                throw IllegalStateException("Could not create the credential directory.")
            }
            val temp = File(directory, "$hash.${UUID.randomUUID()}.tmp")
            try {
                FileOutputStream(temp).use { out ->
                    out.write(bytes)
                    out.flush()
                    out.fd.sync()
                }
                Files.move(
                    temp.toPath(),
                    target.toPath(),
                    StandardCopyOption.ATOMIC_MOVE,
                    StandardCopyOption.REPLACE_EXISTING,
                )
            } finally {
                if (temp.exists()) temp.delete()
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: AssistantSettingsException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantSettingsException(
                AssistantSettingsProblem.KEY_UNAVAILABLE,
                sanitizeDetail(error.message, null),
            )
        }
    }
}
