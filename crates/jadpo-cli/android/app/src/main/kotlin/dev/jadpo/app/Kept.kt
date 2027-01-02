package dev.jadpo.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONObject
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * What is kept on this phone, in the app's own folder, which no other app
 * reads and no backup takes. What signs someone in is locked as well, by a
 * key the phone never lets out.
 */
class Kept(context: Context) : Keeps {
    private val held = context.getSharedPreferences("kept", Context.MODE_PRIVATE)

    @Volatile
    private var known: String? = null

    @Volatile
    private var isKnown = false

    override var token: String?
        @Synchronized get() {
            if (!isKnown) {
                known = held.getString(TOKEN, null)?.let { runCatching { unlocked(it) }.getOrNull() }
                isKnown = true
            }
            return known
        }
        @Synchronized set(token) {
            known = token
            isKnown = true
            val locked = token?.let { runCatching { locked(it) }.getOrNull() }
            held.edit().putString(TOKEN, locked).apply()
        }

    /** It may hold what someone typed, so it is locked as their token is. */
    override var waiting: String?
        get() = secret(WAITING)
        set(all) = keep(WAITING, all)

    override var signingIn: String?
        get() = secret(SIGNING_IN)
        set(all) = keep(SIGNING_IN, all)

    private fun secret(name: String) = held.getString(name, null)?.let { runCatching { unlocked(it) }.getOrNull() }

    private fun keep(name: String, text: String?) =
        held.edit().putString(name, text?.let { runCatching { locked(it) }.getOrNull() }).apply()

    @Volatile
    override var cookies: Map<String, Pair<String, Long>> = read()
        set(all) {
            field = all
            val out = JSONObject()
            for ((name, cookie) in all) {
                out.put(name, JSONObject().put("value", cookie.first).put("until", cookie.second))
            }
            held.edit().putString(COOKIES, out.toString()).apply()
        }

    private fun read(): Map<String, Pair<String, Long>> = runCatching {
        val all = JSONObject(held.getString(COOKIES, null) ?: "{}")
        all.keys().asSequence().associateWith { name ->
            val one = all.getJSONObject(name)
            one.getString("value") to one.getLong("until")
        }
    }.getOrDefault(emptyMap())

    private fun key(): SecretKey {
        val store = KeyStore.getInstance(STORE).apply { load(null) }
        (store.getKey(KEY, null) as? SecretKey)?.let { return it }
        val made = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE)
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        made.init(
            KeyGenParameterSpec.Builder(KEY, purposes)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return made.generateKey()
    }

    private fun locked(text: String): String {
        val cipher = Cipher.getInstance(CIPHER).apply { init(Cipher.ENCRYPT_MODE, key()) }
        return Base64.encodeToString(cipher.iv + cipher.doFinal(text.toByteArray()), Base64.NO_WRAP)
    }

    private fun unlocked(text: String): String {
        val all = Base64.decode(text, Base64.NO_WRAP)
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, all, 0, IV))
        return String(cipher.doFinal(all, IV, all.size - IV))
    }

    private companion object {
        const val STORE = "AndroidKeyStore"
        const val KEY = "token"
        const val TOKEN = "token"
        const val WAITING = "waiting"
        const val SIGNING_IN = "signing_in"
        const val COOKIES = "cookies"
        const val CIPHER = "AES/GCM/NoPadding"
        const val IV = 12
    }
}
