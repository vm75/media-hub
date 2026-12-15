package top.aalay.mediahub

import android.app.Activity
import android.graphics.Rect
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.View
import android.widget.FrameLayout
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import androidx.core.view.doOnPreDraw
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewFeature
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import kotlin.math.roundToInt

@UnstableApi
internal class TvPlayer(private val activity: Activity, private val video: PlayerView, private val root: FrameLayout,
                        private val mediaPolicy: (String, String, String) -> Boolean?) {
    private val engine = lazy(LazyThreadSafetyMode.NONE) {
        ExoPlayer.Builder(activity)
            .setAudioAttributes(AudioAttributes.DEFAULT, true)
            .setHandleAudioBecomingNoisy(true)
            .build()
            .also { instance ->
                video.player = instance
                instance.addListener(object : Player.Listener {
                    override fun onEvents(player: Player, events: Player.Events) {
                        if (events.contains(Player.EVENT_RENDERED_FIRST_FRAME)) renderedFrame = true
                        publish()
                    }
                })
            }
    }
    private val player by engine
    private val handler = Handler(Looper.getMainLooper())
    private var generation = 0L
    private var reply: JavaScriptReplyProxy? = null
    private var active = false
    private var resumed = false
    private var resumePlayback = false
    private var muted = false
    private var volume = 1f
    private var aspect = "fit"
    private var bounds: JSONObject? = null
    private var surfaceClipPending = false
    private var closed = false
    private var lastState: String? = null
    private var liveSource: JSONObject? = null
    private var fallback: TvLiveFallback? = null
    private var bufferingSince: Long? = null
    private var renderedFrame = false
    private val tick = object : Runnable {
        override fun run() {
            publish()
            handler.postDelayed(this, 500)
        }
    }

    init {
        video.descendantFocusability = FrameLayout.FOCUS_BLOCK_DESCENDANTS
        root.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> applyBounds() }
        video.videoSurfaceView?.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> updateSurfaceClip() }
    }

    fun receive(command: JSONObject, channel: JavaScriptReplyProxy) {
        try {
            val id = command.getLong("generation")
            val type = command.getString("type")
            if (type == "load" && id > generation) {
                generation = id
                reply = channel
                load(command.getJSONObject("media"))
            } else if (active && id == generation) {
                execute(type, command)
            }
        } catch (_: JSONException) {
            if (active) publish("Invalid player command")
        } catch (_: IllegalArgumentException) {
            if (active) publish("Unsupported media or player command")
        }
    }

    private fun load(media: JSONObject) {
        active = false
        clearFallback()
        if (engine.isInitialized()) {
            player.stop()
            player.clearMediaItems()
        }
        bounds = null
        applyBounds()
        active = true
        lastState = null
        renderedFrame = false
        val serverLease = media.optBoolean("serverLease")
        val url = media.getString("url")
        val userAgent = media.optString("userAgent")
        val allowHttp = if (serverLease) requireNotNull(mediaPolicy(media.getString("id"), url, userAgent)) else false
        val uri = if (serverLease) Uri.parse(url) else checkedUri(url)
        // libVLC follows playlist URLs and redirects internally. Only use it
        // when the active portal explicitly permits cleartext provider media.
        if (serverLease && !media.optBoolean("onDemand", true) && allowHttp) liveSource = media
        val item = MediaItem.Builder().setUri(uri).setMediaId(generation.toString())
        if (media.getString("kind") == "hls") item.setMimeType(MimeTypes.APPLICATION_M3U8)
        val subtitles = media.optJSONArray("subtitles") ?: JSONArray()
        item.setSubtitleConfigurations((0 until subtitles.length()).map { index ->
            val track = subtitles.getJSONObject(index)
            MediaItem.SubtitleConfiguration.Builder(checkedUri(track.getString("url")))
                .setMimeType(MimeTypes.TEXT_VTT)
                .setLabel(track.getString("label"))
                .setLanguage(track.getString("language"))
                .build()
        })
        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
            .clearOverrides().setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build()
        player.repeatMode = if (media.optBoolean("loop")) Player.REPEAT_MODE_ONE else Player.REPEAT_MODE_OFF
        player.setPlaybackSpeed(1f)
        aspect = "fit"
        video.resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
        video.subtitleView?.setBottomPaddingFraction(.12f)
        val start = media.optLong("resumeMs").coerceAtLeast(0)
        if (serverLease) {
            val http = DefaultHttpDataSource.Factory().setUserAgent(userAgent).setAllowCrossProtocolRedirects(allowHttp)
            if (media.optBoolean("onDemand") && media.getString("kind") == "progressive") {
                // Match the STBEmu VOD byte request at offset zero. Media3 supplies Range for subsequent seeks.
                http.setDefaultRequestProperties(mapOf("Accept-Encoding" to "identity", "Icy-MetaData" to "1", "Range" to "bytes=0-"))
            }
            val source = DefaultMediaSourceFactory(DefaultDataSource.Factory(activity, http)).createMediaSource(item.build())
            player.setMediaSource(source, start)
        } else player.setMediaItem(item.build(), start)
        player.prepare()
        setPlaying(true)
        if (resumed) {
            handler.removeCallbacks(tick)
            handler.postDelayed(tick, 500)
        }
        publish()
    }

    private fun checkedUri(url: String): Uri {
        require(url in allowedFixtures)
        return Uri.parse(url)
    }

    private fun execute(type: String, command: JSONObject) {
        fallback?.let { compatibility ->
            when (type) {
                "stop", "dispose" -> stop()
                "play" -> setPlaying(true)
                "pause" -> setPlaying(false)
                "setVolume" -> {
                    volume = command.getDouble("value").toFloat().coerceIn(0f, 1f)
                    compatibility.volume(if (muted) 0f else volume)
                }
                "setMute" -> {
                    muted = command.getBoolean("value")
                    compatibility.volume(if (muted) 0f else volume)
                }
                "setAspect" -> {
                    aspect = command.getString("value")
                    compatibility.aspect(aspect)
                }
                "selectAudioTrack" -> command.optString("id").toIntOrNull()?.let(compatibility::selectAudio)
                "setVideoBounds" -> {
                    bounds = command.optJSONObject("bounds")
                    applyBounds()
                }
            }
            publish()
            return
        }
        when (type) {
            "stop", "dispose" -> stop()
            "useAndroidCompatibility" -> if (startFallback()) return
            "play" -> {
                if (player.playbackState == Player.STATE_ENDED) player.seekToDefaultPosition()
                setPlaying(true)
            }
            "pause" -> setPlaying(false)
            "retry" -> {
                player.prepare()
                setPlaying(true)
            }
            "seekTo", "seekBy" -> {
                if (!player.isCurrentMediaItemSeekable) return
                val delta = command.getLong("value")
                val position = if (type == "seekTo") delta else player.currentPosition + delta
                player.seekTo(position.coerceIn(0, player.duration.takeIf { it > 0 } ?: Long.MAX_VALUE))
            }
            "setRate" -> player.setPlaybackSpeed(command.getDouble("value").toFloat().coerceIn(.5f, 2f))
            "setVolume" -> {
                volume = command.getDouble("value").toFloat().coerceIn(0f, 1f)
                player.volume = if (muted) 0f else volume
            }
            "setMute" -> {
                muted = command.getBoolean("value")
                player.volume = if (muted) 0f else volume
            }
            "selectAudioTrack" -> selectTrack(C.TRACK_TYPE_AUDIO, command)
            "selectSubtitleTrack" -> selectTrack(C.TRACK_TYPE_TEXT, command)
            "setAspect" -> {
                aspect = command.getString("value")
                video.resizeMode = when (aspect) {
                    "zoom" -> AspectRatioFrameLayout.RESIZE_MODE_ZOOM
                    "fill" -> AspectRatioFrameLayout.RESIZE_MODE_FILL
                    else -> AspectRatioFrameLayout.RESIZE_MODE_FIT
                }
            }
            // Leave room for the controls while the same surface receives its new bounds.
            "setFullscreen" -> video.subtitleView?.setBottomPaddingFraction(
                if (command.getBoolean("value")) .25f else .12f
            )
            "setVideoBounds" -> {
                bounds = command.optJSONObject("bounds")
                applyBounds()
            }
        }
        publish()
    }

    private fun selectTrack(type: Int, command: JSONObject) {
        val builder = player.trackSelectionParameters.buildUpon().clearOverridesOfType(type)
        val id = command.optString("id").takeUnless { command.isNull("id") }
        if (id == null) {
            builder.setTrackTypeDisabled(type, type == C.TRACK_TYPE_TEXT)
        } else {
            val track = tracks(type).firstOrNull { it.id == id } ?: return
            builder.setTrackTypeDisabled(type, false)
            builder.setOverrideForType(TrackSelectionOverride(track.group.mediaTrackGroup, track.index))
        }
        player.trackSelectionParameters = builder.build()
    }

    private data class Track(val id: String, val group: Tracks.Group, val index: Int)

    private fun tracks(type: Int) = player.currentTracks.groups.flatMapIndexed { i, group ->
        if (group.type != type) emptyList()
        else (0 until group.length).filter(group::isTrackSupported).map { Track("$i:$it", group, it) }
    }

    private fun trackInfo(type: Int): JSONArray = JSONArray().apply {
        tracks(type).forEachIndexed { i, track ->
            val format = track.group.getTrackFormat(track.index)
            val language = format.language?.takeUnless { it == "und" }?.let {
                java.util.Locale.forLanguageTag(it).getDisplayLanguage(java.util.Locale.ENGLISH)
            }
            put(JSONObject().put("id", track.id).put("label", format.label ?: language ?: "Track ${i + 1}")
                .put("selected", track.group.isTrackSelected(track.index)))
        }
    }

    private fun applyBounds() {
        val surfaceView = fallback?.view ?: video
        val frame = bounds
        if (!active || frame == null) {
            surfaceView.visibility = View.INVISIBLE
            surfaceView.clipBounds = null
            video.videoSurfaceView?.clipBounds = null
            return
        }
        val scale = frame.optDouble("pixelRatio", 1.0).coerceIn(.25, 8.0)
        fun px(name: String): Int = (frame.optDouble(name, 0.0) * scale).coerceIn(-20000.0, 20000.0).roundToInt()
        val x = px("x")
        val y = px("y")
        val width = px("width")
        val height = px("height")
        val clipX = px("clipX")
        val clipY = px("clipY")
        val visible = Rect(clipX, clipY, clipX + px("clipWidth"), clipY + px("clipHeight"))
        if (width <= 0 || height <= 0 || !visible.intersect(0, 0, root.width, root.height) ||
            !visible.intersect(x, y, x + width, y + height)) {
            surfaceView.visibility = View.INVISIBLE
            return
        }
        val layout = surfaceView.layoutParams as FrameLayout.LayoutParams
        if (layout.width != width || layout.height != height || layout.leftMargin != x || layout.topMargin != y) {
            layout.width = width
            layout.height = height
            layout.leftMargin = x
            layout.topMargin = y
            surfaceView.layoutParams = layout
        }
        visible.offset(-x, -y)
        surfaceView.clipBounds = visible
        surfaceView.visibility = View.VISIBLE
        if (fallback == null) updateSurfaceClip()
    }

    private fun updateSurfaceClip() {
        val surface = video.videoSurfaceView ?: return
        if (surfaceClipPending || video.visibility != View.VISIBLE) return
        surfaceClipPending = true
        video.doOnPreDraw {
            surfaceClipPending = false
            val visible = video.clipBounds ?: return@doOnPreDraw
            if (video.visibility != View.VISIBLE || surface.width <= 0 || surface.height <= 0) return@doOnPreDraw
            // Media3 can lay out its surface again when the decoded video's aspect ratio becomes known.
            val playerLocation = IntArray(2).also(video::getLocationInWindow)
            val surfaceLocation = IntArray(2).also(surface::getLocationInWindow)
            visible.offset(playerLocation[0] - surfaceLocation[0], playerLocation[1] - surfaceLocation[1])
            val surfaceBounds = Rect(0, 0, surface.width, surface.height)
            surface.clipBounds = if (visible.contains(surfaceBounds)) null else visible.apply {
                if (!intersect(surfaceBounds)) setEmpty()
            }
        }
    }

    private fun setPlaying(value: Boolean) {
        resumePlayback = value
        fallback?.let { it.play(resumed && value); return }
        player.playWhenReady = resumed && value
    }

    fun foreground(allowResume: Boolean = true) {
        resumed = true
        if (active) {
            setPlaying(allowResume && resumePlayback)
            handler.removeCallbacks(tick)
            handler.post(tick)
        }
    }

    fun background() {
        resumed = false
        bufferingSince = null
        fallback?.play(false)
        if (engine.isInitialized()) player.pause()
        handler.removeCallbacks(tick)
    }

    private fun publish(commandError: String? = null) {
        if (!active) return
        fallback?.let {
            val state = it.state(resumed && resumePlayback, muted, aspect)
            root.keepScreenOn = state.optString("status") == "playing"
            emit(state)
            return
        }
        val playbackError = player.playerError
        val now = SystemClock.elapsedRealtime()
        val waitingForPicture = !renderedFrame && player.isPlaying &&
            player.currentTracks.containsType(C.TRACK_TYPE_VIDEO)
        if (resumed && resumePlayback && (player.playbackState == Player.STATE_BUFFERING || waitingForPicture)) {
            if (bufferingSince == null) bufferingSince = now
        } else {
            bufferingSince = null
        }
        val decoderFailure = when (playbackError?.errorCode) {
            PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
            PlaybackException.ERROR_CODE_DECODER_QUERY_FAILED,
            PlaybackException.ERROR_CODE_DECODING_FAILED,
            PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES,
            PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED -> true
            else -> false
        }
        if (commandError == null && resumed && resumePlayback &&
            (decoderFailure || bufferingSince?.let { now - it >= LIVE_FALLBACK_DELAY_MS } == true) &&
            startFallback()) return

        val error = commandError ?: playbackError?.let(::messageFor)
        root.keepScreenOn = player.isPlaying
        val status = when {
            error != null -> "error"
            player.playbackState == Player.STATE_BUFFERING -> "buffering"
            player.playbackState == Player.STATE_ENDED -> "ended"
            player.isPlaying -> "playing"
            player.playbackState == Player.STATE_READY -> if (player.playWhenReady) "ready" else "paused"
            else -> "loading"
        }
        emit(JSONObject()
            .put("canUseAndroidCompatibility", liveSource != null && error == null)
            .put("status", status)
            .put("positionMs", player.currentPosition.coerceAtLeast(0))
            .put("durationMs", player.duration.coerceAtLeast(0))
            .put("bufferedMs", player.bufferedPosition.coerceAtLeast(0))
            .put("seekable", player.isCurrentMediaItemSeekable)
            .put("seekableRange", if (player.isCurrentMediaItemSeekable && player.duration > 0)
                JSONObject().put("startMs", 0).put("endMs", player.duration) else null)
            .put("playWhenReady", player.playWhenReady)
            .put("audio", trackInfo(C.TRACK_TYPE_AUDIO))
            .put("subtitles", trackInfo(C.TRACK_TYPE_TEXT))
            .put("muted", muted)
            .put("rate", player.playbackParameters.speed)
            .put("aspect", aspect)
            .put("error", error))
    }

    private fun startFallback(): Boolean {
        val source = liveSource ?: return false
        liveSource = null
        val url = source.getString("url")
        val userAgent = source.getString("userAgent")
        if (mediaPolicy(source.getString("id"), url, userAgent) != true) return false
        try {
            val compatibility = TvLiveFallback(activity, userAgent)
            fallback = compatibility
            player.stop()
            player.clearMediaItems()
            video.visibility = View.INVISIBLE
            root.addView(compatibility.view, root.indexOfChild(video) + 1, FrameLayout.LayoutParams(1, 1))
            applyBounds()
            compatibility.open(Uri.parse(url)) { if (active && fallback === compatibility) publish() }
            compatibility.volume(if (muted) 0f else volume)
            compatibility.aspect(aspect)
            compatibility.play(resumed && resumePlayback)
            publish()
        } catch (_: RuntimeException) {
            failFallback()
        } catch (_: LinkageError) {
            failFallback()
        }
        return true
    }

    private fun failFallback() {
        clearFallback()
        root.keepScreenOn = false
        handler.removeCallbacks(tick)
        publish("Android compatibility playback could not start. Try another channel or retry.")
    }

    private fun clearFallback() {
        liveSource = null
        bufferingSince = null
        val previous = fallback
        fallback = null
        previous?.close()
    }

    private fun messageFor(error: PlaybackException): String = when (error.errorCode) {
        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "Network interrupted. Check the connection and retry."
        PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> {
            val response = generateSequence(error.cause) { it.cause }
                .filterIsInstance<HttpDataSource.InvalidResponseCodeException>().firstOrNull()
            if (response == null) "The media server rejected the stream request."
            else "The media server returned HTTP ${response.responseCode}."
        }
        else -> "Playback failed (${error.errorCodeName})."
    }

    private fun emit(state: JSONObject) {
        val value = JSONObject().put("generation", generation).put("state", state).toString()
        if (value == lastState) return
        lastState = value
        if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) reply?.postMessage(value)
    }

    private fun stop() {
        active = false
        clearFallback()
        resumePlayback = false
        bounds = null
        applyBounds()
        handler.removeCallbacks(tick)
        if (!engine.isInitialized()) return
        player.stop()
        player.clearMediaItems()
        root.keepScreenOn = false
        emit(JSONObject().put("status", "released").put("positionMs", 0).put("durationMs", 0)
            .put("seekable", false).put("playWhenReady", false).put("bufferedMs", 0).put("audio", JSONArray())
            .put("subtitles", JSONArray()).put("muted", muted).put("rate", 1).put("aspect", aspect))
    }

    fun resetPage() {
        reply = null
        stop()
        generation = 0
    }

    fun close() {
        if (closed) return
        closed = true
        active = false
        clearFallback()
        reply = null
        handler.removeCallbacksAndMessages(null)
        if (engine.isInitialized()) {
            video.player = null
            player.release()
        }
    }

    private companion object {
        const val LIVE_FALLBACK_DELAY_MS = 8_000L
        val allowedFixtures = setOf(
            "asset:///media/sample.mp4", "asset:///media/sample-4k.mp4", "asset:///media/sample.m3u8", "asset:///media/sample.ts",
            "asset:///media/en.vtt", "asset:///media/es.vtt",
            "https://storage.googleapis.com/shaka-demo-assets/angel-one-hls/hls.m3u8"
        )
    }
}
