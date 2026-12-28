package dev.basa.android.sync

import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import java.io.File
import java.nio.file.Files
import java.security.SecureRandom
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiHubConfig

class HubCredentialTest {
    private class FakeSealer : CredentialSealer {
        private val key = SecretKeySpec(ByteArray(32) { 9 }, "AES")
        private val random = SecureRandom()
        var keyPresent = true
        var locked = false
        var badTag = false
        var deleted = false
        var opens = 0

        override fun seal(aad: ByteArray, plaintext: ByteArray): CredentialSealer.Sealed {
            if (locked) throw CredentialLocked()
            val iv = ByteArray(12).also { random.nextBytes(it) }
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, key, GCMParameterSpec(128, iv))
            cipher.updateAAD(aad)
            return CredentialSealer.Sealed(iv, cipher.doFinal(plaintext))
        }

        override fun open(aad: ByteArray, iv: ByteArray, ciphertext: ByteArray): ByteArray {
            opens++
            if (locked) throw CredentialLocked()
            if (!keyPresent) throw CredentialKeyMissing()
            if (badTag) throw CredentialBadData()
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv))
            cipher.updateAAD(aad)
            return try {
                cipher.doFinal(ciphertext)
            } catch (_: AEADBadTagException) {
                throw CredentialBadData()
            }
        }

        override fun delete() {
            deleted = true
            keyPresent = false
        }
    }

    private class Env(val dir: File = Files.createTempDirectory("basa-credential-test").toFile()) {
        private val job = Job()
        val scope = CoroutineScope(job + Dispatchers.IO)
        val data = PreferenceDataStoreFactory.create(
            scope = scope,
            produceFile = { File(dir, "test.preferences_pb") },
        )
        val sealer = FakeSealer()
        val credential = HubCredential(data, "state-1", allowTestLoopback = false, sealer = sealer)

        fun dispose() {
            scope.cancel()
            dir.deleteRecursively()
        }
    }

    private suspend fun failureOf(block: suspend () -> Unit): HubFailure {
        try {
            block()
        } catch (error: HubFailure) {
            return error
        }
        throw AssertionError("expected HubFailure")
    }

    @Test
    fun normalizesHttpsAndRejectsMalformedAddresses() {
        assertEquals("https://hub.example", normalizeHub("  https://hub.example/  ", false))
        assertEquals("https://hub.example:8443", normalizeHub("https://hub.example:8443///", false))
        assertEquals("https://Hub.Example/TeamNotes", normalizeHub("https://Hub.Example/TeamNotes/", false))
        assertEquals("https://[2001:db8::1]:8443/hub", normalizeHub("https://[2001:db8::1]:8443/hub", false))

        val bad = listOf(
            "",
            "https://",
            "HTTPS://hub.example",
            "http://hub.example",
            "https://user@hub.example",
            "https://user:pass@hub.example",
            "https://hub.example/?q=1",
            "https://hub.example/#frag",
            "https://hub.example\\path",
            "https://hub.example/a b",
            "https://hub.example/\u0000",
            "https://hu b.example",
            "https://hub.example:0",
            "https://hub.example:65536",
            "https://hub.example:abc",
            "https://hub.example:",
            "https://.hub.example",
            "https://hub--.example",
            "https://hub.example//double",
        )
        for (address in bad) {
            val rejected = runCatching { normalizeHub(address, false) }.isFailure
            assertTrue("expected reject: $address", rejected)
        }
    }

    @Test
    fun loopbackHttpNeedsTestAllowanceAndLiteralHostPort() {
        assertEquals(
            "http://127.0.0.1:7420",
            normalizeHub("http://127.0.0.1:7420/", allowTestLoopback = true),
        )
        for (address in listOf(
            "http://127.0.0.1:7420",
            "http://127.0.0.1:7420/hub",
            "http://127.0.0.1",
        )) {
            assertTrue(
                "expected reject outside test: $address",
                runCatching { normalizeHub(address, false) }.isFailure,
            )
        }
        for (address in listOf(
            "http://127.0.0.1",
            "http://localhost:7420",
            "http://127.0.0.1.evil:7420",
            "http://127.0.0.1:7420@evil.example",
            "http://[::1]:7420",
            "HTTP://127.0.0.1:7420",
        )) {
            assertTrue(
                "expected reject even in test: $address",
                runCatching { normalizeHub(address, true) }.isFailure,
            )
        }
    }

    @Test
    fun noRecordIsLocalOnly() = runBlocking {
        val env = Env()
        try {
            assertNull(env.credential.read(FfiHubConfig("https://hub.example", "android")))
            assertNull(env.credential.read(null))
        } finally {
            env.dispose()
        }
    }

    @Test
    fun replaceEncryptsAndBindsExactUrlWithoutPlaintext() = runBlocking {
        val env = Env()
        try {
            val config = FfiHubConfig("https://hub.example/notes", "android")
            val token = "device-secret-token-123"
            var configured = false
            env.credential.replace(config, token) { configured = true }
            assertTrue(configured)
            assertEquals(token, env.credential.read(config))
            val prefs = env.data.data.first()
            val serialized = prefs.asMap().values.joinToString("|") { value ->
                when (value) {
                    is ByteArray -> value.joinToString(",")
                    else -> value.toString()
                }
            }
            assertFalse(serialized.contains(token))
            val rawFile = File(env.dir, "test.preferences_pb").readBytes()
            assertFalse(String(rawFile, Charsets.ISO_8859_1).contains(token))
            assertNotNull(prefs[stringPreferencesKey("credential.state-1.url")])
            assertEquals(
                12,
                prefs[androidx.datastore.preferences.core.byteArrayPreferencesKey("credential.state-1.iv")]?.size ?: 0,
            )
        } finally {
            env.dispose()
        }
    }

    @Test
    fun changedPathOnSameHostNeverGetsToken() = runBlocking {
        val env = Env()
        try {
            val original = FfiHubConfig("https://hub.example/a", "android")
            val other = FfiHubConfig("https://hub.example/b", "android")
            env.credential.replace(original, "secret-a") {}
            val opensBefore = env.sealer.opens
            val failure = failureOf { env.credential.read(other) }
            assertEquals(HubProblem.CREDENTIAL, failure.problem)
            assertEquals(opensBefore, env.sealer.opens)

            val busy = failureOf { env.credential.read(FfiHubConfig("https://other.example/a", "android")) }
            assertEquals(HubProblem.CREDENTIAL, busy.problem)
            assertEquals(opensBefore, env.sealer.opens)

            val missingConfig = failureOf { env.credential.read(null) }
            assertEquals(HubProblem.CREDENTIAL, missingConfig.problem)
            assertEquals(opensBefore, env.sealer.opens)

            env.credential.replace(other, "secret-b") {}
            assertEquals("secret-b", env.credential.read(other))
            val old = failureOf { env.credential.read(original) }
            assertEquals(HubProblem.CREDENTIAL, old.problem)
        } finally {
            env.dispose()
        }
    }

    @Test
    fun sameUrlRotationReplacesToken() = runBlocking {
        val env = Env()
        try {
            val config = FfiHubConfig("https://hub.example", "android")
            env.credential.replace(config, "first") {}
            env.credential.replace(config, "second") {}
            assertEquals("second", env.credential.read(config))
        } finally {
            env.dispose()
        }
    }

    @Test
    fun pendingBlocksUseAndAmbiguousFailureStaysBlocked() = runBlocking {
        val env = Env()
        try {
            val a = FfiHubConfig("https://hub.example/a", "android")
            val b = FfiHubConfig("https://hub.example/b", "android")
            env.credential.replace(a, "token-a") {}

            val during = try {
                env.credential.replace(b, "token-b") {
                    val blocked = failureOf { env.credential.read(a) }
                    assertEquals(HubProblem.CREDENTIAL, blocked.problem)
                    val blockedNew = failureOf { env.credential.read(b) }
                    assertEquals(HubProblem.CREDENTIAL, blockedNew.problem)
                    throw IllegalStateException("ambiguous configure")
                }
                null
            } catch (error: Throwable) {
                error
            }
            assertEquals(HubProblem.CREDENTIAL, failureOf { env.credential.read(a) }.problem)
            assertEquals("ambiguous configure", during?.message)

            // Explicit reconnect replaces the blocked pending record.
            env.credential.replace(b, "token-b2") {}
            assertEquals("token-b2", env.credential.read(b))
            assertEquals(HubProblem.CREDENTIAL, failureOf { env.credential.read(a) }.problem)
        } finally {
            env.dispose()
        }
    }

    @Test
    fun unchangedConfigureFailureRestoresOldRecord() = runBlocking {
        val env = Env()
        try {
            val a = FfiHubConfig("https://hub.example/a", "android")
            val b = FfiHubConfig("https://hub.example/b", "android")
            env.credential.replace(a, "token-a") {}
            val original = RuntimeException("configure rejected")
            val thrown = try {
                env.credential.replace(b, "token-b") { throw ConfigureUnchanged(original) }
                null
            } catch (error: Throwable) {
                error
            }
            assertTrue(thrown === original)
            assertEquals("token-a", env.credential.read(a))
            assertEquals(HubProblem.CREDENTIAL, failureOf { env.credential.read(b) }.problem)
        } finally {
            env.dispose()
        }
    }

    @Test
    fun cancellationLeavesPendingBlocked() = runBlocking {
        val env = Env()
        try {
            val a = FfiHubConfig("https://hub.example/a", "android")
            val b = FfiHubConfig("https://hub.example/b", "android")
            env.credential.replace(a, "token-a") {}
            val thrown = try {
                env.credential.replace(b, "token-b") { throw CancellationException("cancelled") }
                null
            } catch (error: Throwable) {
                error
            }
            assertTrue(thrown is CancellationException)
            assertEquals(HubProblem.CREDENTIAL, failureOf { env.credential.read(a) }.problem)
        } finally {
            env.dispose()
        }
    }

    @Test
    fun unreadableRecordsAndKeyStatesStopUse() = runBlocking {
        val env = Env()
        try {
            val config = FfiHubConfig("https://hub.example", "android")
            env.credential.replace(config, "secret") {}

            env.sealer.badTag = true
            assertEquals(HubProblem.CREDENTIAL, failureOf { env.credential.read(config) }.problem)
            env.sealer.badTag = false

            env.sealer.keyPresent = false
            assertEquals(HubProblem.CREDENTIAL, failureOf { env.credential.read(config) }.problem)
            env.sealer.keyPresent = true

            env.sealer.locked = true
            assertEquals(HubProblem.UNLOCK, failureOf { env.credential.read(config) }.problem)
            env.sealer.locked = false

            env.data.edit {
                it[intPreferencesKey("credential.state-1.version")] = 2
            }
            assertEquals(HubProblem.CREDENTIAL, failureOf { env.credential.read(config) }.problem)

            env.data.edit {
                it.remove(intPreferencesKey("credential.state-1.version"))
            }
            assertEquals(HubProblem.CREDENTIAL, failureOf { env.credential.read(config) }.problem)
        } finally {
            env.dispose()
        }
    }

    @Test
    fun removeDeletesCorruptAndPendingCredentialsAndKey() = runBlocking {
        val env = Env()
        try {
            val config = FfiHubConfig("https://hub.example", "android")
            env.credential.replace(config, "secret") {}
            env.sealer.keyPresent = false
            env.sealer.badTag = true
            env.credential.remove()
            assertTrue(env.sealer.deleted)
            assertNull(env.credential.read(config))
            val prefs = env.data.data.first()
            assertTrue(prefs.asMap().keys.none { it.name.startsWith("credential.state-1") })
        } finally {
            env.dispose()
        }
    }

    @Test
    fun replaceRefusesInvalidTokenAndUnnormalizedAddress() = runBlocking {
        val env = Env()
        try {
            val config = FfiHubConfig("https://hub.example", "android")
            assertEquals(HubProblem.CREDENTIAL, failureOf {
                env.credential.replace(config, " ") {}
            }.problem)
            assertEquals(HubProblem.CREDENTIAL, failureOf {
                env.credential.replace(config, "a b") {}
            }.problem)
            assertEquals(HubProblem.CREDENTIAL, failureOf {
                env.credential.replace(config, "a\nb") {}
            }.problem)
            assertEquals(HubProblem.ADDRESS, failureOf {
                env.credential.replace(FfiHubConfig("https://hub.example/", "android"), "token") {}
            }.problem)
            assertEquals(HubProblem.ADDRESS, failureOf {
                env.credential.replace(FfiHubConfig("http://127.0.0.1:7420", "android"), "token") {}
            }.problem)
        } finally {
            env.dispose()
        }
    }
}
