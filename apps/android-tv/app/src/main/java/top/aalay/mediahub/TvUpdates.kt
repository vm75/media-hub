package top.aalay.mediahub

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import androidx.core.content.pm.PackageInfoCompat
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.ResponseBody
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

private fun newerRelease(candidate: String, installed: String): Boolean {
    fun parts(version: String): List<Int> {
        require(version.matches(Regex("""(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}""")))
        return version.split('.').map(String::toInt)
    }
    val next = parts(candidate)
    val current = parts(installed)
    for (i in next.indices) if (next[i] != current[i]) return next[i] > current[i]
    return false
}

internal data class Release(val version: String, val url: String, val size: Long, val sha256: String)

private val ABI_NAME = Regex("[a-z0-9][a-z0-9_-]*")

internal fun parseRelease(metadata: String, installed: String, supportedAbis: List<String>): Release? {
    val release = JSONObject(metadata)
    require(!release.getBoolean("draft") && !release.getBoolean("prerelease"))
    val tag = release.getString("tag_name")
    require(tag.startsWith("v"))
    val version = tag.substring(1)
    if (!newerRelease(version, installed)) return null
    val assetsJson = release.getJSONArray("assets")
    val assets = (0 until assetsJson.length()).map { assetsJson.getJSONObject(it) }
    val candidates = supportedAbis.asSequence()
        .map(String::trim)
        .filter { ABI_NAME.matches(it) }
        .distinct()
        .map { "media-hub-$tag-$it.apk" }
        .plus("media-hub-$tag.apk")
    val name = requireNotNull(candidates.firstOrNull { candidate ->
        assets.any { it.getString("name") == candidate }
    })
    val apk = requireNotNull(assets.singleOrNull { it.getString("name") == name })
    val digest = apk.getString("digest")
    require(digest.matches(Regex("sha256:[0-9a-f]{64}")))
    val size = apk.getLong("size")
    require(size in 1..200_000_000L)
    return Release(version, "https://github.com/vm75/media-hub/releases/download/$tag/$name", size, digest.substringAfter(':'))
}

internal fun verifyDownload(update: Release, input: java.io.InputStream, output: java.io.OutputStream) {
    val hash = MessageDigest.getInstance("SHA-256")
    output.use { out ->
        val buffer = ByteArray(65536)
        var total = 0L
        while (true) {
            val n = input.read(buffer)
            if (n == -1) break
            total += n
            require(total <= update.size)
            hash.update(buffer, 0, n)
            out.write(buffer, 0, n)
        }
        require(total == update.size)
    }
    require(hash.digest().joinToString("") { "%02x".format(it) } == update.sha256)
}

@Suppress("DEPRECATION") // GET_SIGNATURES also works on Android 8.
internal class TvUpdates(private val activity: Activity) {
    private val client by lazy {
        OkHttpClient.Builder().followSslRedirects(false).callTimeout(2, TimeUnit.MINUTES).build()
    }
    private val installed by lazy {
        activity.packageManager.getPackageInfo(activity.packageName, PackageManager.GET_SIGNATURES)
    }
    private var dialog: AlertDialog? = null
    private var active: Call? = null
    private var pending: File? = null

    private fun prompt(message: String, action: String? = null, run: () -> Unit = {}) {
        dialog?.dismiss()
        val builder = AlertDialog.Builder(activity).setTitle("Media Hub " + installed.versionName)
            .setMessage(message).setNegativeButton(if (action == null) "Close" else "Cancel", null)
        if (action != null) builder.setPositiveButton(action) { _, _ -> run() }
        dialog = builder.show()
    }

    private fun <T> fetch(url: String, message: String, read: (ResponseBody) -> T, ready: (T) -> Unit) {
        val call = client.newCall(Request.Builder().url(url).header("User-Agent", "Media-Hub-Android").build())
        active = call
        prompt(message)
        val progress = dialog!!
        fun cancel() { active = null; call.cancel() }
        progress.setOnCancelListener { cancel() }
        progress.getButton(AlertDialog.BUTTON_NEGATIVE).setOnClickListener { cancel(); progress.dismiss() }
        thread(name = "github-update") {
            val result = runCatching {
                call.execute().use { response ->
                    if (!response.isSuccessful) throw IOException("HTTP " + response.code)
                    read(response.body ?: throw IOException())
                }
            }
            activity.runOnUiThread {
                if (active !== call || activity.isFinishing || activity.isDestroyed) return@runOnUiThread
                active = null
                progress.dismiss()
                result.fold(ready) { error ->
                    val reason = when (error) {
                        is SecurityException -> "The APK does not match the installed app or signing key. Debug builds cannot install release updates."
                        is IOException -> "Download failed. Check network access, GitHub availability and free storage."
                        else -> "The GitHub release or its checksum could not be verified."
                    }
                    prompt(reason, "Retry", ::check)
                }
            }
        }
    }

    fun check() {
        if (active != null) return
        fetch("https://api.github.com/repos/vm75/media-hub/releases/latest", "Checking GitHub for updates…", { body ->
            parseRelease(body.string(), installed.versionName!!, Build.SUPPORTED_ABIS.toList())
        }) { update ->
            if (update == null) prompt("Media Hub is up to date.")
            else prompt("Version ${update.version} is available on GitHub. Download this update?", "Download") {
                download(update)
            }
        }
    }

    private fun download(update: Release) {
        fetch(update.url, "Downloading and verifying Media Hub ${update.version}…", { body ->
            val dir = File(activity.cacheDir, "updates")
            dir.mkdirs()
            dir.listFiles()?.forEach { it.delete() }
            val file = File.createTempFile("release-", ".apk", dir)
            try {
                verifyDownload(update, body.byteStream(), file.outputStream())
                val apk = activity.packageManager.getPackageArchiveInfo(file.path, PackageManager.GET_SIGNATURES)
                if (apk == null || apk.packageName != activity.packageName || apk.versionName != update.version ||
                    PackageInfoCompat.getLongVersionCode(apk) <= PackageInfoCompat.getLongVersionCode(installed) ||
                    apk.signatures.isNullOrEmpty() || !apk.signatures.contentEquals(installed.signatures)) {
                    throw SecurityException()
                }
                file
            } catch (error: Exception) {
                file.delete()
                throw error
            }
        }) { file ->
            if (activity.packageManager.canRequestPackageInstalls()) {
                prompt("Media Hub ${update.version} is verified and ready to install.", "Install") { install(file) }
            } else prompt("Allow Media Hub to install apps from this source, then return to confirm the update.", "Open settings") {
                pending = file
                launch(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + activity.packageName)))
            }
        }
    }

    fun resume() {
        val file = pending ?: return
        pending = null
        if (!activity.packageManager.canRequestPackageInstalls()) {
            prompt("Installation permission was not granted. Run Check for app updates to try again.")
            return
        }
        install(file)
    }

    private fun install(file: File) {
        if (!file.isFile) {
            prompt("The cached update was removed. Download it again.", "Retry", ::check)
            return
        }
        val uri = FileProvider.getUriForFile(activity, activity.packageName + ".updates", file)
        launch(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
    }

    private fun launch(intent: Intent) {
        try {
            activity.startActivity(intent)
        } catch (_: android.content.ActivityNotFoundException) {
            pending = null
            prompt("This TV has no compatible installer or app installation settings.")
        } catch (_: SecurityException) {
            pending = null
            prompt("This TV does not allow app installation from Media Hub.")
        }
    }

    fun close() {
        active?.cancel()
        active = null
        dialog?.dismiss()
    }
}
