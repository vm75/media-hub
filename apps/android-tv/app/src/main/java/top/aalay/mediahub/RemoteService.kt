package top.aalay.mediahub

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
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
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlin.random.Random

/**
 * Optional isolated listener. No WebView, Media3, catalog, artwork, wake lock
 * or audio resource is constructed here. All mutations require ACK + execute.
 */
class RemoteService : Service() {
    private val tag = "MediaHubRemoteService"
    private val main = Handler(Looper.getMainLooper())
    private lateinit var store: RemoteStore
    private val http = OkHttpClient.Builder().followRedirects(false).followSslRedirects(false)
        .connectTimeout(10, TimeUnit.SECONDS).callTimeout(15, TimeUnit.SECONDS)
        .pingInterval(30, TimeUnit.SECONDS).build()
    private var config: RemoteConfig? = null
    private var socket: WebSocket? = null
    private var scope: String? = null
    private var reconnectSeconds = 1
    private var retry: Runnable? = null
    private var expiry: Runnable? = null
    private var pending: RemoteProtocol.Command? = null
    private val seen = LinkedHashMap<String, Long>()
    private var host: Messenger? = null
    private var hostDeath: IBinder.DeathRecipient? = null
    private var hostReady = false
    private var hostResumed = false
    private var suspended = false
    private var awaitingCleanup: String? = null
    private var epoch = ""
    private var generation = 0L
    private var sequence = 0L
    private var state = idle()
    private var lastPublished = 0L
    private var error: String? = null
    private var lastLaunchAllowed = false
    private var preparing = false
    private var changing = false
    private var stopped = false
    private var revoking = false
    private val pendingRevocations = linkedSetOf<String>()

    private val ipc = Messenger(Handler(Looper.getMainLooper()) { msg ->
        if (msg.sendingUid != Process.myUid()) return@Handler true
        try { receiveIpc(msg) } catch (_: Exception) { respond(msg.replyTo, msg.data.getString("requestId"), false, "Remote operation failed") }
        true
    })
    override fun onBind(intent: Intent): IBinder = ipc.binder

    override fun onCreate() {
        super.onCreate()
        store = RemoteStore(this)
        val saved = RemoteStore.status(this)
        saved.optJSONArray("pendingRevocations")?.let { pending ->
            for (i in 0 until pending.length()) {
                val id = pending.optString(i)
                if (RemoteProtocol.secret.matches(id)) pendingRevocations.add(id)
            }
        }
        saved.optString("pendingRevocation").takeIf(RemoteProtocol.secret::matches)?.let { pendingRevocations.add(it) }
        config = try { store.load() } catch (_: Exception) {
            store.clear()
            saved.optString("deviceId").takeIf(RemoteProtocol.secret::matches)?.let { pendingRevocations.add(it) }
            error = "Remote credential unavailable; enroll again"; null
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == "disable") {
            runCatching { foreground() }
            @Suppress("DEPRECATION")
            val reply = intent.getParcelableExtra<Messenger>("reply")
            disable(reply, intent.getStringExtra("requestId"))
            return START_NOT_STICKY
        }
        if (revoking) return START_NOT_STICKY
        if (config == null && intent?.action != "prepare") {
            publishStatus(); stopSelf(); return START_NOT_STICKY
        }
        try { foreground() } catch (_: Exception) {
            error = "Foreground service unavailable"; publishStatus(); stopSelf(); return START_NOT_STICKY
        }
        if (config == null) {
            preparing = true
            main.postDelayed({ if (preparing && config == null) { publishStatus(); stopSelf() } }, 15_000)
            return START_STICKY
        }
        connect()
        return START_STICKY
    }

    private fun foreground() {
        val manager = requireNotNull(getSystemService(NotificationManager::class.java))
        manager.createNotificationChannel(NotificationChannel("remote_control", "Remote playback control", NotificationManager.IMPORTANCE_LOW))
        val stop = PendingIntent.getService(this, 0, Intent(this, RemoteService::class.java).setAction("disable"),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val open = PendingIntent.getActivity(this, 1, Intent().setClassName(packageName, "$packageName.TvActivity"),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val notification = Notification.Builder(this, "remote_control")
            .setSmallIcon(android.R.drawable.ic_media_play).setContentTitle("Media Hub remote control")
            .setContentText("Authenticated TV listener enabled").setOngoing(true).setContentIntent(open)
            .addAction(Notification.Action.Builder(null, "Disable", stop).build()).build()
        if (Build.VERSION.SDK_INT >= 34) startForeground(561, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        else startForeground(561, notification)
    }

    private fun launchAllowed() = Build.VERSION.SDK_INT < 29 || Settings.canDrawOverlays(this)
    private fun status(): JSONObject {
        val c = config
        return JSONObject().put("enabled", c != null).put("connected", scope != null)
            .put("backgroundLaunch", launchAllowed()).put("name", c?.name ?: "")
            .put("deviceId", c?.device ?: "").put("boot", c?.boot ?: false)
            .put("profileId", c?.profile ?: 0).put("grantRef", c?.grantRef ?: "").put("error", error ?: JSONObject.NULL)
            .put("revoking", revoking).put("pendingRevocations", JSONArray(pendingRevocations.toList()))
    }
    private fun publishStatus(value: JSONObject = status()) {
        runCatching { store.publish(value) }
        sendHost(RemoteIpc.STATUS, Bundle().apply { putString("status", value.toString()) })
    }
    private fun send(target: Messenger?, what: Int, data: Bundle): Boolean = try {
        if (target == null) false else {
            target.send(Message.obtain(null, what).apply { this.data = data }); true
        }
    } catch (_: Exception) { false }
    private fun sendHost(what: Int, data: Bundle) = send(host, what, data)
    private fun respond(target: Messenger?, id: String?, ok: Boolean, reason: String? = null, value: JSONObject = status()) {
        if (id == null) return
        send(target, RemoteIpc.RESPONSE, Bundle().apply {
            putString("requestId", id); putBoolean("ok", ok); putString("reason", reason); putString("status", value.toString())
        })
    }

    private fun receiveIpc(msg: Message) {
        val data = msg.data
        val requestId = data.getString("requestId")
        when (msg.what) {
            RemoteIpc.ENROLL -> {
                if (revoking || !preparing || config != null) { respond(msg.replyTo, requestId, false, "Listener already configured"); return }
                val c = RemoteConfig.parse(JSONObject(requireNotNull(data.getString("config"))))
                store.save(c); config = c; preparing = false; error = null; suspended = false
                attachHost(msg.replyTo)
                foreground(); connect(); publishStatus(); respond(msg.replyTo, requestId, true)
            }
            RemoteIpc.HELLO -> {
                attachHost(msg.replyTo)
                val c = config
                if (c == null) { publishStatus(); return }
                val ref = data.getString("grantRef")
                val profile = data.getLong("profile")
                hostResumed = data.getBoolean("resumed")
                hostReady = data.getBoolean("ready") && hostResumed
                Log.i(tag, "Activity hello: uiReady=${data.getBoolean("ready")}, resumed=$hostResumed, launchHint=${data.getString("launchId") != null}")
                if (ref == null || profile <= 0) { hostReady = false; publishStatus(); return }
                if (ref != c.grantRef) { disable(msg.replyTo, null); return }
                if (profile != c.profile) {
                    if (!suspended) {
                        finish("failed", "profile_changed")
                        hostReady = false; error = "Restored profile differs; disable and enroll again"
                        closeSocket(); publishStatus(); return
                    }
                    val next = c.copy(profile = profile)
                    store.save(next); config = next; closeSocket()
                }
                suspended = false
                if (!hostResumed) {
                    if (pending?.claimed == true)
                        Log.i(tag, "Activity paused during a claimed command; awaiting its result or deadline")
                    setIdle("unavailable")
                }
                if (lastLaunchAllowed != launchAllowed() && socket != null && pending == null) closeSocket()
                connect()
                val launchId = data.getString("launchId")
                val p = pending
                if (hostReady && p != null && p.approved && !p.claimed && p.action == "play" &&
                    (launchId == null || launchId == p.id)) deliver(p)
                publishStatus()
            }
            RemoteIpc.STATE -> if (sameHost(msg)) updateState(JSONObject(requireNotNull(data.getString("state"))))
            RemoteIpc.RESULT -> if (sameHost(msg)) {
                val p = pending ?: return
                if (p.id != data.getString("id") || !p.claimed || SystemClock.elapsedRealtime() >= p.expires) return
                val result = data.getString("status") ?: return
                if (result !in setOf("succeeded", "failed", "cancelled", "unknown")) return
                finish(result, data.getString("reason") ?: "playback_error")
            }
            RemoteIpc.CLEANUP -> if (sameHost(msg) && awaitingCleanup == data.getString("id")) {
                awaitingCleanup = null; snapshot(true)
            }
            RemoteIpc.SUSPEND -> if (sameHost(msg)) {
                suspended = true; hostReady = false; closeSocket(); setIdle("unavailable"); publishStatus()
            }
            RemoteIpc.GONE -> if (sameHost(msg)) detachHost()
            RemoteIpc.DISABLE -> disable(msg.replyTo, requestId)
            RemoteIpc.RENAME -> {
                val name = data.getString("name")?.trim().orEmpty()
                if (!RemoteProtocol.label(name)) { respond(msg.replyTo, requestId, false, "Invalid device name"); return }
                updateCredential(msg, "POST", "/name", JSONObject().put("label", name)) { old, _ -> old.copy(name = name) }
            }
            RemoteIpc.ROTATE -> updateCredential(msg, "PUT", "", JSONObject()) { old, result ->
                val token = result.getString("token")
                require(RemoteProtocol.secret.matches(token))
                old.copy(token = token)
            }
            RemoteIpc.BOOT -> {
                val c = config ?: return respond(msg.replyTo, requestId, false, "Remote control is disabled")
                val next = c.copy(boot = data.getBoolean("boot"))
                store.save(next); config = next; publishStatus(); respond(msg.replyTo, requestId, true)
            }
        }
    }

    private fun attachHost(reply: Messenger?) {
        if (reply == null || host?.binder == reply.binder) return
        detachHost()
        host = reply
        val binder = reply.binder
        val death = IBinder.DeathRecipient { main.post { if (host?.binder == binder) detachHost() } }
        hostDeath = death
        runCatching { binder.linkToDeath(death, 0) }
    }
    private fun sameHost(msg: Message) = msg.replyTo != null && msg.replyTo.binder == host?.binder
    private fun detachHost() {
        val old = host
        hostDeath?.let { runCatching { old?.binder?.unlinkToDeath(it, 0) } }
        host = null; hostDeath = null; hostReady = false; hostResumed = false
        if (pending?.claimed == true) finish("unknown", "outcome_unknown")
        setIdle("idle")
    }

    private fun request(c: RemoteConfig, path: String): Request.Builder =
        Request.Builder().url(c.origin + "/api/v1/remote/devices" + path).header("Authorization", "Bearer " + c.token)

    private fun updateCredential(msg: Message, method: String, path: String, body: JSONObject,
                                 transform: (RemoteConfig, JSONObject) -> RemoteConfig) {
        val old = config ?: return respond(msg.replyTo, msg.data.getString("requestId"), false, "Remote control is disabled")
        val id = msg.data.getString("requestId")
        val reply = msg.replyTo
        if (changing) return respond(reply, id, false, "Remote operation in progress")
        changing = true
        if (method == "PUT") closeSocket()
        http.newCall(request(old, path).method(method, body.toString().toRequestBody("application/json".toMediaType())).build())
            .enqueue(object : Callback {
                override fun onFailure(call: Call, e: IOException) = done(null)
                override fun onResponse(call: Call, response: Response) = response.use {
                    done(if (it.isSuccessful) runCatching { JSONObject(it.body?.string().orEmpty()) }.getOrNull() else null)
                }
                private fun done(value: JSONObject?) { main.post {
                    changing = false
                    if (config != old) return@post
                    try {
                        require(value != null)
                        val next = transform(old, value)
                        store.save(next); config = next; error = null; connect(); publishStatus(); respond(reply, id, true)
                    } catch (_: Exception) {
                        if (method == "PUT") {
                            // Rotation may have committed even if the response was lost.
                            disableLocal(old.device, "Credential rotation outcome unknown; revoke device and enroll again")
                        } else { error = "Cannot update device name"; publishStatus() }
                        respond(reply, id, false, error)
                    }
                } }
            })
    }
    private fun disableLocal(device: String, reason: String?) {
        closeSocket(); store.clear(); config = null; error = reason; suspended = false; preparing = false
        if (reason != null) pendingRevocations.add(device)
        publishStatus()
        stopForeground(STOP_FOREGROUND_REMOVE); stopSelf()
    }
    private fun disable(reply: Messenger?, id: String?) {
        if (revoking) { respond(reply, id, false, "Revocation in progress"); return }
        val old = config
        preparing = false
        // Erase persistent secret and stop command delivery before any network wait.
        closeSocket(); store.clear(); config = null; error = null; suspended = false
        if (old == null) {
            publishStatus(); respond(reply, id, true)
            stopForeground(STOP_FOREGROUND_REMOVE); stopSelf(); return
        }
        revoking = true
        pendingRevocations.add(old.device)
        publishStatus()
        http.newCall(request(old, "").delete().build()).enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) = done(false)
            // 401 does not prove revocation: a concurrent rotation may have changed the token.
            override fun onResponse(call: Call, response: Response) = response.use { done(it.isSuccessful) }
            private fun done(ok: Boolean) { main.post {
                if (config != null) return@post
                revoking = false
                if (ok) pendingRevocations.remove(old.device)
                error = if (ok) null else "Disabled locally; revoke this device on the server"
                val result = status()
                publishStatus(result); respond(reply, id, true, value = result)
                stopForeground(STOP_FOREGROUND_REMOVE); stopSelf()
            } }
        })
    }

    private fun connect() {
        val c = config ?: return
        if (stopped || suspended || changing || socket != null || retry != null) return
        lastLaunchAllowed = launchAllowed()
        val req = Request.Builder().url(c.origin + "/api/v1/remote/ws")
            .header("Authorization", "Bearer " + c.token).build()
        socket = http.newWebSocket(req, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) { main.post {
                if (socket !== webSocket || config != c) { webSocket.cancel(); return@post }
                val capabilities = JSONArray(RemoteProtocol.actions.toList()).apply { if (launchAllowed()) put("background_launch") }
                val version = packageManager.getPackageInfo(packageName, 0).versionName ?: "unknown"
                sendWire(JSONObject().put("v", 1).put("type", "register").put("profile_id", c.profile)
                    .put("app_version", version).put("capabilities", capabilities))
            } }
            override fun onMessage(webSocket: WebSocket, text: String) { main.post {
                if (socket !== webSocket) return@post
                try {
                    require(text.length <= RemoteProtocol.MAX_FRAME && text.toByteArray().size <= RemoteProtocol.MAX_FRAME)
                    receiveWire(JSONObject(text))
                } catch (_: Exception) { webSocket.cancel(); disconnected(webSocket) }
            } }
            override fun onMessage(webSocket: WebSocket, bytes: ByteString) { main.post {
                if (socket === webSocket) { webSocket.cancel(); disconnected(webSocket) }
            } }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(1000, null) }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { main.post { disconnected(webSocket) } }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                val refused = response?.code in setOf(401, 403)
                response?.close()
                main.post {
                    if (socket !== webSocket) return@post
                    if (refused) {
                        socket = null; scope = null; disableLocal(c.device, "Device authorization rejected; revoke and enroll again")
                    } else disconnected(webSocket)
                }
            }
        })
    }
    private fun disconnected(ws: WebSocket) {
        if (socket !== ws) return
        socket = null; scope = null; cancelPending(); publishStatus()
        if (config == null || suspended || stopped) return
        val delay = (reconnectSeconds * 1000L + Random.nextLong(0, 500)).coerceAtMost(60_000)
        reconnectSeconds = (reconnectSeconds * 2).coerceAtMost(60)
        val task = Runnable { retry = null; connect() }
        retry = task; main.postDelayed(task, delay)
    }
    private fun closeSocket() {
        retry?.let { main.removeCallbacks(it) }; retry = null
        val old = socket; socket = null; scope = null
        old?.cancel(); cancelPending()
    }
    private fun sendWire(value: JSONObject) = socket?.send(value.toString()) == true
    private fun wire(type: String, id: String) = JSONObject().put("v", 1).put("type", type).put("request_id", id)
    private fun receiveWire(value: JSONObject) {
        require(value.getInt("v") == 1)
        when (value.getString("type")) {
            "registered" -> {
                require(scope == null)
                val next = value.getString("scope_id")
                require(RemoteProtocol.secret.matches(next))
                scope = next; sequence = 0; reconnectSeconds = 1; error = null
                snapshot(true); publishStatus()
            }
            "command" -> {
                val current = scope ?: throw IllegalArgumentException("Unregistered")
                val now = SystemClock.elapsedRealtime()
                val command = RemoteProtocol.command(value, current, now) ?: throw IllegalArgumentException("Invalid command")
                seen.entries.removeAll { it.value <= now }
                if (pending != null || awaitingCleanup != null || command.id in seen || seen.size >= 128 ||
                    !canExecute(command, beforeApproval = true)) {
                    sendWire(wire("command_ack", command.id).put("accepted", false)); return
                }
                seen[command.id] = now + 60_000; pending = command
                schedule(command)
                if (!sendWire(wire("command_ack", command.id).put("accepted", true))) cancelPending()
            }
            "execute" -> {
                val command = pending ?: return
                if (!RemoteProtocol.approve(command, value, SystemClock.elapsedRealtime())) return
                Log.i(tag, "Approved remote ${command.action} execution received")
                schedule(command)
                if (!canExecute(command, beforeApproval = false)) {
                    Log.w(tag, "Approved remote command failed capability checks")
                    finish("failed", if (command.action == "play") "launch_blocked" else "no_active_player"); return
                }
                if (hostReady && hostResumed) deliver(command)
                else if (command.action == "play") {
                    if (!launchAllowed()) { finish("failed", "launch_blocked"); return }
                    try {
                        startActivity(Intent().setClassName(packageName, "$packageName.TvActivity")
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                            .putExtra("remote_request", command.id))
                        Log.i(tag, "Requested TV activity for approved play")
                    } catch (_: Exception) { finish("failed", "launch_blocked") }
                }
            }
            else -> throw IllegalArgumentException("Unsupported message")
        }
    }
    private fun canExecute(command: RemoteProtocol.Command, beforeApproval: Boolean): Boolean {
        if (config == null || suspended || command.scope != scope || SystemClock.elapsedRealtime() >= command.expires) return false
        if (command.action == "play") return beforeApproval || (hostReady && hostResumed) || launchAllowed()
        return hostReady && hostResumed && state.optJSONObject("media") != null &&
            command.payload.getLong("playback_generation") == generation &&
            (command.action != "seek" || command.payload.getLong("position_ms") <= state.optLong("duration_ms"))
    }
    private fun deliver(command: RemoteProtocol.Command) {
        if (!hostReady || !hostResumed || !canExecute(command, false) ||
            !RemoteProtocol.claim(command, SystemClock.elapsedRealtime())) return
        val c = config ?: return
        val sent = sendHost(RemoteIpc.DELIVER, Bundle().apply {
            putString("id", command.id); putString("action", command.action); putString("payload", command.payload.toString())
            putLong("expires", command.expires); putString("epoch", epoch); putString("grantRef", c.grantRef); putLong("profile", c.profile)
        })
        Log.i(tag, if (sent) "Approved command sent to activity host" else "Approved command could not be sent to activity host")
        if (!sent) finish("failed", "no_active_player")
    }
    private fun schedule(command: RemoteProtocol.Command) {
        expiry?.let { main.removeCallbacks(it) }
        val task = Runnable {
            if (pending === command) {
                if (command.approved) finish("unknown", "outcome_unknown") else cancelPending()
            }
        }
        expiry = task; main.postDelayed(task, (command.expires - SystemClock.elapsedRealtime()).coerceAtLeast(0))
    }
    private fun finish(result: String, reason: String) {
        val p = pending ?: return
        Log.i(tag, "Remote ${p.action} finished: $result ($reason)")
        snapshot(true)
        sendWire(wire("command_result", p.id).put("status", result).put("reason", reason)
            .put("playback_generation", generation))
        expiry?.let { main.removeCallbacks(it) }; expiry = null; pending = null
        if (result == "unknown" && p.claimed) {
            awaitingCleanup = p.id
            sendHost(RemoteIpc.CANCEL, Bundle().apply { putString("id", p.id) })
        } else snapshot(true)
    }
    private fun cancelPending() {
        val p = pending
        expiry?.let { main.removeCallbacks(it) }; expiry = null; pending = null
        if (p?.claimed == true) {
            awaitingCleanup = p.id
            sendHost(RemoteIpc.CANCEL, Bundle().apply { putString("id", p.id) })
        }
    }
    private fun idle(kind: String = "idle") = JSONObject().put("state", kind).put("muted", false)
        .put("position_ms", 0).put("duration_ms", 0).put("media", JSONObject.NULL)
    private fun setIdle(kind: String) {
        if (epoch != "" || state.optString("state") != kind) generation++
        epoch = ""; state = idle(kind); snapshot(true)
    }
    private fun updateState(value: JSONObject) {
        if (!hostReady || !hostResumed) return
        val nextEpoch = value.optString("epoch")
        val kind = value.optString("state")
        require(nextEpoch.length <= 128 && kind in setOf("idle", "loading", "buffering", "playing", "paused", "ended", "error", "unavailable"))
        val media = value.optJSONObject("media")
        if (media != null) {
            require(RemoteProtocol.identifier(media.getString("id")) && media.getString("kind") in setOf("movie", "series"))
            if (media.getString("kind") == "series") require(RemoteProtocol.identifier(media.getString("season")) && RemoteProtocol.identifier(media.getString("episode")))
        } else require(kind in setOf("idle", "unavailable"))
        val position = value.getLong("position_ms")
        val duration = value.getLong("duration_ms")
        require(position in 0..86_400_000L && duration in 0..86_400_000L)
        if (awaitingCleanup != null && pending == null && kind == "idle" && media == null) awaitingCleanup = null
        val changed = epoch != nextEpoch || state.optJSONObject("media")?.toString() != media?.toString()
        if (changed) { generation++; epoch = nextEpoch }
        val transition = changed || state.optString("state") != kind || state.optBoolean("muted") != value.getBoolean("muted")
        state = JSONObject().put("state", kind).put("muted", value.getBoolean("muted"))
            .put("position_ms", position).put("duration_ms", duration).put("media", media ?: JSONObject.NULL)
        snapshot(transition || pending != null)
    }
    private fun snapshot(force: Boolean) {
        val current = scope ?: return
        val now = SystemClock.elapsedRealtime()
        if (!force && now - lastPublished < 1_000) return
        lastPublished = now
        sendWire(JSONObject(state.toString()).put("v", 1).put("type", "playback_state").put("scope_id", current)
            .put("sequence", ++sequence).put("playback_generation", generation)
            .put("ready", pending == null && awaitingCleanup == null))
    }
    private val heartbeat = object : Runnable {
        override fun run() { snapshot(true); if (!stopped) main.postDelayed(this, 30_000) }
    }
    override fun onTaskRemoved(rootIntent: Intent?) { super.onTaskRemoved(rootIntent) }
    override fun onDestroy() {
        stopped = true; closeSocket(); detachHost(); main.removeCallbacksAndMessages(null)
        http.dispatcher.cancelAll(); http.connectionPool.evictAll()
        super.onDestroy()
    }
    init { main.postDelayed(heartbeat, 30_000) }
}

/** Restore only an explicitly opted-in listener; never launch the player. */
class RemoteBootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED) return
        val config = runCatching { RemoteStore(context).load() }.getOrNull() ?: return
        if (!config.boot) return
        runCatching { context.startForegroundService(Intent(context, RemoteService::class.java)) }
    }
}
