package top.aalay.mediahub

import android.view.KeyEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TvRemoteKeysTest {
    @Test fun transportKeys() {
        assertEquals("MediaPlayPause", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE))
        assertEquals("MediaPlay", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_PLAY))
        assertEquals("MediaPause", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_PAUSE))
        assertEquals("MediaTrackPrevious", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_PREVIOUS))
        assertEquals("MediaTrackNext", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_NEXT))
        assertEquals("MediaRewind", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_REWIND))
        assertEquals("MediaFastForward", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_FAST_FORWARD))
        assertEquals("MediaRewind", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_SKIP_BACKWARD))
        assertEquals("MediaFastForward", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_SKIP_FORWARD))
    }

    @Test fun colorKeysAndUnaffectedNavigation() {
        assertEquals("ColorF0Red", tvRemoteKey(KeyEvent.KEYCODE_PROG_RED))
        assertEquals("ColorF1Green", tvRemoteKey(KeyEvent.KEYCODE_PROG_GREEN))
        assertEquals("ColorF2Yellow", tvRemoteKey(KeyEvent.KEYCODE_PROG_YELLOW))
        assertEquals("ColorF3Blue", tvRemoteKey(KeyEvent.KEYCODE_PROG_BLUE))
        assertEquals("ColorF0Red", tvRemoteKey(KeyEvent.KEYCODE_MEDIA_RECORD))
        assertEquals("ColorF3Blue", tvRemoteKey(KeyEvent.KEYCODE_INFO))
        assertNull(tvRemoteKey(KeyEvent.KEYCODE_DPAD_CENTER))
        assertNull(tvRemoteKey(KeyEvent.KEYCODE_DPAD_LEFT))
        assertNull(tvRemoteKey(KeyEvent.KEYCODE_BACK))
    }
}
