package top.aalay.mediahub

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import org.json.JSONObject
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

internal data class RemoteConfig(val origin: String, val device: String, val token: String, val name: String,
                                 val grantRef: String, val profile: Long, val boot: Boolean) {
    fun json() = JSONObject().put("origin", origin).put("device", device).put("token", token)
        .put("name", name).put("grantRef", grantRef).put("profile", profile).put("boot", boot)
    companion object {
        fun parse(value: JSONObject): RemoteConfig {
            val origin = requireNotNull(value.getString("origin").toHttpUrlOrNull())
            require(origin.isHttps && origin.username.isEmpty() && origin.password.isEmpty() &&
                origin.encodedPath == "/" && origin.query == null && origin.fragment == null)
            val device = value.getString("device")
            val token = value.getString("token")
            val name = value.getString("name")
            val ref = value.getString("grantRef")
            val profile = value.getLong("profile")
            require(RemoteProtocol.secret.matches(device) && RemoteProtocol.secret.matches(token) &&
                RemoteProtocol.label(name) && RemoteProtocol.identifier(ref) && profile > 0)
            return RemoteConfig(origin.toString().removeSuffix("/"), device, token, name, ref, profile, value.getBoolean("boot"))
        }
    }
}

/** Single writer in :remote. Main process only reads the secret-free status file. */
internal class RemoteStore(context: Context) {
    private val encrypted = AtomicFile(context.filesDir.resolve("remote-control-v1.enc"))
    private val public = AtomicFile(context.filesDir.resolve("remote-control-status-v1.json"))
    private fun key(): SecretKey {
        val alias = "media-hub-remote-control-v1"
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        }.generateKey()
    }
    private fun write(file: AtomicFile, bytes: ByteArray) {
        val stream = file.startWrite()
        try { stream.write(bytes); file.finishWrite(stream) }
        catch (error: Exception) { file.failWrite(stream); throw error }
    }
    fun load(): RemoteConfig? {
        if (!encrypted.baseFile.exists()) return null
        val data = encrypted.readFully()
        require(data.size in 29..8192)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, data.copyOfRange(0, 12)))
        return RemoteConfig.parse(JSONObject(String(cipher.doFinal(data.copyOfRange(12, data.size)), Charsets.UTF_8)))
    }
    fun save(config: RemoteConfig) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        require(cipher.iv.size == 12)
        write(encrypted, cipher.iv + cipher.doFinal(config.json().toString().toByteArray(Charsets.UTF_8)))
    }
    fun clear() { encrypted.delete(); check(!encrypted.baseFile.exists()) }
    fun publish(status: JSONObject) { write(public, status.toString().toByteArray(Charsets.UTF_8)) }
    companion object {
        fun status(context: Context): JSONObject = runCatching {
            val file = AtomicFile(context.filesDir.resolve("remote-control-status-v1.json"))
            val bytes = file.readFully()
            require(bytes.size <= 32_768)
            reconcileStatus(JSONObject(String(bytes, Charsets.UTF_8)), context.filesDir.resolve("remote-control-v1.enc").exists())
        }.getOrElse { JSONObject().put("enabled", false).put("connected", false) }

        /** Without a live service, a persisted connection or revocation attempt is not current. */
        internal fun reconcileStatus(value: JSONObject, credentialPresent: Boolean): JSONObject = value.apply {
            put("connected", false)
            put("revoking", false)
            // Recover from process death between erasing the secret and publishing status.
            if (!credentialPresent && optBoolean("enabled")) {
                val device = optString("deviceId")
                val pending = optJSONArray("pendingRevocations") ?: org.json.JSONArray()
                if (RemoteProtocol.secret.matches(device) && (0 until pending.length()).none { pending.optString(it) == device })
                    pending.put(device)
                put("pendingRevocations", pending)
                put("enabled", false); put("boot", false)
                put("error", "Disabled locally; confirm server revocation")
            }
        }
    }
}
