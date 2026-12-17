package top.aalay.mediahub

import android.view.KeyEvent

/** Explicit translation: WebView/remote vendors do not consistently expose media keys as DOM events. */
internal fun tvRemoteKey(code: Int): String? = when (code) {
    KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> "MediaPlayPause"
    KeyEvent.KEYCODE_MEDIA_PLAY -> "MediaPlay"
    KeyEvent.KEYCODE_MEDIA_PAUSE -> "MediaPause"
    KeyEvent.KEYCODE_MEDIA_PREVIOUS -> "MediaTrackPrevious"
    KeyEvent.KEYCODE_MEDIA_NEXT -> "MediaTrackNext"
    KeyEvent.KEYCODE_MEDIA_REWIND, KeyEvent.KEYCODE_MEDIA_SKIP_BACKWARD -> "MediaRewind"
    KeyEvent.KEYCODE_MEDIA_FAST_FORWARD, KeyEvent.KEYCODE_MEDIA_SKIP_FORWARD -> "MediaFastForward"
    KeyEvent.KEYCODE_PROG_RED, KeyEvent.KEYCODE_MEDIA_RECORD -> "ColorF0Red"
    KeyEvent.KEYCODE_PROG_GREEN -> "ColorF1Green"
    KeyEvent.KEYCODE_PROG_YELLOW -> "ColorF2Yellow"
    KeyEvent.KEYCODE_PROG_BLUE, KeyEvent.KEYCODE_INFO -> "ColorF3Blue"
    else -> null
}
