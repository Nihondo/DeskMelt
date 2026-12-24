package com.dmng.deskmelt.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.dm_android.PairingCodeVault

/**
 * Where the pairing codes live (A-04): AES-GCM with a key that never leaves the Android Keystore; only the encrypted
 * code is written to the app's private preferences (and backups are off in the manifest, so it does not reach another
 * device, where the key would be missing). The account is `host:port`.
 *
 * A code that cannot be read (the key was lost, the data was damaged) reads as absent: the server stays in the list
 * and the user types the code again.
 */
class KeystorePairingCodeVault(context: Context) : PairingCodeVault {
    private val preferences = context.applicationContext.getSharedPreferences("pairing_codes", Context.MODE_PRIVATE)

    override fun read(account: String): String? {
        val stored = preferences.getString(account, null) ?: return null
        return try {
            val (iv, encrypted) = stored.split(':', limit = 2).map { Base64.decode(it, Base64.NO_WRAP) }
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, iv))
            String(cipher.doFinal(encrypted), Charsets.UTF_8)
        } catch (_: Exception) {
            null
        }
    }

    override fun write(account: String, code: String) {
        try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, key())
            val encrypted = cipher.doFinal(code.toByteArray(Charsets.UTF_8))
            val stored = Base64.encodeToString(cipher.iv, Base64.NO_WRAP) + ":" + Base64.encodeToString(encrypted, Base64.NO_WRAP)
            preferences.edit().putString(account, stored).apply()
        } catch (_: Exception) {
            // Without the Keystore the code is not kept (never written in the clear).
            preferences.edit().remove(account).apply()
        }
    }

    override fun delete(account: String) {
        preferences.edit().remove(account).apply()
    }

    private fun key(): SecretKey {
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (keyStore.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val KEY_ALIAS = "deskmelt-pairing-codes"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
    }
}
