package dev.basa.android.assistant

import dev.basa.android.app.Workspace
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.basa_ffi.FfiAssistantCheck
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantProvider

sealed class KeyChoice {
    object Keep : KeyChoice() {
        override fun toString(): String = "Keep"
    }

    object Remove : KeyChoice() {
        override fun toString(): String = "Remove"
    }

    class Replace(val key: String) : KeyChoice() {
        override fun toString(): String = "Replace(***)"
    }
}

enum class AssistantSettingsProblem {
    ADDRESS_INVALID,
    HTTPS_REQUIRED,
    KEY_REQUIRES_HTTPS,
    INVALID_KEY,
    MISSING_KEY,
    NO_MODEL,
    UNSUPPORTED_PROVIDER,
    KEY_UNAVAILABLE,
    KEY_MISMATCH,
    KEY_RESTORE_FAILED,
    FAILED,
}

class AssistantSettingsException(
    val problem: AssistantSettingsProblem,
    val detail: String? = null,
) : Exception(detail ?: problem.name)

class AssistantSettingsStore internal constructor(private val session: AssistantSession) {
    private val workspace: Workspace get() = session.workspace
    private val keys: AssistantKeys by lazy { AssistantKeys(session.workspace) }
    private val commitGate = Mutex()

    suspend fun load(): FfiAssistantConfig? {
        val raw = workspace.perform { vault -> vault.assistantConfig() } ?: return null
        return try {
            validated(raw, requireModel = true)
        } catch (_: AssistantSettingsException) {
            null
        }
    }

    suspend fun hasSavedKey(endpoint: String): Boolean {
        val trimmed = endpoint.trim()
        if (trimmed.isEmpty()) return false
        return try {
            when (val state = keys.inspect(trimmed)) {
                is AssistantKeyState.Present -> true
                is AssistantKeyState.Absent -> false
                is AssistantKeyState.Mismatch -> {
                    session.blockSends(AssistantSettingsProblem.KEY_MISMATCH, null)
                    false
                }
                is AssistantKeyState.Unreadable -> {
                    session.blockSends(AssistantSettingsProblem.KEY_UNAVAILABLE, state.detail)
                    true
                }
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantSettingsException(AssistantSettingsProblem.KEY_UNAVAILABLE, sanitizeDetail(error.message, null))
        }
    }

    suspend fun forgetKey(endpoint: String) {
        session.stopAndSettle()
        try {
            keys.store(endpoint.trim(), null)
        } catch (error: CancellationException) {
            throw error
        } catch (error: AssistantSettingsException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantSettingsException(AssistantSettingsProblem.KEY_UNAVAILABLE, sanitizeDetail(error.message, null))
        }
        session.clearSettingsProblem()
        session.applyConfig(session.config, "none")
    }

    suspend fun check(config: FfiAssistantConfig, key: KeyChoice): FfiAssistantCheck {
        val normalized = validated(config, requireModel = false)
        val baseProblem = assistantEndpointProblem(normalized.baseUrl, false)
        if (baseProblem != null) throw endpointException(baseProblem)
        val secret = when (key) {
            KeyChoice.Keep -> {
                if (session.config?.baseUrl != normalized.baseUrl) {
                    null
                } else {
                    try {
                        keys.read(normalized.baseUrl)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        throw AssistantSettingsException(
                            AssistantSettingsProblem.KEY_UNAVAILABLE,
                            sanitizeDetail(error.message, null),
                        )
                    }
                }
            }
            KeyChoice.Remove -> null
            is KeyChoice.Replace -> {
                val entered = key.key.trim()
                if (entered.isEmpty()) {
                    null
                } else {
                    validateKeyChars(entered)
                    val problem = assistantEndpointProblem(normalized.baseUrl, true)
                    if (problem != null) throw endpointException(problem)
                    entered
                }
            }
        }
        if (AssistantService.matching(normalized.baseUrl).first.isHosted && secret == null) {
            throw AssistantSettingsException(AssistantSettingsProblem.MISSING_KEY)
        }
        return try {
            workspace.perform { vault -> vault.assistantCheck(normalized, secret) }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantSettingsException(AssistantSettingsProblem.FAILED, sanitizeDetail(error.message, secret))
        }
    }

    private data class PendingCommit(
        val previous: FfiAssistantConfig?,
        val next: FfiAssistantConfig?,
        val previousKey: String?,
        val nextKey: String?,
    )

    private fun encodePending(pending: PendingCommit): String = JSONObject()
        .put("version", 1)
        .put("previous", encodeConfig(pending.previous))
        .put("next", encodeConfig(pending.next))
        .put("previousKey", pending.previousKey ?: JSONObject.NULL)
        .put("nextKey", pending.nextKey ?: JSONObject.NULL)
        .toString()

    private fun decodePending(text: String): PendingCommit {
        val json = JSONObject(text)
        if (json.optInt("version", 0) != 1) throw IllegalStateException("Unsupported pending change.")
        return PendingCommit(
            previous = decodeConfig(json.opt("previous")),
            next = decodeConfig(json.opt("next")),
            previousKey = if (json.isNull("previousKey")) null else json.getString("previousKey"),
            nextKey = if (json.isNull("nextKey")) null else json.getString("nextKey"),
        )
    }

    private fun encodeConfig(config: FfiAssistantConfig?): Any = config?.let {
        JSONObject()
            .put("provider", it.provider.name)
            .put("baseUrl", it.baseUrl)
            .put("model", it.model)
            .put("viaOrca", it.viaOrca)
    } ?: JSONObject.NULL

    private fun decodeConfig(value: Any?): FfiAssistantConfig? {
        if (value == null || value == JSONObject.NULL) return null
        val json = value as JSONObject
        val provider = when (json.getString("provider")) {
            FfiAssistantProvider.OPEN_AI_COMPATIBLE.name -> FfiAssistantProvider.OPEN_AI_COMPATIBLE
            else -> throw IllegalStateException("Unsupported pending provider.")
        }
        return FfiAssistantConfig(
            provider = provider,
            baseUrl = json.getString("baseUrl"),
            model = json.getString("model"),
            command = null,
            viaOrca = json.optBoolean("viaOrca"),
        )
    }

    /** Completes or rolls back a configuration and credential change interrupted before it finished. */
    internal suspend fun recoverPending(): Boolean {
        val text = try {
            keys.readPending()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            session.blockSends(AssistantSettingsProblem.KEY_RESTORE_FAILED, sanitizeDetail(error.message, null))
            return false
        } ?: return true
        val pending = try {
            decodePending(text)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            session.blockSends(AssistantSettingsProblem.KEY_RESTORE_FAILED, sanitizeDetail(error.message, null))
            return false
        }
        val stored = try {
            workspace.perform { vault -> vault.assistantConfig() }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            session.blockSends(AssistantSettingsProblem.KEY_RESTORE_FAILED, sanitizeDetail(error.message, null))
            return false
        }
        val forward = stored == pending.next
        val rollback = stored == pending.previous
        if (!forward && !rollback) {
            session.blockSends(
                AssistantSettingsProblem.KEY_RESTORE_FAILED,
                "The assistant settings changed while a saved change was being applied.",
            )
            return false
        }
        return try {
            withContext(NonCancellable) {
                if (forward) {
                    keys.writeRaw(pending.nextKey)
                    if (pending.nextKey == null) keys.removeAlias()
                } else {
                    keys.writeRaw(pending.previousKey)
                }
                keys.clearPending()
            }
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            session.blockSends(AssistantSettingsProblem.KEY_RESTORE_FAILED, sanitizeDetail(error.message, null))
            false
        }
    }

    suspend fun commit(config: FfiAssistantConfig?, key: KeyChoice, saveFirst: Boolean) {
        commitGate.withLock {
            if (!recoverPending()) {
                throw AssistantSettingsException(
                    AssistantSettingsProblem.KEY_RESTORE_FAILED,
                    session.settingsProblemDetail,
                )
            }
            session.enterSaving()
            try {
                val previous = session.config
                val next = if (config == null) null else validated(config, requireModel = true)
                val existingState = if (next != null && key is KeyChoice.Keep && previous?.baseUrl == next.baseUrl) {
                    try {
                        keys.inspect(next.baseUrl)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        throw AssistantSettingsException(
                            AssistantSettingsProblem.KEY_UNAVAILABLE,
                            sanitizeDetail(error.message, null),
                        )
                    }
                } else {
                    null
                }
                if (existingState is AssistantKeyState.Unreadable) {
                    throw AssistantSettingsException(AssistantSettingsProblem.KEY_UNAVAILABLE, existingState.detail)
                }
                var replacementKey: String? = null
                if (next != null) {
                    if (key is KeyChoice.Replace) {
                        val entered = key.key.trim()
                        if (entered.isNotEmpty()) {
                            validateKeyChars(entered)
                            replacementKey = entered
                            val problem = assistantEndpointProblem(next.baseUrl, true)
                            if (problem != null) throw endpointException(problem)
                        }
                    }
                    val reuse = key is KeyChoice.Keep && existingState is AssistantKeyState.Present
                    val willHaveKey = replacementKey != null || reuse
                    val problem = assistantEndpointProblem(next.baseUrl, willHaveKey)
                    if (problem != null) throw endpointException(problem)
                    if (AssistantService.matching(next.baseUrl).first.isHosted && !willHaveKey) {
                        throw AssistantSettingsException(AssistantSettingsProblem.MISSING_KEY)
                    }
                }

                session.stopAndSettle()
                if (saveFirst) {
                    try {
                        session.saveAllForSwitch()
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        val failure = error.toAssistantFailure()
                        throw AssistantSettingsException(
                            failure.kind.toSettingsProblem(),
                            failure.detail ?: error.message,
                        )
                    }
                }

                val previousKeyRaw = try {
                    keys.readRaw()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    throw AssistantSettingsException(
                        (error as? AssistantSettingsException)?.problem ?: AssistantSettingsProblem.KEY_UNAVAILABLE,
                        sanitizeDetail(error.message, null),
                    )
                }
                if (existingState is AssistantKeyState.Present && previousKeyRaw == null) {
                    throw AssistantSettingsException(AssistantSettingsProblem.KEY_UNAVAILABLE)
                }
                val nextKeyRaw: String? = when {
                    next == null -> null
                    key is KeyChoice.Keep -> when {
                        existingState is AssistantKeyState.Present -> previousKeyRaw
                        else -> null
                    }
                    key is KeyChoice.Remove -> null
                    else -> replacementKey?.let { keys.sealRaw(next.baseUrl, it) }
                }
                val pending = PendingCommit(previous, next, previousKeyRaw, nextKeyRaw)
                try {
                    keys.writePending(encodePending(pending))
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    throw AssistantSettingsException(
                        (error as? AssistantSettingsException)?.problem ?: AssistantSettingsProblem.FAILED,
                        sanitizeDetail(error.message, replacementKey),
                    )
                }
                var commitError: Throwable? = null
                try {
                    if (nextKeyRaw != previousKeyRaw) keys.writeRaw(nextKeyRaw)
                    if (next != previous) {
                        workspace.perform { vault -> vault.assistantSetConfig(next) }
                    }
                } catch (error: CancellationException) {
                    withContext(NonCancellable) { recoverPending() }
                    throw error
                } catch (error: Throwable) {
                    commitError = error
                }
                if (commitError != null) {
                    withContext(NonCancellable) { recoverPending() }
                    val storedAfter = try {
                        workspace.perform { vault -> vault.assistantConfig() }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (_: Throwable) {
                        null
                    }
                    if (storedAfter != next || session.settingsProblem != null) {
                        val detail = when (commitError) {
                            is AssistantSettingsException -> sanitizeDetail(commitError.detail, replacementKey)
                            else -> sanitizeDetail(commitError.message, replacementKey)
                        }
                        val combined = listOfNotNull(detail, session.settingsProblemDetail).joinToString(" · ")
                        session.blockSends(AssistantSettingsProblem.KEY_RESTORE_FAILED, combined)
                        throw AssistantSettingsException(
                            AssistantSettingsProblem.KEY_RESTORE_FAILED,
                            combined,
                        )
                    }
                }
                try {
                    if (nextKeyRaw == null) keys.removeAlias()
                    keys.clearPending()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    val detail = sanitizeDetail(error.message, replacementKey)
                    session.blockSends(AssistantSettingsProblem.KEY_RESTORE_FAILED, detail)
                    throw AssistantSettingsException(AssistantSettingsProblem.KEY_RESTORE_FAILED, detail)
                }
                val generation = nextKeyRaw?.let { raw ->
                    runCatching { JSONObject(raw).optString("generation") }.getOrNull()
                }?.takeIf { it.isNotEmpty() } ?: "none"
                session.clearSettingsProblem()
                session.applyConfig(next, generation)
            } finally {
                session.leaveSaving()
            }
        }
    }

    private fun validated(config: FfiAssistantConfig, requireModel: Boolean): FfiAssistantConfig =
        validatedAssistantConfig(config, requireModel)

    private fun endpointException(problem: AssistantEndpointProblem): AssistantSettingsException =
        assistantEndpointException(problem)

    private fun validateKeyChars(key: String) {
        if (!key.all { it.code in 33..126 }) {
            throw AssistantSettingsException(AssistantSettingsProblem.INVALID_KEY)
        }
    }
}

private fun AssistantFailureKind.toSettingsProblem(): AssistantSettingsProblem = when (this) {
    AssistantFailureKind.KEY_UNAVAILABLE -> AssistantSettingsProblem.KEY_UNAVAILABLE
    AssistantFailureKind.KEY_MISMATCH -> AssistantSettingsProblem.KEY_MISMATCH
    AssistantFailureKind.KEY_RESTORE_FAILED -> AssistantSettingsProblem.KEY_RESTORE_FAILED
    else -> AssistantSettingsProblem.FAILED
}

internal fun validatedAssistantConfig(config: FfiAssistantConfig, requireModel: Boolean): FfiAssistantConfig {
    if (config.provider != FfiAssistantProvider.OPEN_AI_COMPATIBLE || config.command != null || config.viaOrca) {
        throw AssistantSettingsException(AssistantSettingsProblem.UNSUPPORTED_PROVIDER)
    }
    val base = config.baseUrl.trim()
    val model = config.model.trim()
    if (base.isEmpty()) throw AssistantSettingsException(AssistantSettingsProblem.ADDRESS_INVALID)
    if (requireModel && model.isEmpty()) throw AssistantSettingsException(AssistantSettingsProblem.NO_MODEL)
    val problem = assistantEndpointProblem(base, false)
    if (problem != null) throw assistantEndpointException(problem)
    return FfiAssistantConfig(
        provider = FfiAssistantProvider.OPEN_AI_COMPATIBLE,
        baseUrl = base,
        model = model,
        command = null,
        viaOrca = false,
    )
}

internal fun assistantEndpointException(problem: AssistantEndpointProblem): AssistantSettingsException = when (problem) {
    AssistantEndpointProblem.MISSING,
    AssistantEndpointProblem.BAD_SCHEME,
    AssistantEndpointProblem.USER_INFO,
    AssistantEndpointProblem.QUERY,
    AssistantEndpointProblem.FRAGMENT,
    AssistantEndpointProblem.CONTROL,
    AssistantEndpointProblem.BAD_HOST -> AssistantSettingsException(AssistantSettingsProblem.ADDRESS_INVALID)
    AssistantEndpointProblem.HTTP_NOT_LOCAL -> AssistantSettingsException(AssistantSettingsProblem.HTTPS_REQUIRED)
    AssistantEndpointProblem.KEY_ON_HTTP -> AssistantSettingsException(AssistantSettingsProblem.KEY_REQUIRES_HTTPS)
}
