package dev.basa.android.assistant

import dev.basa.android.app.Workspace
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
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

    suspend fun commit(config: FfiAssistantConfig?, key: KeyChoice, saveFirst: Boolean) {
        commitGate.withLock {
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

                val previousHadKey = if (previous == null) {
                    false
                } else {
                    try {
                        keys.inspect(previous.baseUrl) is AssistantKeyState.Present
                    } catch (error: CancellationException) {
                        throw error
                    } catch (_: Throwable) {
                        false
                    }
                }

                try {
                    workspace.perform { vault -> vault.assistantSetConfig(next) }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    throw AssistantSettingsException(AssistantSettingsProblem.FAILED, sanitizeDetail(error.message, null))
                }

                try {
                    val generation: String = when {
                        next == null -> {
                            keys.store("", null)
                            "none"
                        }
                        key is KeyChoice.Keep -> when {
                            existingState is AssistantKeyState.Present -> existingState.generation
                            else -> {
                                // Keys never travel to a different address.
                                keys.store(next.baseUrl, null)
                                "none"
                            }
                        }
                        key is KeyChoice.Remove -> {
                            keys.store(next.baseUrl, null)
                            "none"
                        }
                        else -> {
                            if (replacementKey == null) {
                                keys.store(next.baseUrl, null)
                                "none"
                            } else {
                                keys.store(next.baseUrl, replacementKey)
                                    ?: throw AssistantSettingsException(AssistantSettingsProblem.KEY_UNAVAILABLE)
                            }
                        }
                    }
                    session.clearSettingsProblem()
                    session.applyConfig(next, generation)
                } catch (error: CancellationException) {
                    throw error
                } catch (credentialError: Throwable) {
                    val keyDetail = when (credentialError) {
                        is AssistantSettingsException -> sanitizeDetail(credentialError.detail, replacementKey)
                        else -> sanitizeDetail(credentialError.message, replacementKey)
                    }
                    val restoreError = try {
                        workspace.perform { vault -> vault.assistantSetConfig(previous) }
                        null
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        sanitizeDetail(error.message, null)
                    }
                    if (restoreError != null) {
                        val combined = listOfNotNull(keyDetail, restoreError).joinToString(" · ")
                        session.blockSends(AssistantSettingsProblem.KEY_RESTORE_FAILED, combined)
                        throw AssistantSettingsException(AssistantSettingsProblem.KEY_RESTORE_FAILED, combined)
                    }
                    if (previous != null && previousHadKey) {
                        val stillPresent = try {
                            keys.inspect(previous.baseUrl) is AssistantKeyState.Present
                        } catch (error: CancellationException) {
                            throw error
                        } catch (_: Throwable) {
                            false
                        }
                        if (!stillPresent) {
                            session.blockSends(AssistantSettingsProblem.KEY_RESTORE_FAILED, keyDetail)
                            throw AssistantSettingsException(AssistantSettingsProblem.KEY_RESTORE_FAILED, keyDetail)
                        }
                    }
                    val problem = (credentialError as? AssistantSettingsException)?.problem
                        ?: AssistantSettingsProblem.KEY_UNAVAILABLE
                    throw AssistantSettingsException(problem, keyDetail)
                }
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
