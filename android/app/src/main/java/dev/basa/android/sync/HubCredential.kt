package dev.basa.android.sync

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.MutablePreferences
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.byteArrayPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.KeyStoreException
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.FfiHubConfig

private const val RECORD_VERSION = 1
private const val GCM_TAG_BITS = 128
private const val GCM_IV_BYTES = 12
private const val AAD_PREFIX = "basa-hub-credential"

internal class ConfigureUnchanged(val original: Throwable) : Exception(original)

internal class CredentialKeyMissing : Exception()
internal class CredentialLocked : Exception()
internal class CredentialBadData : Exception()

internal interface CredentialSealer {
    class Sealed(val iv: ByteArray, val ciphertext: ByteArray)
    fun seal(aad: ByteArray, plaintext: ByteArray): Sealed
    fun open(aad: ByteArray, iv: ByteArray, ciphertext: ByteArray): ByteArray
    fun delete()
}

internal class AndroidCredentialSealer(private val alias: String) : CredentialSealer {
    private val holder: KeyStore by lazy {
        KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    }

    private fun keyStore(): KeyStore {
        return try {
            holder
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            throw CredentialLocked()
        }
    }

    private fun existingKey(): SecretKey? {
        return try {
            (keyStore().getKey(alias, null) as? SecretKey)
        } catch (error: UnrecoverableKeyException) {
            throw CredentialKeyMissing()
        } catch (error: KeyStoreException) {
            throw CredentialLocked()
        }
    }

    private fun createKey(): SecretKey {
        try {
            val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            val spec = KeyGenParameterSpec.Builder(
                alias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setRandomizedEncryptionRequired(true)
                .setUserAuthenticationRequired(false)
                .build()
            generator.init(spec)
            return generator.generateKey()
        } catch (error: Exception) {
            if (error is java.security.ProviderException &&
                error.cause is android.security.keystore.KeyPermanentlyInvalidatedException
            ) {
                throw CredentialKeyMissing()
            }
            throw CredentialLocked()
        }
    }

    override fun seal(aad: ByteArray, plaintext: ByteArray): CredentialSealer.Sealed {
        var key = try {
            existingKey()
        } catch (_: CredentialKeyMissing) {
            null
        }
        if (key == null) {
            try {
                keyStore().deleteEntry(alias)
            } catch (error: KeyStoreException) {
                throw CredentialLocked()
            }
            key = createKey()
        }
        return try {
            encrypt(key, aad, plaintext)
        } catch (error: KeyPermanentlyInvalidatedException) {
            // An explicit re-pair may replace an invalidated key; never replace it on read.
            try {
                keyStore().deleteEntry(alias)
            } catch (deleteError: KeyStoreException) {
                throw CredentialLocked()
            }
            val replacement = createKey()
            try {
                encrypt(replacement, aad, plaintext)
            } catch (second: KeyPermanentlyInvalidatedException) {
                throw CredentialKeyMissing()
            } catch (second: GeneralSecurityException) {
                throw CredentialLocked()
            }
        } catch (error: GeneralSecurityException) {
            throw CredentialLocked()
        }
    }

    private fun encrypt(key: SecretKey, aad: ByteArray, plaintext: ByteArray): CredentialSealer.Sealed {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        cipher.updateAAD(aad)
        val ciphertext = cipher.doFinal(plaintext)
        return CredentialSealer.Sealed(cipher.iv, ciphertext)
    }

    override fun open(aad: ByteArray, iv: ByteArray, ciphertext: ByteArray): ByteArray {
        val key = existingKey() ?: throw CredentialKeyMissing()
        if (iv.size != GCM_IV_BYTES || ciphertext.size < GCM_TAG_BITS / 8) {
            throw CredentialBadData()
        }
        return try {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(GCM_TAG_BITS, iv))
            cipher.updateAAD(aad)
            cipher.doFinal(ciphertext)
        } catch (error: AEADBadTagException) {
            throw CredentialBadData()
        } catch (error: KeyPermanentlyInvalidatedException) {
            throw CredentialKeyMissing()
        } catch (error: GeneralSecurityException) {
            throw CredentialLocked()
        }
    }

    override fun delete() {
        try {
            keyStore().deleteEntry(alias)
        } catch (error: KeyStoreException) {
            throw CredentialLocked()
        }
    }
}

fun normalizeHub(address: String, allowTestLoopback: Boolean): String {
    val trimmed = address.trim()
    if (trimmed.isEmpty()) throw IllegalArgumentException("empty address")
    var url = trimmed
    while (url.endsWith('/')) url = url.dropLast(1)
    if (url.isEmpty()) throw IllegalArgumentException("empty address")
    if (url.any { it.isWhitespace() || it.isISOControl() || it == '\\' || it == '?' || it == '#' }) {
        throw IllegalArgumentException("forbidden character")
    }
    val isLoopbackScheme: Boolean
    val rest: String
    when {
        url.startsWith("https://") -> {
            isLoopbackScheme = false
            rest = url.substring("https://".length)
        }
        url.startsWith("http://") -> {
            if (!allowTestLoopback) throw IllegalArgumentException("http is not allowed")
            isLoopbackScheme = true
            rest = url.substring("http://".length)
        }
        else -> throw IllegalArgumentException("scheme")
    }
    val slash = rest.indexOf('/')
    val authority = if (slash < 0) rest else rest.substring(0, slash)
    val path = if (slash < 0) "" else rest.substring(slash)
    if (authority.isEmpty() || authority.contains('@')) throw IllegalArgumentException("authority")
    val (host, port) = parseAuthority(authority)
    if (isLoopbackScheme) {
        if (host != "127.0.0.1" || port == null || authority != "127.0.0.1:$port") {
            throw IllegalArgumentException("loopback")
        }
    }
    if (path.isNotEmpty()) {
        if (!path.startsWith('/')) throw IllegalArgumentException("path")
        if (path.split('/').drop(1).any { it.isEmpty() }) throw IllegalArgumentException("path")
    }
    return url
}

private fun parseAuthority(authority: String): Pair<String, String?> {
    var host: String
    var port: String? = null
    if (authority.startsWith('[')) {
        val end = authority.indexOf(']')
        if (end <= 1) throw IllegalArgumentException("host")
        host = authority.substring(0, end + 1)
        val inside = authority.substring(1, end)
        if (inside.any { !(it.isDigit() || it in 'a'..'f' || it in 'A'..'F' || it == ':' || it == '.') } ||
            !inside.contains(':')
        ) {
            throw IllegalArgumentException("host")
        }
        val rest = authority.substring(end + 1)
        if (rest.isNotEmpty()) {
            if (!rest.startsWith(':')) throw IllegalArgumentException("authority")
            port = rest.substring(1)
        }
    } else {
        val colon = authority.indexOf(':')
        if (colon >= 0) {
            if (authority.indexOf(':', colon + 1) >= 0) throw IllegalArgumentException("authority")
            host = authority.substring(0, colon)
            port = authority.substring(colon + 1)
        } else {
            host = authority
        }
        if (host.isEmpty() || host.length > 253) throw IllegalArgumentException("host")
        val labels = host.split('.')
        if (labels.any { label ->
                label.isEmpty() || label.length > 63 ||
                    label.startsWith('-') || label.endsWith('-') ||
                    label.any { !(it.isDigit() || it in 'a'..'z' || it in 'A'..'Z' || it == '-') }
            }
        ) {
            throw IllegalArgumentException("host")
        }
    }
    if (port != null) {
        if (port.isEmpty() || port.length > 5 || port.any { !it.isDigit() }) {
            throw IllegalArgumentException("port")
        }
        val number = port.toIntOrNull() ?: throw IllegalArgumentException("port")
        if (number !in 1..65535) throw IllegalArgumentException("port")
    }
    return host to port
}

class HubCredential internal constructor(
    private val data: DataStore<Preferences>,
    private val workspaceKey: String,
    private val allowTestLoopback: Boolean,
    private val sealer: CredentialSealer,
) {
    constructor(store: SyncStore, key: String) : this(
        data = store.data,
        workspaceKey = key,
        allowTestLoopback = store.allowTestLoopback,
        sealer = AndroidCredentialSealer("basa-hub-$key"),
    )

    private val prefix = "credential.$workspaceKey"
    private val activeVersion = intPreferencesKey("$prefix.version")
    private val activeUrl = stringPreferencesKey("$prefix.url")
    private val activeIv = byteArrayPreferencesKey("$prefix.iv")
    private val activeSealed = byteArrayPreferencesKey("$prefix.sealed")
    private val pendingMarker = booleanPreferencesKey("$prefix.pending")
    private val pendingVersion = intPreferencesKey("$prefix.pending.version")
    private val pendingUrl = stringPreferencesKey("$prefix.pending.url")
    private val pendingIv = byteArrayPreferencesKey("$prefix.pending.iv")
    private val pendingSealed = byteArrayPreferencesKey("$prefix.pending.sealed")

    private data class Record(
        val version: Int,
        val url: String,
        val iv: ByteArray,
        val sealed: ByteArray,
    )

    private data class Snapshot(
        val activeVersion: Int?,
        val activeUrl: String?,
        val activeIv: ByteArray?,
        val activeSealed: ByteArray?,
        val pendingMarker: Boolean?,
        val pendingVersion: Int?,
        val pendingUrl: String?,
        val pendingIv: ByteArray?,
        val pendingSealed: ByteArray?,
    )

    suspend fun replace(config: FfiHubConfig, token: String, configure: suspend () -> Unit) {
        val url = try {
            normalizeHub(config.url, allowTestLoopback)
        } catch (error: IllegalArgumentException) {
            throw HubFailure(HubProblem.ADDRESS)
        }
        if (url != config.url) throw HubFailure(HubProblem.ADDRESS)
        if (!validSecret(token)) throw HubFailure(HubProblem.CREDENTIAL)

        val snapshot = withContext(Dispatchers.IO) { snapshotOrThrow() }
        val sealed = withContext(Dispatchers.IO) {
            try {
                sealer.seal(aad(RECORD_VERSION, workspaceKey, url), token.toByteArray(Charsets.UTF_8))
            } catch (error: CredentialLocked) {
                throw HubFailure(HubProblem.UNLOCK)
            } catch (error: CredentialKeyMissing) {
                throw HubFailure(HubProblem.CREDENTIAL)
            } catch (error: CredentialBadData) {
                throw HubFailure(HubProblem.CREDENTIAL)
            }
        }
        withContext(Dispatchers.IO) {
            try {
                data.edit { prefs ->
                    prefs[pendingMarker] = true
                    prefs[pendingVersion] = RECORD_VERSION
                    prefs[pendingUrl] = url
                    prefs[pendingIv] = sealed.iv
                    prefs[pendingSealed] = sealed.ciphertext
                }
            } catch (error: IOException) {
                throw HubFailure(HubProblem.STORAGE)
            }
        }
        try {
            configure()
        } catch (error: kotlinx.coroutines.CancellationException) {
            throw error
        } catch (error: ConfigureUnchanged) {
            withContext(Dispatchers.IO) {
                try {
                    restore(snapshot)
                } catch (restoreError: IOException) {
                    throw HubFailure(HubProblem.STORAGE)
                }
            }
            throw error.original
        }
        withContext(Dispatchers.IO) {
            try {
                data.edit { prefs ->
                    prefs[activeVersion] = RECORD_VERSION
                    prefs[activeUrl] = url
                    prefs[activeIv] = sealed.iv
                    prefs[activeSealed] = sealed.ciphertext
                    clearPending(prefs)
                }
            } catch (error: IOException) {
                // The pending marker stays set, so the credential is blocked until an explicit reconnect.
                throw HubFailure(HubProblem.STORAGE)
            }
        }
    }

    suspend fun read(config: FfiHubConfig?): String? = withContext(Dispatchers.IO) {
        val prefs = try {
            data.data.first()
        } catch (error: IOException) {
            throw HubFailure(HubProblem.STORAGE)
        }
        if (hasPending(prefs)) throw HubFailure(HubProblem.CREDENTIAL)
        val record = parse(prefs, pending = false) ?: return@withContext null
        config ?: throw HubFailure(HubProblem.CREDENTIAL)
        val bound = try {
            normalizeHub(record.url, allowTestLoopback)
        } catch (error: IllegalArgumentException) {
            throw HubFailure(HubProblem.CREDENTIAL)
        }
        if (bound != record.url || record.url != config.url) throw HubFailure(HubProblem.CREDENTIAL)
        val plain = try {
            sealer.open(aad(record.version, workspaceKey, bound), record.iv, record.sealed)
        } catch (error: CredentialKeyMissing) {
            throw HubFailure(HubProblem.CREDENTIAL)
        } catch (error: CredentialBadData) {
            throw HubFailure(HubProblem.CREDENTIAL)
        } catch (error: CredentialLocked) {
            throw HubFailure(HubProblem.UNLOCK)
        }
        val token = plain.toString(Charsets.UTF_8)
        if (!validSecret(token)) throw HubFailure(HubProblem.CREDENTIAL)
        token
    }

    suspend fun remove() = withContext(Dispatchers.IO) {
        try {
            data.edit { prefs ->
                clearActive(prefs)
                clearPending(prefs)
            }
        } catch (error: IOException) {
            throw HubFailure(HubProblem.STORAGE)
        }
        try {
            sealer.delete()
        } catch (error: CredentialLocked) {
            throw HubFailure(HubProblem.UNLOCK)
        } catch (error: CredentialKeyMissing) {
            // Nothing to remove.
        }
    }

    private suspend fun snapshotOrThrow(): Snapshot {
        val prefs = try {
            data.data.first()
        } catch (error: IOException) {
            throw HubFailure(HubProblem.STORAGE)
        }
        return Snapshot(
            activeVersion = prefs[activeVersion],
            activeUrl = prefs[activeUrl],
            activeIv = prefs[activeIv],
            activeSealed = prefs[activeSealed],
            pendingMarker = prefs[pendingMarker],
            pendingVersion = prefs[pendingVersion],
            pendingUrl = prefs[pendingUrl],
            pendingIv = prefs[pendingIv],
            pendingSealed = prefs[pendingSealed],
        )
    }

    private suspend fun restore(snapshot: Snapshot) {
        data.edit { prefs ->
            clearActive(prefs)
            clearPending(prefs)
            snapshot.activeVersion?.let { prefs[activeVersion] = it }
            snapshot.activeUrl?.let { prefs[activeUrl] = it }
            snapshot.activeIv?.let { prefs[activeIv] = it }
            snapshot.activeSealed?.let { prefs[activeSealed] = it }
            snapshot.pendingMarker?.let { prefs[pendingMarker] = it }
            snapshot.pendingVersion?.let { prefs[pendingVersion] = it }
            snapshot.pendingUrl?.let { prefs[pendingUrl] = it }
            snapshot.pendingIv?.let { prefs[pendingIv] = it }
            snapshot.pendingSealed?.let { prefs[pendingSealed] = it }
        }
    }

    private fun parse(prefs: Preferences, pending: Boolean): Record? {
        val versionKey = if (pending) pendingVersion else activeVersion
        val urlKey = if (pending) pendingUrl else activeUrl
        val ivKey = if (pending) pendingIv else activeIv
        val sealedKey = if (pending) pendingSealed else activeSealed
        return try {
            val version = prefs[versionKey]
            val url = prefs[urlKey]
            val iv = prefs[ivKey]
            val sealed = prefs[sealedKey]
            when {
                version == null && url == null && iv == null && sealed == null -> null
                version != RECORD_VERSION || url.isNullOrEmpty() || iv == null || sealed == null ->
                    throw HubFailure(HubProblem.CREDENTIAL)
                else -> Record(version, url, iv, sealed)
            }
        } catch (error: ClassCastException) {
            throw HubFailure(HubProblem.CREDENTIAL)
        }
    }

    private fun hasPending(prefs: Preferences): Boolean =
        prefs.contains(pendingMarker) || hasAnyPending(prefs)

    private fun hasAnyPending(prefs: Preferences): Boolean =
        prefs.contains(pendingVersion) || prefs.contains(pendingUrl) ||
            prefs.contains(pendingIv) || prefs.contains(pendingSealed)

    private fun clearActive(prefs: MutablePreferences) {
        prefs.remove(activeVersion)
        prefs.remove(activeUrl)
        prefs.remove(activeIv)
        prefs.remove(activeSealed)
    }

    private fun clearPending(prefs: MutablePreferences) {
        prefs.remove(pendingMarker)
        prefs.remove(pendingVersion)
        prefs.remove(pendingUrl)
        prefs.remove(pendingIv)
        prefs.remove(pendingSealed)
    }

    private fun aad(version: Int, key: String, url: String): ByteArray {
        val out = ByteArrayOutputStream()
        out.write(AAD_PREFIX.toByteArray(Charsets.UTF_8))
        out.write(0)
        writeInt(out, version)
        writeBytes(out, key.toByteArray(Charsets.UTF_8))
        writeBytes(out, url.toByteArray(Charsets.UTF_8))
        return out.toByteArray()
    }

    private fun writeInt(out: ByteArrayOutputStream, value: Int) {
        out.write((value ushr 24) and 0xff)
        out.write((value ushr 16) and 0xff)
        out.write((value ushr 8) and 0xff)
        out.write(value and 0xff)
    }

    private fun writeBytes(out: ByteArrayOutputStream, bytes: ByteArray) {
        writeInt(out, bytes.size)
        out.write(bytes)
    }

    private fun validSecret(value: String): Boolean =
        value.isNotEmpty() && value.none { it.isWhitespace() || it.isISOControl() }
}
