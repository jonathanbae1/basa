package dev.basa.android.assistant

import dev.basa.android.app.Workspace
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.URI
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantException
import uniffi.basa_ffi.FfiAssistantProvider

enum class AssistantService {
    OPEN_AI,
    CLAUDE,
    GEMINI,
    OPEN_ROUTER,
    OLLAMA,
    LM_STUDIO,
    OTHER;

    val address: String?
        get() = when (this) {
            OPEN_AI -> "https://api.openai.com/v1"
            CLAUDE -> "https://api.anthropic.com/v1"
            GEMINI -> "https://generativelanguage.googleapis.com/v1beta/openai"
            OPEN_ROUTER -> "https://openrouter.ai/api/v1"
            OLLAMA, LM_STUDIO, OTHER -> null
        }

    val keyPageUrl: String?
        get() = when (this) {
            OPEN_AI -> "https://platform.openai.com/api-keys"
            CLAUDE -> "https://console.anthropic.com/settings/keys"
            GEMINI -> "https://aistudio.google.com/apikey"
            OPEN_ROUTER -> "https://openrouter.ai/settings/keys"
            OLLAMA, LM_STUDIO, OTHER -> null
        }

    val isHosted: Boolean get() = address != null

    private val defaultPort: Int?
        get() = when (this) {
            OLLAMA -> 11434
            LM_STUDIO -> 1234
            else -> null
        }

    fun endpoint(entry: String): String {
        address?.let { return it }
        val raw = entry.trim()
        if (raw.isEmpty() || raw.contains("://")) return raw
        val slash = raw.indexOf('/')
        val authority = if (slash >= 0) raw.substring(0, slash) else raw
        val rest = if (slash >= 0) raw.substring(slash) else ""
        val host = normalizeHost(authority)
        return when (this) {
            OLLAMA, LM_STUDIO -> {
                if (slash >= 0) "http://$host$rest"
                else if (hasPort(authority)) "http://$host$rest/v1"
                else "http://$host:${defaultPort}/v1"
            }
            OTHER -> if (slash >= 0) "https://$host$rest" else "https://$host"
            else -> address ?: ""
        }
    }

    companion object {
        fun matching(baseUrl: String): Pair<AssistantService, String> {
            val trimmed = baseUrl.trim()
            entries.firstOrNull { it.address != null && it.address == trimmed }?.let { return it to "" }
            val uri = runCatching { URI(trimmed) }.getOrNull()
            val host = uri?.host?.let(::stripBrackets)
            val service = when (uri?.port) {
                11434 -> OLLAMA
                1234 -> LM_STUDIO
                else -> null
            }
            if (service != null && !host.isNullOrBlank()) {
                val entry = if (service.endpoint(host) == trimmed) host else trimmed
                return service to entry
            }
            return OTHER to trimmed
        }
    }
}

fun assistantServiceNames(): List<String> = AssistantService.entries.map { it.name }

enum class AssistantEndpointProblem {
    MISSING,
    BAD_SCHEME,
    USER_INFO,
    QUERY,
    FRAGMENT,
    CONTROL,
    BAD_HOST,
    HTTP_NOT_LOCAL,
    KEY_ON_HTTP,
}

private fun stripBrackets(host: String): String =
    if (host.startsWith('[') && host.endsWith(']')) host.substring(1, host.length - 1) else host

private fun normalizeHost(authority: String): String {
    if (authority.startsWith('[')) return authority
    val colons = authority.count { it == ':' }
    return if (colons >= 2) "[$authority]" else authority
}

private fun hasPort(authority: String): Boolean {
    if (authority.startsWith('[')) {
        val end = authority.indexOf(']')
        return end >= 0 && end + 1 < authority.length && authority[end + 1] == ':' && end + 2 < authority.length &&
            authority.substring(end + 2).all { it.isDigit() }
    }
    if (authority.count { it == ':' } >= 2) return false
    val colon = authority.lastIndexOf(':')
    return colon > 0 && colon + 1 < authority.length && authority.substring(colon + 1).all { it.isDigit() }
}

fun assistantEndpointProblem(url: String, hasKey: Boolean): AssistantEndpointProblem? {
    if (url.any { it.isISOControl() }) return AssistantEndpointProblem.CONTROL
    val trimmed = url.trim()
    if (trimmed.isEmpty()) return AssistantEndpointProblem.MISSING
    if (trimmed.any { it.isISOControl() }) return AssistantEndpointProblem.CONTROL
    val uri = try {
        URI(trimmed)
    } catch (_: Exception) {
        return AssistantEndpointProblem.BAD_HOST
    }
    val scheme = uri.scheme?.lowercase(Locale.ROOT) ?: return AssistantEndpointProblem.BAD_SCHEME
    if (scheme != "http" && scheme != "https") return AssistantEndpointProblem.BAD_SCHEME
    if (trimmed.contains('?')) return AssistantEndpointProblem.QUERY
    if (trimmed.contains('#')) return AssistantEndpointProblem.FRAGMENT
    if (uri.rawUserInfo != null || authorityContainsUserInfo(trimmed)) return AssistantEndpointProblem.USER_INFO
    val authority = authorityOf(trimmed)
    if (authority.isEmpty() || authority.startsWith(':') || authority.endsWith(':')) {
        return AssistantEndpointProblem.BAD_HOST
    }
    val rawHost = uri.host
    if (rawHost.isNullOrBlank()) return AssistantEndpointProblem.BAD_HOST
    val host = stripBrackets(rawHost)
    if (host.isEmpty() || host.any { it.isWhitespace() || it == '@' || it == '/' || it == '\\' }) {
        return AssistantEndpointProblem.BAD_HOST
    }
    if (uri.port != -1 && uri.port !in 1..65535) return AssistantEndpointProblem.BAD_HOST
    if (scheme == "http") {
        if (!isLocalHost(host)) return AssistantEndpointProblem.HTTP_NOT_LOCAL
        if (hasKey) return AssistantEndpointProblem.KEY_ON_HTTP
    }
    return null
}

private fun authorityOf(url: String): String {
    val start = url.indexOf("://")
    if (start < 0) return ""
    val rest = url.substring(start + 3)
    val end = rest.indexOfFirst { it == '/' || it == '?' || it == '#' }
    return if (end < 0) rest else rest.substring(0, end)
}

private fun authorityContainsUserInfo(url: String): Boolean = authorityOf(url).contains('@')

private fun isLocalHost(host: String): Boolean {
    val lower = host.lowercase(Locale.ROOT)
    if (lower == "localhost" || lower.endsWith(".localhost") || lower.endsWith(".local")) return true
    val v4 = parseIPv4(lower)
    if (v4 != null) {
        return when {
            v4[0] == 127 -> true
            v4[0] == 10 -> true
            v4[0] == 172 && v4[1] in 16..31 -> true
            v4[0] == 192 && v4[1] == 168 -> true
            v4[0] == 169 && v4[1] == 254 -> true
            else -> false
        }
    }
    if (!lower.contains(':')) return false
    if (!lower.all { it.isDigit() || it in 'a'..'f' || it == ':' || it == '.' }) return false
    val address = try {
        InetAddress.getByName(lower)
    } catch (_: Exception) {
        return false
    }
    if (address is Inet4Address) return false
    if (address !is Inet6Address) return false
    val bytes = address.address
    if (bytes.size != 16) return false
    val loopback = bytes.take(15).all { it.toInt() == 0 } && bytes[15].toInt() == 1
    if (loopback) return true
    val uniqueLocal = (bytes[0].toInt() and 0xfe) == 0xfc
    if (uniqueLocal) return true
    val linkLocal = (bytes[0].toInt() and 0xff) == 0xfe && (bytes[1].toInt() and 0xc0) == 0x80
    return linkLocal
}

private fun parseIPv4(host: String): IntArray? {
    val parts = host.split('.')
    if (parts.size != 4) return null
    val result = IntArray(4)
    for ((index, part) in parts.withIndex()) {
        if (part.isEmpty() || part.length > 3 || part.any { !it.isDigit() }) return null
        if (part.length > 1 && part.startsWith('0')) return null
        val value = part.toIntOrNull() ?: return null
        if (value !in 0..255) return null
        result[index] = value
    }
    return result
}

internal fun FfiAssistantConfig.usable(): Boolean =
    provider == FfiAssistantProvider.OPEN_AI_COMPATIBLE &&
        command == null &&
        !viaOrca &&
        baseUrl.isNotBlank() &&
        model.isNotBlank() &&
        assistantEndpointProblem(baseUrl, false) == null

suspend fun Workspace.writeAssistantText(
    config: FfiAssistantConfig,
    requestId: String,
    rules: String,
    text: String,
): String {
    if (requestId.isBlank()) throw FfiAssistantException.Vault("Missing request id.")
    if (!config.usable() || config.provider != FfiAssistantProvider.OPEN_AI_COMPATIBLE || config.command != null || config.viaOrca) {
        throw FfiAssistantException.NotSetUp("The assistant is not set up for this request.")
    }
    val session = assistant
    if (session.settingsProblem != null) {
        throw FfiAssistantException.NotSetUp("The assistant setup needs attention.")
    }
    val keys = AssistantKeys(this)
    val secret = try {
        keys.read(config.baseUrl)
    } catch (error: kotlinx.coroutines.CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw FfiAssistantException.Vault(sanitizeDetail(error.message, null) ?: "The saved API key could not be read.")
    }
    if (assistantEndpointProblem(config.baseUrl, secret != null) != null) {
        throw FfiAssistantException.NotSetUp("The assistant server address is not valid for this request.")
    }
    val service = AssistantService.matching(config.baseUrl).first
    if (service.isHosted && secret == null) {
        throw FfiAssistantException.NotSetUp("The API key is missing. Add it in Assistant settings.")
    }
    // The provider call blocks on a core thread, so cancellation must reach assistantCancel on its
    // own lane; waiting for the caller's coroutine to unwind would leave the request running.
    val job = scope.async(Dispatchers.IO) {
        perform { vault -> vault.assistantWriteText(config, secret, requestId, rules, text) }
    }
    try {
        return job.await()
    } catch (error: CancellationException) {
        withContext(NonCancellable + Dispatchers.IO) {
            try {
                perform { vault -> vault.assistantCancel(requestId) }
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (other: Throwable) {
                report(other)
            }
        }
        job.cancel()
        throw error
    }
}
