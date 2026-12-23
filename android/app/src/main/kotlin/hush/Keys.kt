package hush

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.hush_android.Keychain

/**
 * Keeps the session and the key of the cache. What is on disk is encrypted with a key that never leaves
 * Android's keystore, so a copy of the app's files is worth nothing on another phone.
 */
class Keys(context: Context) : Keychain {
    private val kept = context.getSharedPreferences("keys", Context.MODE_PRIVATE)

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(NAME, null) as? SecretKey)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(spec)
            generateKey()
        }
    }

    override fun get(name: String): String? = runCatching {
        val sealed = Base64.decode(kept.getString(name, null) ?: return null, Base64.NO_WRAP)
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, NONCE))
        // So that one entry can't be put in the place of another.
        cipher.updateAAD(name.toByteArray())
        String(cipher.doFinal(sealed, NONCE, sealed.size - NONCE))
    }.getOrNull()

    override fun set(name: String, value: String): Boolean = runCatching {
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.updateAAD(name.toByteArray())
        val sealed = cipher.iv + cipher.doFinal(value.toByteArray())
        kept.edit(commit = true) { putString(name, Base64.encodeToString(sealed, Base64.NO_WRAP)) }
        true
    }.getOrDefault(false)

    override fun remove(name: String) = kept.edit(commit = true) { remove(name) }

    private companion object {
        const val NAME = "hush"
        const val CIPHER = "AES/GCM/NoPadding"
        const val NONCE = 12
    }
}
