package top.aalay.mediahub

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.content.ServiceConnection
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.Process
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.webkit.JavaScriptReplyProxy
import org.json.JSONObject

private const val TAG = "MediaHubRemoteHost"

/**
 * Main-process bridge from the private service to the authenticated bundled UI.
 * An exported activity Intent carries only an opaque claim hint, never authority.
 */
internal class RemoteHost(private val activity: Activity) {
    private val main = Handler(Looper.getMainLooper())
    private var service: Messenger? = null
    private var bound = false
    private var resumed = false
    private var closed = false
    private var launchId: String? = null
    private var binding: Binding? = null
    private var ui: JavaScriptReplyProxy? = null
    private var publicStatus = JSONObject().put("enabled", false)
    private var enrolling = false
    private var disabling: String? = null
    private var queuedEnrollment: Enrollment? = null
    private val requests = mutableMapOf<String, (JSONObject?, String?) -> Unit>()
    @Volatile private var approval: Approval? = null
    private data class Binding(val grant: String, val profile: Long)
    private data class Approval(val id: String, val expires: Long)
    private data class Enrollment(val id: String, val config: RemoteConfig, val failure: () -> Unit)

    private val reply = Messenger(Handler(Looper.getMainLooper()) { msg ->
        if (msg.sendingUid != Process.myUid() || closed) return@Handler true
        try {
            when (msg.what) {
                RemoteIpc.STATUS -> update(JSONObject(requireNotNull(msg.data.getString("status"))))
                RemoteIpc.RESPONSE -> {
                    val status = JSONObject(requireNotNull(msg.data.getString("status")))
                    update(status)
                    val id = msg.data.getString("requestId")
                    id?.let { requests.remove(it)?.invoke(status.takeIf { msg.data.getBoolean("ok") }, msg.data.getString("reason")) }
                    if (!status.optBoolean("enabled") && !enrolling) unbind()
                }
                RemoteIpc.DELIVER -> {
                    val id = msg.data.getString("id").orEmpty()
                    val deadline = msg.data.getLong("expires")
                    val action = msg.data.getString("action").orEmpty()
                    val explicitPlayLaunch = action == "play" && launchId == id
                    val current = binding
                    val validRequest = RemoteProtocol.secret.matches(id)
                    val deadlineValid = deadline > SystemClock.elapsedRealtime()
                    val grantMatches = current != null && current.grant == msg.data.getString("grantRef")
                    val profileMatches = current != null && current.profile == msg.data.getLong("profile")
                    val webViewReady = ui != null
                    if (disabling != null || (!resumed && !explicitPlayLaunch) || current == null || !validRequest || !deadlineValid ||
                        !grantMatches || !profileMatches || !webViewReady) {
                        Log.w(TAG, "Remote host readiness rejected: disabling=${disabling != null}, resumed=$resumed, launchHint=$explicitPlayLaunch, binding=${current != null}, request=$validRequest, deadline=$deadlineValid, grant=$grantMatches, profile=$profileMatches, webView=$webViewReady")
                        sendResult(id, "failed", "profile_changed"); return@Handler true
                    }
                    val payload = JSONObject(requireNotNull(msg.data.getString("payload")))
                    if (action !in RemoteProtocol.actions) { sendResult(id, "failed", "playback_error"); return@Handler true }
                    approval = Approval(id, deadline)
                    launchId = null
                    val sent = postUi(JSONObject().put("remoteCommand", JSONObject().put("requestId", id)
                        .put("action", action).put("payload", payload).put("epoch", msg.data.getString("epoch").orEmpty())
                        .put("remainingMs", (deadline - SystemClock.elapsedRealtime()).coerceAtLeast(0))))
                    Log.i(TAG, if (sent) "Remote command posted to WebView" else "Remote command could not be posted to WebView")
                    if (!sent) { approval = null; sendResult(id, "failed", "no_active_player") }
                }
                RemoteIpc.CANCEL -> {
                    val id = msg.data.getString("id").orEmpty()
                    if (approval?.id == id) approval = null
                    postUi(JSONObject().put("remoteCancel", id))
                }
            }
        } catch (_: Exception) { }
        true
    })

    private val connection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, binder: IBinder) {
            if (closed) return
            service = Messenger(binder)
            val enrollment = queuedEnrollment
            if (enrollment != null) {
                queuedEnrollment = null
                if (!send(RemoteIpc.ENROLL, Bundle().apply {
                    putString("requestId", enrollment.id)
                    putString("config", enrollment.config.json().toString())
                })) fail(enrollment.id, "Listener unavailable")
            } else hello()
        }
        override fun onServiceDisconnected(name: ComponentName) { disconnected(); unbind() }
        override fun onBindingDied(name: ComponentName) { disconnected(); unbind() }
        override fun onNullBinding(name: ComponentName) { disconnected(); unbind() }
    }
    private fun disconnected() {
        service = null
        val old = approval; approval = null
        if (old != null) postUi(JSONObject().put("remoteCancel", old.id))
        update(RemoteStore.status(activity))
        val pending = requests.keys.filter { it != disabling }
        pending.forEach { fail(it, "Remote listener disconnected") }
    }
    private fun bind(create: Boolean): Boolean {
        if (bound) return true
        return try {
            bound = activity.bindService(Intent(activity, RemoteService::class.java), connection,
                if (create) ContextFlags.AUTO_CREATE else 0)
            bound
        } catch (_: Exception) { false }
    }
    private object ContextFlags { const val AUTO_CREATE = android.content.Context.BIND_AUTO_CREATE }
    private fun unbind() {
        if (bound) runCatching { activity.unbindService(connection) }
        bound = false; service = null
    }
    private fun send(what: Int, data: Bundle = Bundle()): Boolean = try {
        val target = service
        if (target == null) false else {
            target.send(Message.obtain(null, what).apply { replyTo = reply; this.data = data }); true
        }
    } catch (_: Exception) { false }
    private fun post(channel: JavaScriptReplyProxy, payload: JSONObject): Boolean = try {
        channel.postMessage(payload.toString()); true
    } catch (_: Exception) { false }
    private fun postUi(payload: JSONObject) = ui?.let { post(it, payload) } == true
    private fun respond(channel: JavaScriptReplyProxy, id: String, value: JSONObject? = JSONObject(), error: String? = null) {
        post(channel, JSONObject().put("requestId", id).apply {
            if (error != null) put("error", error) else put("value", value ?: JSONObject())
        })
    }
    private fun status(): JSONObject {
        val value = if (service == null) RemoteStore.status(activity) else JSONObject(publicStatus.toString())
        return value.put("backgroundLaunch", Build.VERSION.SDK_INT < 29 || Settings.canDrawOverlays(activity))
    }
    private fun update(value: JSONObject) {
        publicStatus = value
        postUi(JSONObject().put("remoteStatus", status()))
        if (!value.optBoolean("enabled") && !enrolling && disabling == null) unbind()
    }
    private fun hello() {
        if (disabling != null) return
        val c = binding
        send(RemoteIpc.HELLO, Bundle().apply {
            putString("grantRef", c?.grant); putLong("profile", c?.profile ?: 0)
            putBoolean("ready", c != null && ui != null); putBoolean("resumed", resumed)
            putString("launchId", launchId)
        })
    }

    fun launchHint(value: String?) {
        launchId = value?.takeIf(RemoteProtocol.secret::matches)
        if (resumed) hello()
    }
    fun hasLaunchHint() = launchId != null
    fun resume() {
        resumed = true
        Log.i(TAG, "Activity host resumed")
        val saved = RemoteStore.status(activity)
        if (saved.optBoolean("enabled") && !bound && disabling == null) {
            // bindService without AUTO_CREATE can retain a dead binding. An
            // explicitly opted-in listener can be restored from the visible app.
            runCatching {
                activity.startForegroundService(Intent(activity, RemoteService::class.java))
                bind(true)
            }
        }
        hello(); postUi(JSONObject().put("remoteStatus", status()))
    }
    fun pause() { resumed = false; Log.i(TAG, "Activity host paused"); hello() }
    fun resetUi() {
        approval = null
        send(RemoteIpc.GONE)
        ui = null; binding = null
    }
    fun close() {
        if (closed) return
        resetUi(); closed = true
        val pending = requests.values.toList(); requests.clear()
        pending.forEach { it(null, "Host closed") }
        queuedEnrollment = null
        unbind(); main.removeCallbacksAndMessages(null)
    }

    fun ready(command: JSONObject, channel: JavaScriptReplyProxy) {
        val id = command.getString("requestId")
        val ref = command.getString("grantId")
        val profile = command.getLong("profileId")
        require(RemoteProtocol.identifier(ref) && profile > 0)
        val old = binding
        if (old != null && old != Binding(ref, profile)) send(RemoteIpc.SUSPEND)
        binding = Binding(ref, profile); ui = channel
        Log.i(TAG, "UI readiness registered; activityResumed=$resumed")
        if (RemoteStore.status(activity).optBoolean("enabled") && !bound && resumed) resume()
        hello()
        respond(channel, id, status())
    }
    fun beginEnrollment(command: JSONObject): Boolean {
        val c = binding
        if (closed || !resumed || enrolling || disabling != null || status().optBoolean("enabled") || status().optBoolean("revoking") ||
            c == null || c.grant != command.optString("grantId") || c.profile != command.optLong("profileId")) return false
        enrolling = true
        return true
    }
    fun enrollmentFailed(channel: JavaScriptReplyProxy, id: String, reason: String) {
        enrolling = false; respond(channel, id, error = reason)
    }
    fun enable(config: RemoteConfig, channel: JavaScriptReplyProxy, id: String, failure: () -> Unit) {
        val c = binding
        if (closed || !resumed || c == null || c.grant != config.grantRef || c.profile != config.profile) {
            enrolling = false; failure(); respond(channel, id, error = "Open the same connection settings and retry"); return
        }
        requests[id] = { value, reason ->
            enrolling = false
            if (value == null) { failure(); respond(channel, id, error = reason ?: "Enrollment failed") }
            else { hello(); respond(channel, id, value) }
        }
        val enrollment = Enrollment(id, config, failure)
        try {
            activity.startForegroundService(Intent(activity, RemoteService::class.java).setAction("prepare"))
            if (service != null) {
                if (!send(RemoteIpc.ENROLL, Bundle().apply { putString("requestId", id); putString("config", config.json().toString()) }))
                    fail(id, "Listener unavailable")
            } else {
                queuedEnrollment = enrollment
                if (!bind(true)) fail(id, "Foreground listener could not bind")
            }
        } catch (_: Exception) { fail(id, "Foreground listener could not start") }
        main.postDelayed({ if (requests.containsKey(id)) fail(id, "Enrollment timed out") }, 20_000)
    }
    private fun fail(id: String, reason: String) {
        if (queuedEnrollment?.id == id) queuedEnrollment = null
        requests.remove(id)?.invoke(null, reason)
    }

    fun approved(id: String): Boolean {
        val a = approval
        return a?.id == id && a.expires > SystemClock.elapsedRealtime()
    }

    fun removedGrant(ref: String) {
        if (status().optString("grantRef") != ref) return
        val old = approval; approval = null
        if (old != null) postUi(JSONObject().put("remoteCancel", old.id))
        if (disabling == null) runCatching {
            activity.startForegroundService(Intent(activity, RemoteService::class.java).setAction("disable"))
        }
    }

    fun receive(command: JSONObject, channel: JavaScriptReplyProxy) {
        val id = command.getString("requestId")
        when (command.getString("type")) {
            "remoteStatus" -> respond(channel, id, status())
            "remoteSuspend" -> { approval = null; send(RemoteIpc.SUSPEND); binding = null; respond(channel, id) }
            "remoteUnready" -> { if (binding == Binding(command.optString("grantId"), command.optLong("profileId"))) resetUi(); respond(channel, id) }
            "remoteState" -> {
                if (binding != null && resumed) send(RemoteIpc.STATE, Bundle().apply {
                    putString("state", command.getJSONObject("state").toString())
                })
                // State reports are fire-and-forget; never accumulate bridge promises.
            }
            "remoteResult" -> {
                val request = command.getString("commandId")
                if (approval?.id == request) {
                    val result = command.getString("status")
                    val reason = command.optString("reason", "playback_error")
                    if (result in setOf("succeeded", "failed", "unknown") && reason.length <= 40)
                        Log.i(TAG, "UI reported remote result: $result ($reason)")
                    sendResult(request, result, reason)
                    approval = null
                }
            }
            "remoteTrace" -> {
                val stage = command.optString("stage")
                if (stage in setOf("command_received", "play_route_requested", "playback_error", "playback_progress", "command_timeout"))
                    Log.i(TAG, "UI trace: $stage")
            }
            "remoteCleanup" -> send(RemoteIpc.CLEANUP, Bundle().apply { putString("id", command.getString("commandId")) })
            "remotePermission" -> {
                if (!resumed) { respond(channel, id, error = "Open settings first"); return }
                try {
                    activity.startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:" + activity.packageName)))
                    respond(channel, id)
                } catch (_: Exception) { respond(channel, id, error = "Background launch permission settings unavailable") }
            }
            "remoteDisable" -> {
                if (!resumed || enrolling || disabling != null) { respond(channel, id, error = "Remote operation in progress"); return }
                disabling = id
                val old = approval; approval = null
                if (old != null) postUi(JSONObject().put("remoteCancel", old.id))
                requests[id] = { value, reason ->
                    disabling = null
                    if (value != null && !value.optBoolean("enabled")) unbind()
                    respond(channel, id, value, if (value == null) reason ?: "Disable failed" else null)
                }
                // A retained binding is not evidence of a running listener. Start a
                // private disable action even when the process has been reclaimed.
                try {
                    activity.startForegroundService(Intent(activity, RemoteService::class.java).setAction("disable")
                        .putExtra("requestId", id).putExtra("reply", reply))
                } catch (_: Exception) { fail(id, "Cannot start listener to disable it") }
                main.postDelayed({
                    if (requests.containsKey(id)) {
                        val saved = RemoteStore.status(activity)
                        if (!saved.optBoolean("enabled")) {
                            update(saved); requests.remove(id)?.invoke(saved, null)
                        } else fail(id, "Disable timed out; retry")
                    }
                }, 20_000)
            }
            "remoteRename", "remoteRotate", "remoteBoot" -> {
                if (!resumed || disabling != null || service == null || requests.size >= 8) { respond(channel, id, error = "Remote listener is unavailable"); return }
                val what = when (command.getString("type")) {
                    "remoteRename" -> RemoteIpc.RENAME
                    "remoteRotate" -> RemoteIpc.ROTATE
                    else -> RemoteIpc.BOOT
                }
                requests[id] = { value, reason -> respond(channel, id, value, if (value == null) reason ?: "Remote operation failed" else null) }
                if (!send(what, Bundle().apply {
                    putString("requestId", id)
                    putString("name", command.optString("name"))
                    putBoolean("boot", command.optBoolean("boot"))
                })) fail(id, "Remote listener unavailable")
                main.postDelayed({ if (requests.containsKey(id)) fail(id, "Remote operation timed out") }, 20_000)
            }
            else -> respond(channel, id, error = "Unsupported remote operation")
        }
    }
    private fun sendResult(id: String, status: String, reason: String) {
        if (!RemoteProtocol.secret.matches(id)) return
        send(RemoteIpc.RESULT, Bundle().apply { putString("id", id); putString("status", status); putString("reason", reason) })
    }
}
