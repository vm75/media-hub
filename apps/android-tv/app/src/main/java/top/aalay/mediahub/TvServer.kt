package top.aalay.mediahub

import android.content.Context
import android.content.Intent
import android.content.ActivityNotFoundException
import android.os.Handler
import android.os.Looper
import android.net.Uri
import android.webkit.WebResourceResponse
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.webkit.JavaScriptReplyProxy
import okhttp3.Cache
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.io.ByteArrayInputStream
import java.security.KeyStore
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Authenticated API transport for the bundled, origin-checked UI only. */
internal class TvServer(private val context: Context, private val remote: RemoteHost) {
    private val prefs = context.getSharedPreferences("server-grants-v1", Context.MODE_PRIVATE)
    private val main = Handler(Looper.getMainLooper())
    // A null value represents a queued read. Removal also cancels a read that
    // has not reached OkHttp yet. Never cancel lease transitions or mutations.
    private val reads = mutableMapOf<String, okhttp3.Call?>()
    private val executor = Executors.newSingleThreadExecutor()
    private val cachedReads = Executors.newFixedThreadPool(3)
    private val metadataReads = Executors.newFixedThreadPool(2)
    private val archiveReads = Executors.newFixedThreadPool(2)
    private val upstreamWrites = Executors.newFixedThreadPool(2)
    private val youtubeRequests = Executors.newFixedThreadPool(2)
    // Keep local mutations ordered but independent of provider operations.
    private val localActions = Executors.newSingleThreadExecutor()
    private val eventActions = Executors.newSingleThreadExecutor()
    private val http = OkHttpClient.Builder()
        .followRedirects(false).followSslRedirects(false)
        .connectTimeout(10, TimeUnit.SECONDS).readTimeout(90, TimeUnit.SECONDS)
        .pingInterval(20, TimeUnit.SECONDS).build()
    private val artworkDisk = Cache(context.cacheDir.resolve("artwork-http"), 64L * 1024 * 1024)
    private val artworkPermits = java.util.concurrent.Semaphore(4, true)
    private val artworkHttp = http.newBuilder().followRedirects(true)
        .cache(artworkDisk)
        .addNetworkInterceptor { chain ->
            val response = chain.proceed(chain.request())
            if (response.isSuccessful && artworkMime(response) in artworkTypes) {
                response.newBuilder().header("Cache-Control", "private, max-age=604800").removeHeader("Pragma").build()
            } else response
        }.callTimeout(10, TimeUnit.SECONDS).build()
    @Volatile private var closed = false
    private data class Lease(val grant: JSONObject, val media: JSONObject)
    private val leases = java.util.concurrent.ConcurrentHashMap<String, Lease>()
    private val portalHttpMedia = java.util.concurrent.ConcurrentHashMap<String, Boolean>()
    private var socket: WebSocket? = null
    private var socketGeneration = 0
    private var reconnect: Runnable? = null
    private var delay = 1000L

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey("media-hub-tv-grants-v1", null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(KeyGenParameterSpec.Builder("media-hub-tv-grants-v1",
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        }.generateKey()
    }

    private fun encode(value: JSONObject): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        check(cipher.iv.size == 12)
        return Base64.encodeToString(cipher.iv + cipher.doFinal(value.toString().toByteArray(Charsets.UTF_8)), Base64.NO_WRAP)
    }

    private fun grants(): JSONObject {
        val saved = prefs.getString("grants", null) ?: return JSONObject()
        val bytes = Base64.decode(saved, Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes.copyOfRange(0, 12)))
        return JSONObject(String(cipher.doFinal(bytes.copyOfRange(12, bytes.size)), Charsets.UTF_8))
    }

    private fun save(grants: JSONObject) {
        check(prefs.edit().putString("grants", encode(grants)).commit())
    }

    private fun publicGrants(grants: JSONObject): JSONArray = JSONArray().apply {
        grants.keys().forEach { id ->
            val g = grants.getJSONObject(id)
            put(JSONObject().put("id", id).put("url", g.getString("url")).put("label", g.getString("label")))
        }
    }

    private fun updatePortalPolicy(grantId: String, portals: JSONArray) {
        var allow = false
        for (i in 0 until portals.length()) {
            val portal = portals.optJSONObject(i) ?: continue
            if (portal.optBoolean("active") || (i == 0 && portals.length() == 1)) {
                allow = portal.optBoolean("allow_http_media")
                if (portal.optBoolean("active")) break
            }
        }
        portalHttpMedia[grantId] = allow
    }

    private fun origin(value: String): String {
        val url = requireNotNull(value.toHttpUrlOrNull())
        require(url.isHttps && url.username.isEmpty() && url.password.isEmpty() &&
            url.encodedPath == "/" && url.query == null && url.fragment == null)
        return url.toString().removeSuffix("/")
    }

    private fun request(grant: JSONObject, path: String): Request.Builder {
        require(path.length <= 4096 && path.startsWith("/api/v1/") &&
            !path.contains('#') && !path.contains('\\'))
        val base = requireNotNull(grant.getString("url").toHttpUrlOrNull())
        val target = requireNotNull(base.resolve(path))
        require(target.scheme == base.scheme && target.host == base.host &&
            target.port == base.port && target.encodedPath.startsWith("/api/v1/"))
        return Request.Builder().url(target)
            .header("Authorization", "Bearer " + grant.getString("token"))
            .header("Accept", "application/json").apply {
                if (grant.has("profileId")) header("X-Profile-ID", grant.getString("profileId"))
            }
    }

    // The scope is a per-request snapshot, never a mutation of the saved grant.
    private fun scopedGrant(command: JSONObject): JSONObject {
        val grant = grants().getJSONObject(command.getString("grantId"))
        if (command.has("profileId")) {
            val profile = command.getString("profileId")
            require(profile.matches(Regex("[1-9][0-9]{0,18}")))
            grant.put("profileId", profile)
        }
        return grant
    }

    private fun send(reply: JavaScriptReplyProxy, payload: JSONObject) {
        main.post {
            if (!closed) {
                try { reply.postMessage(payload.toString()) } catch (_: IllegalStateException) { }
            }
        }
    }

    fun receive(command: JSONObject, reply: JavaScriptReplyProxy) {
        if (closed) return
        val id = command.optString("requestId")
        if (id.isEmpty() || id.length > 100) return
        // Keep local data and control operations independent of a stalled
        // provider. Playback and grant changes retain their existing serialized
        // lane so lease creation/cleanup and sign-out cannot overtake each other.
        val type = command.optString("type")
        if (type.startsWith("remote")) {
            receiveRemote(type, command, reply)
            return
        }
        if (type == "cancelRead") {
            synchronized(reads) { reads.remove(id) }?.cancel()
            return
        }
        val method = command.optString("method")
        val path = command.optString("path").substringBefore('?')
        val lane = when {
            type == "events" || type == "disconnect" || type == "list" -> eventActions
            type != "request" -> executor
            (method == "GET" && (path in cachedPaths || path.startsWith("/api/v1/catalog/sync/"))) || (method == "POST" && path == "/api/v1/catalog/items") -> cachedReads
            path == "/api/v1/catalog/sync" || path.startsWith("/api/v1/catalog/sync/") -> localActions
            method == "GET" && path == "/api/v1/catchup" -> archiveReads
            method == "GET" && path in setOf("/api/v1/details", "/api/v1/epg", "/api/v1/series") -> metadataReads
            path.startsWith("/api/v1/youtube/") -> youtubeRequests
            method == "PUT" && path in setOf("/api/v1/watch", "/api/v1/watch-next", "/api/v1/favorites", "/api/v1/categories") -> localActions
            path.startsWith("/api/v1/local-library/") -> localActions
            path in setOf("/api/v1/catalog/refresh", "/api/v1/catalog/sync", "/api/v1/series", "/api/v1/catchup/refresh") -> upstreamWrites
            else -> executor
        }
        val cancellable = lane === metadataReads || lane === archiveReads ||
            (lane === cachedReads && cancellableRead(path))
        if (cancellable) synchronized(reads) {
            if (reads.size >= 32 || reads.containsKey(id)) {
                send(reply, JSONObject().put("requestId", id).put("error", "Too many pending reads. Retry shortly."))
                return
            }
            reads[id] = null
        }
        lane.execute {
            if (cancellable && !synchronized(reads) { reads.containsKey(id) }) return@execute
            try {
                val value: Any = when (command.getString("type")) {
                    "openExternal" -> {
                        scopedGrant(command)
                        val target = requireNotNull(command.getString("url").toHttpUrlOrNull())
                        require(target.isHttps && target.username.isEmpty() && target.password.isEmpty() &&
                            target.fragment == null && target.host == "www.youtube.com" && target.port == 443 &&
                            target.encodedPath == "/watch" && target.querySize == 1 &&
                            target.queryParameter("v")?.matches(Regex("[a-zA-Z0-9_-]{11}")) == true)
                        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(target.toString()))
                            .addCategory(Intent.CATEGORY_BROWSABLE).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        val packages = listOf("org.smarttube.stable", "org.smarttube.beta", "app.smarttube.fdroid",
                            "com.teamsmart.videomanager.tv", "com.liskovsoft.smarttubetv.beta",
                            "InfinityLoop1309.NewPipeEnhanced", // PipePipe (F-Droid)
                            "com.google.android.youtube.tv", "com.google.android.youtube")
                        var launched = false
                        for (pkg in packages) {
                            try {
                                context.startActivity(Intent(intent).setPackage(pkg))
                                launched = true
                                break
                            } catch (_: ActivityNotFoundException) {
                            } catch (_: SecurityException) {
                            }
                        }
                        check(launched) { "No compatible YouTube app available" }
                        JSONObject()
                    }
                    "list" -> publicGrants(grants())
                    "save", "login" -> {
                        val label = command.getString("label").trim()
                        val url = origin(command.getString("url").trim())
                        val passwordSession = command.getString("type") == "login"
                        val token = if (passwordSession) {
                            val client = command.optString("client").trim()
                            val password = command.getString("password")
                            require((client.isEmpty() || client.matches(Regex("[a-zA-Z0-9_-]{1,64}"))) && password.length in 12..256)
                            val payload = JSONObject().put("password", password).apply {
                                if (client.isNotEmpty()) put("client", client)
                            }
                            val body = payload.toString().toRequestBody("application/json".toMediaType())
                            http.newCall(Request.Builder().url("$url/api/v1/login").post(body).build()).execute().use { response ->
                                check(response.isSuccessful)
                                JSONObject(response.body?.string().orEmpty()).getString("token")
                            }
                        } else command.getString("token").trim()
                        require(label.isNotEmpty() && label.length <= 100 && token.matches(Regex("[0-9a-fA-F]{64}")))
                        val all = grants()
                        val key = java.util.UUID.randomUUID().toString()
                        all.put(key, JSONObject().put("label", label).put("url", url).put("token", token)
                            .put("passwordSession", passwordSession))
                        save(all)
                        publicGrants(all)
                    }
                    "remove" -> {
                        val all = grants()
                        val removing = command.getString("grantId")
                        main.post { remote.removedGrant(removing) }
                        val target = all.optJSONObject(removing)
                        require(target == null || leases.values.none { it.grant.getString("token") == target.getString("token") })
                        if (target != null) {
                            val logout = request(target, "/api/v1/login").delete().build()
                            if (target.optBoolean("passwordSession")) {
                                http.newCall(logout).execute().use { check(it.isSuccessful || it.code == 401) { "Unable to sign out. Try again." } }
                            } else {
                                try { http.newCall(logout).execute().close() } catch (_: Exception) { }
                            }
                        }
                        portalHttpMedia.remove(removing)
                        all.remove(removing)
                        save(all)
                        publicGrants(all)
                    }
                    "request" -> {
                        val grantId = command.getString("grantId")
                        val grant = scopedGrant(command)
                        val path = command.getString("path")
                        require(!path.startsWith("/api/v1/remote/")) // Device secrets never enter the generic UI transport.
                        val builder = request(grant, path)
                        val method = command.getString("method")
                        require(method in setOf("GET", "POST", "PUT", "DELETE"))
                        val body = if (method == "POST" || method == "PUT")
                            command.getJSONObject("body").toString().toRequestBody("application/json".toMediaType()) else null
                        val adult = command.optString("adultSession")
                if (adult.isNotEmpty()) {
                    require(adult.matches(Regex("[a-f0-9]{64}"))) { "Invalid adult session" }
                    builder.header("X-Adult-Session", adult)
                }
                val idem = command.optString("idempotencyKey")
                        if (idem.isNotEmpty()) {
                            val remoteId = idem.removePrefix("remote:")
                            if (idem.startsWith("remote:")) {
                                require(RemoteProtocol.secret.matches(remoteId) &&
                                    ((method == "POST" && path == "/api/v1/playback" && remote.approved(remoteId)) ||
                                     (method == "PUT" && path.startsWith("/api/v1/playback/"))))
                            } else require(idem.matches(Regex("[a-zA-Z0-9_-]{1,128}")))
                            builder.header("Idempotency-Key", idem)
                        }
                        val call = http.newCall(builder.method(method, body).build())
                        if (cancellable) synchronized(reads) {
                            if (!reads.containsKey(id)) return@execute
                            reads[id] = call
                        }
                        call.execute().use { response ->
                            val raw = response.body?.string().orEmpty()
                            val parsed = try { JSONTokener(raw).nextValue() } catch (_: Exception) { JSONObject.NULL }
                            if (response.isSuccessful) {
                                if (method == "GET" && path == "/api/v1/portals" && parsed is JSONArray) {
                                    updatePortalPolicy(grantId, parsed)
                                } else if (method == "PUT" && path.startsWith("/api/v1/portals/") && parsed is JSONObject && parsed.optBoolean("active")) {
                                    portalHttpMedia[grantId] = parsed.optBoolean("allow_http_media")
                                } else if ((method == "POST" && path.startsWith("/api/v1/portals/") && path.endsWith("/connection")) ||
                                    (method == "DELETE" && path.startsWith("/api/v1/portals/") && !path.endsWith("/connection"))) {
                                    portalHttpMedia.remove(grantId)
                                }
                            }
                            if (response.isSuccessful && method == "POST" && path == "/api/v1/playback" && parsed is JSONObject) {
                                val url = parsed.getString("url")
                                if (url.startsWith("/api/v1/saved/stream/")) {
                                    require(url.matches(Regex("/api/v1/saved/stream/[a-zA-Z0-9_-]{1,64}/[a-f0-9]{64}")))
                                    parsed.put("url", grant.getString("url") + url)
                                }
                                leases[parsed.getString("id")] = Lease(grant, parsed)
                            }
                            if (method == "DELETE" && path.startsWith("/api/v1/playback/") && (response.isSuccessful || response.code == 404)) {
                                leases.remove(path.substringAfterLast('/'))
                            }
                            JSONObject().put("status", response.code).put("data", parsed)
                        }
                    }
                    "events" -> {
                        val grant = scopedGrant(command)
                        main.post {
                            if (!closed) {
                                disconnect()
                                delay = 1000
                                connectEvents(grant, reply, socketGeneration)
                            }
                        }
                        JSONObject()
                    }
                    "disconnect" -> {
                        main.post { disconnect() }
                        JSONObject()
                    }
                    else -> throw IllegalArgumentException()
                }
                send(reply, JSONObject().put("requestId", id).put("value", value))
            } catch (error: Exception) {
                // Exception text may contain a URL, credentials or request contents.
                val message = when (error) {
                    is java.net.SocketTimeoutException -> "Media Hub server did not respond in time. Retry shortly."
                    is java.net.UnknownHostException, is java.net.ConnectException -> "Cannot reach the Media Hub server. Check the connection."
                    is javax.net.ssl.SSLException -> "Cannot establish a trusted HTTPS connection to Media Hub."
                    is java.io.IOException -> "Connection to the Media Hub server failed. Retry shortly."
                    else -> "Media Hub operation failed."
                }
                send(reply, JSONObject().put("requestId", id).put("error", message))
            } finally {
                if (cancellable) synchronized(reads) { reads.remove(id) }
            }
        }
    }

    private fun receiveRemote(type: String, command: JSONObject, reply: JavaScriptReplyProxy) {
        val id = command.getString("requestId")
        if (type == "remoteReady") {
            executor.execute {
                try {
                    scopedGrant(command)
                    main.post { if (!closed) remote.ready(command, reply) }
                } catch (_: Exception) { send(reply, JSONObject().put("requestId", id).put("error", "Invalid remote connection scope")) }
            }
            return
        }
        if (type != "remoteEnable") {
            try { remote.receive(command, reply) }
            catch (_: Exception) { send(reply, JSONObject().put("requestId", id).put("error", "Remote operation failed")) }
            return
        }
        if (!remote.beginEnrollment(command)) {
            send(reply, JSONObject().put("requestId", id).put("error", "Remote control is already enabled or the connection is not ready"))
            return
        }
        executor.execute {
            try {
                val grant = scopedGrant(command)
                val profile = command.getLong("profileId")
                val name = command.getString("name").trim()
                require(profile > 0 && RemoteProtocol.label(name))
                val identity = context.getSharedPreferences("remote-installation-v1", Context.MODE_PRIVATE)
                val installation = identity.getString("id", null) ?: java.util.UUID.randomUUID().toString().also {
                    check(identity.edit().putString("id", it).commit())
                }
                val body = JSONObject().put("installation", installation).put("label", name).toString()
                    .toRequestBody("application/json".toMediaType())
                val enrollment = http.newCall(request(grant, "/api/v1/remote/devices").post(body).build()).execute().use {
                    check(it.isSuccessful)
                    JSONObject(it.body?.string().orEmpty())
                }
                require(enrollment.getLong("profile_id") == profile)
                val config = RemoteConfig.parse(JSONObject().put("origin", grant.getString("url"))
                    .put("device", enrollment.getString("client_id")).put("token", enrollment.getString("token"))
                    .put("name", name).put("grantRef", command.getString("grantId")).put("profile", profile)
                    .put("boot", command.optBoolean("boot")))
                val revoke = {
                    // Best-effort cleanup for a server enrollment whose local
                    // credential could not be installed. New devices have no agent grants.
                    http.newCall(Request.Builder().url(config.origin + "/api/v1/remote/devices")
                        .header("Authorization", "Bearer " + config.token).delete().build()).enqueue(object : okhttp3.Callback {
                        override fun onFailure(call: okhttp3.Call, e: java.io.IOException) {}
                        override fun onResponse(call: okhttp3.Call, response: Response) { response.close() }
                    })
                }
                main.post {
                    if (!closed) remote.enable(config, reply, id, revoke)
                    else revoke()
                }
            } catch (_: Exception) {
                main.post { remote.enrollmentFailed(reply, id, "Remote enrollment failed. Check server settings and trusted HTTPS.") }
            }
        }
    }

    private fun connectEvents(grant: JSONObject, reply: JavaScriptReplyProxy, generation: Int) {
        if (closed || generation != socketGeneration) return
        socket = http.newWebSocket(request(grant, "/api/v1/events").build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                main.post {
                    if (generation != socketGeneration || closed) return@post
                    delay = 1000
                    send(reply, JSONObject().put("event", JSONObject().put("topic", "resync")))
                }
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                main.post {
                    if (generation == socketGeneration && !closed) {
                        try { send(reply, JSONObject().put("event", JSONObject(text))) } catch (_: Exception) { }
                    }
                }
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                val unauthorized = response?.code in setOf(401, 403)
                response?.close()
                retry(grant, reply, generation, unauthorized)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                retry(grant, reply, generation, false)
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(code, null)
            }
        })
    }

    private fun retry(grant: JSONObject, reply: JavaScriptReplyProxy, generation: Int, unauthorized: Boolean) {
        main.post {
            if (closed || generation != socketGeneration) return@post
            send(reply, JSONObject().put("event", JSONObject().put("topic", if (unauthorized) "unauthorized" else "offline")))
            if (!unauthorized) {
                reconnect?.let { main.removeCallbacks(it) }
                reconnect = Runnable { connectEvents(grant, reply, generation) }.also { main.postDelayed(it, delay) }
                delay = (delay * 2).coerceAtMost(30_000)
            }
        }
    }

    fun disconnect() {
        socketGeneration++
        reconnect?.let { main.removeCallbacks(it) }
        reconnect = null
        socket?.cancel()
        socket = null
    }

    /** Null rejects the load. A valid lease returns the active portal's cleartext policy. */
    fun mediaPolicy(id: String, url: String, userAgent: String): Boolean? {
        val lease = leases[id] ?: return null
        val target = url.toHttpUrlOrNull() ?: return null
        val allowHttp = lease.media.optBoolean("allow_http_media")
        return allowHttp.takeIf {
            (target.isHttps || allowHttp) && target.username.isEmpty() && target.password.isEmpty() &&
                lease.media.getString("url") == url && lease.media.getString("user_agent") == userAgent
        }
    }

    fun artwork(uri: Uri): WebResourceResponse? = try {
        val grantId = uri.getQueryParameter("grant") ?: ""
        val grant = grants().getJSONObject(grantId)
        val source = uri.getQueryParameter("source")
        val channel = uri.getQueryParameter("channel")
        if (source == "local") {
            val kind = uri.getQueryParameter("kind") ?: ""
            require(kind in setOf("movie", "series", "season", "episode"))
            val id = uri.getQueryParameter("id") ?: ""
            require(id.isNotEmpty() && id.length <= 512)
            val role = uri.getQueryParameter("role") ?: "poster"
            require(role in setOf("poster", "backdrop", "thumb"))
            val profile = uri.getQueryParameter("profile")
            if (profile != null) grant.put("profileId", requireNotNull(profile.toLongOrNull()).also { require(it > 0) })
            val parameters = "source=local&kind=${Uri.encode(kind)}&id=${Uri.encode(id)}&role=${Uri.encode(role)}"
            http.newCall(request(grant, "/api/v1/artwork?$parameters").build()).execute().use { artworkResponse(it) }
        } else if (channel != null) {
            require(channel.isNotEmpty() && channel.length <= 512)
            val profile = uri.getQueryParameter("profile")
            if (profile != null) grant.put("profileId", requireNotNull(profile.toLongOrNull()).also { require(it > 0) })
            val parameters = "kind=live&id=${Uri.encode(channel)}&logo_only=true"
            http.newCall(request(grant, "/api/v1/artwork?$parameters").build()).execute().use { artworkResponse(it) }
        } else {
            val url = uri.getQueryParameter("url")?.takeIf { it.length <= 4096 }?.toHttpUrlOrNull()
            val allowHttp = portalHttpMedia[grantId] ?: run {
                http.newCall(request(grant, "/api/v1/portals").build()).execute().use { response ->
                    if (response.isSuccessful) {
                        val portals = runCatching { JSONTokener(response.body?.string().orEmpty()).nextValue() as? JSONArray }.getOrNull()
                        if (portals != null) updatePortalPolicy(grantId, portals)
                    }
                }
                portalHttpMedia[grantId] ?: false
            }
            if (url == null || (!url.isHttps && !allowHttp) ||
                url.username.isNotEmpty() || url.password.isNotEmpty()) null
            else if (!artworkPermits.tryAcquire(2, TimeUnit.SECONDS)) null
            else try { artworkHttp.newCall(Request.Builder().url(url).build()).execute().use { artworkResponse(it) } }
            finally { artworkPermits.release() }
        }
    } catch (_: Exception) {
        null
    }

    private fun artworkResponse(response: Response): WebResourceResponse? {
        val body = response.body ?: return null
        val mime = artworkMime(response) ?: return null
        if (!response.isSuccessful || mime !in artworkTypes) return null
        val source = body.source()
        if (source.request(2 * 1024 * 1024 + 1L)) return null
        return WebResourceResponse(mime, null, 200, "OK", mapOf(
            "Cache-Control" to "private, max-age=600",
            "X-Content-Type-Options" to "nosniff",
            "Content-Security-Policy" to "default-src 'none'; style-src 'unsafe-inline'; sandbox"
        ), ByteArrayInputStream(source.readByteArray()))
    }

    // Queued behind any in-flight creation so a lost renderer cannot strand a lease.
    fun releaseAll() {
        if (executor.isShutdown) return
        executor.execute {
            for ((id, lease) in leases.entries) {
                try {
                    http.newCall(request(lease.grant, "/api/v1/playback/$id").delete().build()).execute().use { response ->
                        if (response.isSuccessful || response.code == 404) leases.remove(id, lease)
                    }
                } catch (_: Exception) {
                    // The server's inactivity timeout is the fallback.
                }
            }
        }
    }

    fun close() {
        if (closed) return
        closed = true
        disconnect()
        releaseAll()
        synchronized(reads) {
            reads.values.forEach { it?.cancel() }
            reads.clear()
        }
        cachedReads.shutdownNow()
        metadataReads.shutdownNow()
        archiveReads.shutdownNow()
        upstreamWrites.shutdownNow()
        youtubeRequests.shutdownNow()
        localActions.shutdownNow()
        eventActions.shutdownNow()
        executor.shutdown()
        runCatching { artworkDisk.close() }
    }

    private companion object {
        val artworkTypes = setOf("image/jpeg", "image/png", "image/gif", "image/webp", "image/avif", "image/bmp", "image/svg+xml")
        fun artworkMime(response: Response): String? = response.body?.contentType()?.let { "${it.type}/${it.subtype}" }

        val cachedPaths = setOf("/api/v1/health", "/api/v1/portals", "/api/v1/profiles", "/api/v1/categories",
            "/api/v1/catalog", "/api/v1/catalog/index", "/api/v1/catalog/status", "/api/v1/catalog/counts", "/api/v1/live/adjacent", "/api/v1/search", "/api/v1/history", "/api/v1/watch", "/api/v1/youtube/status",
            "/api/v1/favorites", "/api/v1/catchup/channels", "/api/v1/catchup/refresh", "/api/v1/transfers", "/api/v1/capabilities")
    }
}

private val cancellablePaths = setOf(
    "/api/v1/catalog", "/api/v1/catalog/index", "/api/v1/catalog/status", "/api/v1/catalog/items",
    "/api/v1/favorites", "/api/v1/search", "/api/v1/catchup/channels"
)
internal fun cancellableRead(path: String) =
    path in cancellablePaths || path.startsWith("/api/v1/catalog/sync/")
