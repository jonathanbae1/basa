package dev.basa.android.app

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.nio.ByteBuffer
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Seals small secrets with the device keystore. Callers pick a stable alias that names the application,
 * purpose and workspace; the binding is authenticated but not stored.
 */
object LocalSecrets {
    private const val VERSION: Byte = 1
    private const val IV_BYTES = 12
    private const val TAG_BITS = 128
    private const val PROVIDER = "AndroidKeyStore"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"

    suspend fun seal(alias: String, binding: String, value: String): String = withContext(Dispatchers.IO) {
        val key = existingKey(alias) ?: createKey(alias)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key)
        cipher.updateAAD(aad(VERSION.toInt(), alias, binding))
        val encrypted = cipher.doFinal(value.toByteArray(Charsets.UTF_8))
        val envelope = ByteBuffer.allocate(1 + cipher.iv.size + encrypted.size)
            .put(VERSION)
            .put(cipher.iv)
            .put(encrypted)
            .array()
        Base64.encodeToString(envelope, Base64.NO_WRAP)
    }

    suspend fun unseal(alias: String, binding: String, sealedValue: String): String = withContext(Dispatchers.IO) {
        val envelope = Base64.decode(sealedValue, Base64.NO_WRAP)
        if (envelope.size < 1 + IV_BYTES) throw IllegalStateException("Sealed secret is too short.")
        val version = envelope[0]
        if (version != VERSION) throw IllegalStateException("Unsupported sealed secret version.")
        val iv = envelope.copyOfRange(1, 1 + IV_BYTES)
        val ciphertext = envelope.copyOfRange(1 + IV_BYTES, envelope.size)
        val key = existingKey(alias) ?: throw IllegalStateException("The secret key is missing.")
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, iv))
        cipher.updateAAD(aad(version.toInt(), alias, binding))
        val plain = cipher.doFinal(ciphertext)
        plain.toString(Charsets.UTF_8)
    }

    suspend fun remove(alias: String): Unit = withContext(Dispatchers.IO) {
        val store = keyStore()
        if (store.containsAlias(alias)) store.deleteEntry(alias)
    }

    private fun keyStore(): KeyStore = KeyStore.getInstance(PROVIDER).apply { load(null) }

    private fun existingKey(alias: String): SecretKey? =
        keyStore().getKey(alias, null) as? SecretKey

    private fun createKey(alias: String): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER)
        val spec = KeyGenParameterSpec.Builder(
            alias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    private fun aad(version: Int, alias: String, binding: String): ByteArray {
        val aliasBytes = alias.toByteArray(Charsets.UTF_8)
        val bindingBytes = binding.toByteArray(Charsets.UTF_8)
        val buffer = ByteBuffer.allocate(1 + 4 + aliasBytes.size + 4 + bindingBytes.size)
        buffer.put(version.toByte())
        buffer.putInt(aliasBytes.size)
        buffer.put(aliasBytes)
        buffer.putInt(bindingBytes.size)
        buffer.put(bindingBytes)
        return buffer.array()
    }
}
