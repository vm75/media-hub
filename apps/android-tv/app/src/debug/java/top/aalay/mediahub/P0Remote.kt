package top.aalay.mediahub

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.ServiceInfo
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
import android.text.InputType
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.common.PlaybackException
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import androidx.media3.common.util.UnstableApi
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okio.ByteString
import org.json.JSONObject
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.X509TrustManager
import kotlin.random.Random

private const val TAG = "MediaHubP0"
private const val CHANNEL = "p0_remote_fixture"
private const val NOTIFICATION = 560
private const val CLAIM = 1
private const val GRANTED = 2
private const val RESULT = 3
private const val DENIED = 4
private val hex64 = Regex("[a-fA-F0-9]{64}")
private val requestId = Regex("[a-f0-9]{32}")

// Only the debug source set contains these components. The setup activity accepts
// no incoming extras or deep links. Every listener start requires a visible tap.
class P0RemoteSetup : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
            WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(32, 24, 32, 24)
            descendantFocusability = ViewGroup.FOCUS_AFTER_DESCENDANTS
            isFocusable = false
        }
        val focusOrder = mutableListOf<View>()
        fun addControl(view: View) {
            view.id = View.generateViewId()
            view.isFocusable = true
            root.addView(view, LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            focusOrder.add(view)
        }
        fun label(value: String) = TextView(this).apply {
            text = value
            isFocusable = false
            root.addView(this)
        }
        fun field(title: String, hint: String, secret: Boolean = false) = EditText(this).apply {
            val caption = label(title)
            this.hint = hint
            inputType = InputType.TYPE_CLASS_TEXT or (if (secret)
                InputType.TYPE_TEXT_VARIATION_PASSWORD else InputType.TYPE_TEXT_VARIATION_URI)
            isSingleLine = true
            maxLines = 1
            minEms = 0
            isFocusableInTouchMode = true
            imeOptions = EditorInfo.IME_ACTION_NEXT or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            // Do not retain credentials in saved instance state.
            isSaveEnabled = false
            addControl(this)
            caption.labelFor = id
        }
        label("A5.6 P0 · Debug-only remote playback fixture")
        val endpoint = field("Fixture endpoint", "wss://fixture-host:8765/p0")
        val token = field("Fixture bearer token", "64 hex characters", true)
        val pin = field("Certificate SHA-256 fingerprint", "64 hex characters")
        val status = label("Listener disabled until explicitly started.")
        fun button(text: String, action: () -> Unit) {
            addControl(Button(this).apply { this.text = text; setOnClickListener { action() } })
        }
        button("Open background launch permission settings") {
            try {
                startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName")))
            } catch (_: Exception) {
                status.text = "Permission settings unavailable on this TV."
            }
        }
        button("Start fixture listener") {
            val url = endpoint.text.toString().trim()
            val secret = token.text.toString().trim()
            val fingerprint = pin.text.toString().trim()
            if (fixtureUrl(url) == null || !hex64.matches(secret) || !hex64.matches(fingerprint)) {
                status.text = "Enter a WSS endpoint, token and certificate fingerprint."
                return@button
            }
            try {
                startForegroundService(Intent(this, P0RemoteService::class.java)
                    .putExtra("endpoint", url).putExtra("token", secret).putExtra("pin", fingerprint))
                token.text.clear()
                status.text = "Listener requested. Check fixture console for registration. " +
                    "Overlay permission: " + Settings.canDrawOverlays(this)
            } catch (_: Exception) { status.text = "Foreground service could not start." }
        }
        button("Stop fixture listener") {
            startService(Intent(this, P0RemoteService::class.java).setAction("stop"))
            token.text.clear()
            status.text = "Listener stopped."
        }
        button("Exit setup (listener remains running)") { finish() }
        // Explicit IDs and vertical links avoid spatial focus search skipping a
        // field when its hint, keyboard, or the viewport changes size.
        focusOrder.forEachIndexed { index, view ->
            view.nextFocusUpId = focusOrder.getOrNull(index - 1)?.id ?: view.id
            view.nextFocusDownId = focusOrder.getOrNull(index + 1)?.id ?: view.id
            view.nextFocusForwardId = view.nextFocusDownId
        }
        listOf(endpoint, token, pin).forEachIndexed { index, field ->
            val next = focusOrder[index + 1]
            field.imeOptions = (if (index == 2) EditorInfo.IME_ACTION_DONE else EditorInfo.IME_ACTION_NEXT) or
                EditorInfo.IME_FLAG_NO_EXTRACT_UI
            field.setOnEditorActionListener { _, actionId, _ ->
                if (actionId == EditorInfo.IME_ACTION_NEXT || actionId == EditorInfo.IME_ACTION_DONE) {
                    val imm = getSystemService(InputMethodManager::class.java)
                    next.requestFocus()
                    if (next is EditText) imm?.showSoftInput(next, InputMethodManager.SHOW_IMPLICIT)
                    else imm?.hideSoftInputFromWindow(field.windowToken, 0)
                    true
                } else false
            }
        }
        setContentView(ScrollView(this).apply {
            isFillViewport = true
            isFocusable = false
            descendantFocusability = ViewGroup.FOCUS_AFTER_DESCENDANTS
            addView(root)
        })
        endpoint.requestFocus()
    }
}

private fun fixtureUrl(value: String): String? {
    if (!value.startsWith("wss://") || value.length > 512) return null
    val url = ("https://" + value.removePrefix("wss://")).toHttpUrlOrNull() ?: return null
    if (url.username.isNotEmpty() || url.password.isNotEmpty() || url.query != null ||
        url.fragment != null || url.encodedPath != "/p0") return null
    return value
}

// The disposable fixture uses a manually verified leaf fingerprint and normal
// hostname verification. This is NOT the production server trust policy.
private fun fixtureClient(pin: String): OkHttpClient {
    val expected = pin.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
    val trust = object : X509TrustManager {
        override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) {
            throw CertificateException("Client certificates are unsupported")
        }
        override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
            val leaf = chain.firstOrNull() ?: throw CertificateException("Missing certificate")
            leaf.checkValidity()
            if (!MessageDigest.isEqual(expected, MessageDigest.getInstance("SHA-256").digest(leaf.encoded)))
                throw CertificateException("Fixture certificate mismatch")
        }
    }
    val tls = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), null) }
    return OkHttpClient.Builder().sslSocketFactory(tls.socketFactory, trust)
        .followRedirects(false).followSslRedirects(false)
        .pingInterval(30, TimeUnit.SECONDS).connectTimeout(10, TimeUnit.SECONDS).build()
}

class P0RemoteService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private var client: OkHttpClient? = null
    private var request: Request? = null
    private var socket: WebSocket? = null
    private var reconnectSeconds = 1
    private var enabled = false
    private var registered = false
    private var pending: Pending? = null
    private val seen = LinkedHashMap<String, Long>()
    private var expiryTask: Runnable? = null
    private data class Pending(val id: String, val ackAt: Long, var expires: Long,
        var approved: Boolean = false, var claimed: Boolean = false, var host: Messenger? = null)

    private val ipc = Messenger(Handler(Looper.getMainLooper()) { msg ->
        if (msg.sendingUid != Process.myUid()) return@Handler true
        val id = msg.data.getString("id")
        val p = pending
        when (msg.what) {
            CLAIM -> {
                val reply = msg.replyTo
                if (p != null && p.id == id && p.approved && !p.claimed &&
                    SystemClock.elapsedRealtime() < p.expires && reply != null) {
                    p.claimed = true
                    p.host = reply
                    try {
                        reply.send(Message.obtain(null, GRANTED).apply {
                            data = Bundle().apply { putLong("expires", p.expires) }
                        })
                    } catch (_: Exception) { finishCommand("failed", "host_unreachable") }
                } else if (reply != null) {
                    try { reply.send(Message.obtain(null, DENIED)) } catch (_: Exception) { }
                }
            }
            RESULT -> if (p != null && p.claimed && p.id == id &&
                SystemClock.elapsedRealtime() < p.expires) {
                val ok = msg.data.getBoolean("playing")
                finishCommand(if (ok) "succeeded" else "failed",
                    if (ok) "observed_progression" else "fixture_playback_failed")
            }
        }
        true
    })

    override fun onBind(intent: Intent): IBinder = ipc.binder

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == "stop") {
            reset()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }
        val url = fixtureUrl(intent?.getStringExtra("endpoint") ?: "")
        val token = intent?.getStringExtra("token") ?: ""
        val pin = intent?.getStringExtra("pin") ?: ""
        if (url == null || !hex64.matches(token) || !hex64.matches(pin)) {
            stopSelf()
            return START_NOT_STICKY
        }
        val manager = requireNotNull(getSystemService(NotificationManager::class.java))
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "P0 remote fixture", NotificationManager.IMPORTANCE_LOW))
        val stop = PendingIntent.getService(this, 0, Intent(this, P0RemoteService::class.java).setAction("stop"),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val notification = Notification.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle("Media Hub P0 listener")
            .setContentText("Debug fixture only; stop when finished.")
            .setOngoing(true).addAction(Notification.Action.Builder(null, "Stop", stop).build()).build()
        try {
            if (Build.VERSION.SDK_INT >= 34)
                startForeground(NOTIFICATION, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
            else startForeground(NOTIFICATION, notification)
        } catch (_: Exception) {
            Log.w(TAG, "Foreground service rejected by platform")
            stopSelf()
            return START_NOT_STICKY
        }
        reset()
        try {
            client = fixtureClient(pin)
            request = Request.Builder().url(url).header("Authorization", "Bearer " + token).build()
        } catch (_: Exception) {
            Log.w(TAG, "Fixture TLS configuration rejected")
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }
        enabled = true
        reconnectSeconds = 1
        connect()
        // No credential persistence or automatic process/boot restart in the spike.
        return START_NOT_STICKY
    }

    private fun connect() {
        if (!enabled || socket != null) return
        val req = request ?: return
        socket = client?.newWebSocket(req, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                main.post {
                    if (socket !== webSocket || !enabled) return@post
                    reconnectSeconds = 1
                    send(JSONObject().put("v", 1).put("type", "register"))
                    Log.i(TAG, "Fixture WSS connected; remote pid=" + Process.myPid())
                }
            }
            override fun onMessage(webSocket: WebSocket, text: String) {
                main.post {
                    if (socket !== webSocket || !enabled) return@post
                    if (text.length > 4096 || text.toByteArray().size > 4096) {
                        webSocket.cancel()
                        disconnected(webSocket)
                        return@post
                    }
                    try { receive(JSONObject(text)) }
                    catch (_: Exception) {
                        webSocket.cancel()
                        disconnected(webSocket)
                    }
                }
            }
            override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                main.post {
                    if (socket === webSocket) { webSocket.cancel(); disconnected(webSocket) }
                }
            }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
            }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                main.post { disconnected(webSocket) }
            }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                response?.close()
                main.post { disconnected(webSocket) }
            }
        })
    }

    private fun disconnected(ws: WebSocket) {
        if (socket !== ws) return
        socket = null
        registered = false
        clearPending()
        Log.i(TAG, "Fixture disconnected")
        if (!enabled) return
        val delay = reconnectSeconds * 1000L + Random.nextLong(0, 500)
        reconnectSeconds = (reconnectSeconds * 2).coerceAtMost(60)
        main.postDelayed({ connect() }, delay)
    }

    private fun send(msg: JSONObject): Boolean = socket?.send(msg.toString()) == true
    private fun response(type: String, id: String) = JSONObject().put("v", 1).put("type", type).put("request_id", id)

    private fun receive(msg: JSONObject) {
        require(msg.getInt("v") == 1)
        val type = msg.getString("type")
        if (type == "registered") {
            require(!registered)
            registered = true
            return
        }
        require(registered)
        val id = msg.getString("request_id")
        require(requestId.matches(id))
        val now = SystemClock.elapsedRealtime()
        when (type) {
            "command" -> {
                require(msg.getString("action") == "play_fixture")
                seen.entries.removeAll { it.value <= now }
                if (pending != null || id in seen || seen.size >= 128) {
                    send(response("command_ack", id).put("accepted", false))
                    return
                }
                val p = Pending(id, now, now + 45_000)
                pending = p
                seen[id] = now + 60_000
                scheduleExpiry(p)
                if (!send(response("command_ack", id).put("accepted", true))) clearPending()
            }
            "execute" -> {
                val p = pending ?: return
                if (p.id != id || p.approved) return
                val remaining = msg.getLong("remaining_ms")
                require(remaining in 1L..45_000L)
                p.expires = minOf(p.expires, p.ackAt + remaining)
                if (now >= p.expires) { finishCommand("timed_out", "expired"); return }
                if (Build.VERSION.SDK_INT >= 29 && !Settings.canDrawOverlays(this)) {
                    finishCommand("failed", "launch_permission_missing")
                    return
                }
                p.approved = true
                scheduleExpiry(p)
                try {
                    startActivity(Intent(this, P0FixturePlayer::class.java)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                        .putExtra("id", p.id))
                    Log.i(TAG, "Fixture activity launch requested")
                } catch (_: Exception) { finishCommand("failed", "launch_rejected") }
            }
            else -> error("unsupported message")
        }
    }

    private fun scheduleExpiry(p: Pending) {
        expiryTask?.let { main.removeCallbacks(it) }
        val task = Runnable {
            if (pending === p) finishCommand(if (p.approved) "unknown" else "timed_out", "deadline")
        }
        expiryTask = task
        main.postDelayed(task, (p.expires - SystemClock.elapsedRealtime()).coerceAtLeast(0))
    }

    private fun finishCommand(status: String, reason: String) {
        val p = pending ?: return
        send(response("command_result", p.id).put("status", status).put("reason", reason))
        Log.i(TAG, "Fixture result: " + status + " / " + reason)
        clearPending(notify = status != "succeeded")
    }

    private fun clearPending(notify: Boolean = true) {
        if (notify) {
            try { pending?.host?.send(Message.obtain(null, DENIED)) } catch (_: Exception) { }
        }
        pending = null
        expiryTask?.let { main.removeCallbacks(it) }
        expiryTask = null
    }

    private fun reset() {
        enabled = false
        main.removeCallbacksAndMessages(null)
        clearPending()
        registered = false
        socket?.cancel()
        socket = null
        request = null
        client?.dispatcher?.executorService?.shutdown()
        client?.connectionPool?.evictAll()
        client = null
    }

    override fun onDestroy() {
        reset()
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }
}

// Main process only; the fixed asset is generated by the existing debug build.
// No arbitrary media URLs, catalog, real accounts or normal player changes.
@androidx.annotation.OptIn(UnstableApi::class)
class P0FixturePlayer : Activity() {
    private val main = Handler(Looper.getMainLooper())
    private var service: Messenger? = null
    private var bound = false
    private var resumed = false
    private var grantedUntil = 0L
    private var id: String? = null
    private var claimSent = false
    private var reported = false
    private var player: ExoPlayer? = null
    private lateinit var view: PlayerView
    private val replies = Messenger(Handler(Looper.getMainLooper()) { msg ->
        if (msg.sendingUid != Process.myUid()) return@Handler true
        when (msg.what) {
            GRANTED -> { grantedUntil = msg.data.getLong("expires"); maybeStart() }
            DENIED -> if (!reported) finish()
        }
        true
    })
    private val connection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, binder: IBinder) {
            service = Messenger(binder)
            claim()
        }
        override fun onServiceDisconnected(name: ComponentName) {
            service = null
            if (!reported) finish()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        view = PlayerView(this)
        setContentView(view)
        if (savedInstanceState != null) { finish(); return }
        id = intent.getStringExtra("id")?.takeIf { requestId.matches(it) }
        if (id == null) { finish(); return }
        bound = bindService(Intent(this, P0RemoteService::class.java), connection, 0)
        if (!bound) finish()
        main.postDelayed({ if (!reported) finish() }, 45_000)
        Log.i(TAG, "Fixture player created; main pid=" + Process.myPid())
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        // One fixture play per activity; never replace/replay an active clip.
        if (intent.getStringExtra("id") != id) {
            Log.i(TAG, "Close previous fixture player before another test")
        }
    }

    private fun claim() {
        if (claimSent || !resumed) return
        val target = service ?: return
        claimSent = true
        try {
            target.send(Message.obtain(null, CLAIM).apply {
                replyTo = replies
                data = Bundle().apply { putString("id", id) }
            })
        } catch (_: Exception) { finish() }
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        claim()
        maybeStart()
    }

    private fun maybeStart() {
        if (!resumed || reported || player != null || grantedUntil == 0L) return
        if (SystemClock.elapsedRealtime() >= grantedUntil) { finish(); return }
        val p = ExoPlayer.Builder(this).build()
        player = p
        view.player = p
        p.addListener(object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) { report(false); finish() }
        })
        p.setMediaItem(MediaItem.fromUri("asset:///media/sample.mp4"))
        p.prepare()
        p.play()
        main.post(object : Runnable {
            override fun run() {
                if (player !== p || reported) return
                if (SystemClock.elapsedRealtime() >= grantedUntil) { report(false); finish(); return }
                if (p.isPlaying && p.currentPosition >= 1000) report(true)
                else main.postDelayed(this, 200)
            }
        })
    }

    private fun report(ok: Boolean) {
        if (reported || !claimSent) return
        reported = true
        try {
            service?.send(Message.obtain(null, RESULT).apply {
                data = Bundle().apply { putString("id", id); putBoolean("playing", ok) }
            })
        } catch (_: Exception) { }
        Log.i(TAG, if (ok) "Fixture playback progressed" else "Fixture playback failed")
    }

    override fun onPause() {
        resumed = false
        player?.pause()
        if (!reported && !isFinishing) { report(false); finish() }
        super.onPause()
    }

    override fun onDestroy() {
        main.removeCallbacksAndMessages(null)
        view.player = null
        player?.release()
        player = null
        if (bound) unbindService(connection)
        super.onDestroy()
    }
}
