package top.aalay.mediahub

import android.content.Context
import android.net.Uri
import android.util.Log
import android.view.View
import org.json.JSONArray
import org.json.JSONObject
import org.videolan.libvlc.LibVLC
import org.videolan.libvlc.Media
import org.videolan.libvlc.MediaPlayer
import org.videolan.libvlc.util.VLCVideoLayout

internal class TvLiveFallback(context: Context, private val userAgent: String) {
    val view = VLCVideoLayout(context).apply {
        visibility = View.INVISIBLE
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        descendantFocusability = VLCVideoLayout.FOCUS_BLOCK_DESCENDANTS
        setBackgroundColor(android.graphics.Color.BLACK)
    }
    private val library = LibVLC(context, arrayListOf("--deinterlace=1", "--deinterlace-mode=yadif"))
    private val player = try {
        library.setUserAgent("Media Hub", userAgent)
        MediaPlayer(library)
    } catch (error: RuntimeException) {
        library.release()
        throw error
    }
    private var status = "loading"
    private var error: String? = null

    fun open(uri: Uri, changed: () -> Unit) {
        player.setUseOrientationFromBounds(true)
        player.attachViews(view, null, false, true)
        player.setEventListener { event ->
            when (event.type) {
                MediaPlayer.Event.Buffering -> status = if (event.buffering >= 100 && player.isPlaying) "playing" else "buffering"
                MediaPlayer.Event.Playing -> status = "playing"
                MediaPlayer.Event.Paused -> status = "paused"
                MediaPlayer.Event.EndReached -> status = "ended"
                MediaPlayer.Event.EncounteredError -> {
                    status = "error"
                    error = "Android compatibility playback failed. Try another channel or retry."
                }
                else -> return@setEventListener
            }
            changed()
        }
        val media = Media(library, uri)
        try {
            media.setHWDecoderEnabled(false, false)
            media.addOption(":http-user-agent=$userAgent")
            player.media = media
        } finally {
            media.release()
        }
    }

    fun play(enabled: Boolean) {
        if (enabled) player.play() else player.pause()
    }

    fun volume(value: Float) {
        player.setVolume((value * 100).toInt())
    }

    fun aspect(value: String) {
        player.setVideoScale(when (value) {
            "zoom" -> MediaPlayer.ScaleType.SURFACE_FIT_SCREEN
            "fill" -> MediaPlayer.ScaleType.SURFACE_FILL
            else -> MediaPlayer.ScaleType.SURFACE_BEST_FIT
        })
    }

    fun selectAudio(track: Int) {
        player.setAudioTrack(track)
    }

    fun state(playing: Boolean, muted: Boolean, aspect: String) = JSONObject()
        .put("status", status)
        .put("positionMs", player.time.coerceAtLeast(0))
        .put("durationMs", 0)
        .put("bufferedMs", 0)
        .put("seekable", false)
        .put("playWhenReady", playing)
        .put("audio", JSONArray().apply {
            player.audioTracks.orEmpty().filter { it.id >= 0 }.forEach {
                put(JSONObject().put("id", it.id.toString()).put("label", it.name)
                    .put("selected", it.id == player.audioTrack))
            }
        })
        .put("subtitles", JSONArray())
        .put("muted", muted)
        .put("aspect", aspect)
        .put("rate", 1)
        .put("error", error)
        .put("androidCompatibility", true)

    fun close() {
        player.setEventListener(null)
        // Report frames handed to the video output separately from decode.
        // No stream addresses, account information or track metadata are logged.
        val media = player.media
        if (media != null) {
            try {
                media.stats?.let {
                    Log.i("MediaHubPlayback", "libVLC session decodedVideo=${it.decodedVideo} " +
                        "displayedPictures=${it.displayedPictures} lostPictures=${it.lostPictures} audioBuffers=${it.playedAbuffers}")
                }
            } finally {
                media.release()
            }
        }
        player.stop()
        player.release()
        library.release()
        (view.parent as? android.view.ViewGroup)?.removeView(view)
    }
}
