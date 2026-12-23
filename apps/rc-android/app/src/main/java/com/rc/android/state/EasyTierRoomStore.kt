package com.rc.android.state

import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import com.rc.android.model.EasyTierRoom
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val ALIAS = "rc_easytier_room_v1"
private const val PROVIDER = "AndroidKeyStore"
private const val ENCRYPTED = "et_room_enc"
private const val LEGACY = "et_room"
private const val ENABLED = "et_enabled"
private const val IV_BYTES = 12

private fun roomKey(create: Boolean): SecretKey {
    val store = KeyStore.getInstance(PROVIDER).apply { load(null) }
    (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
    check(create) { "EasyTier room key unavailable" }
    val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build()
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER).run {
        init(spec)
        generateKey()
    }
}

internal class EasyTierRoomStore(
    private val prefs: SharedPreferences,
    private val key: (Boolean) -> SecretKey = ::roomKey,
) {
    private fun encrypt(code: String): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key(true))
        check(cipher.iv.size == IV_BYTES)
        return Base64.getEncoder().encodeToString(cipher.iv + cipher.doFinal(code.toByteArray(Charsets.US_ASCII)))
    }

    private fun decrypt(value: String): String {
        val bytes = Base64.getDecoder().decode(value)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(false), GCMParameterSpec(128, bytes, 0, IV_BYTES))
        return String(cipher.doFinal(bytes, IV_BYTES, bytes.size - IV_BYTES), Charsets.US_ASCII)
    }

    @Synchronized
    fun load(decode: (String) -> EasyTierRoom?): Pair<String, EasyTierRoom>? {
        val encrypted = prefs.getString(ENCRYPTED, null)
        val code = if (encrypted != null) decrypt(encrypted) else prefs.getString(LEGACY, null) ?: return null
        val room = checkNotNull(decode(code)) { "Invalid EasyTier room code" }
        if (encrypted == null) {
            val sealed = encrypt(code)
            check(decrypt(sealed) == code)
            check(prefs.edit().putString(ENCRYPTED, sealed).remove(LEGACY).commit())
        } else if (prefs.contains(LEGACY)) {
            check(prefs.edit().remove(LEGACY).commit())
        }
        return code to room
    }

    /** The caller has validated non-null codes with the native room decoder. */
    @Synchronized
    fun save(code: String?, enabled: Boolean) {
        val edit = prefs.edit().putBoolean(ENABLED, enabled)
        if (code != null) edit.putString(ENCRYPTED, encrypt(code)).remove(LEGACY)
        check(edit.commit())
    }

    @Synchronized
    fun clear() {
        check(prefs.edit().remove(ENCRYPTED).remove(LEGACY).remove(ENABLED).commit())
    }
}
