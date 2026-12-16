package top.aalay.mediahub

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TvServerTest {
    @Test fun supersededWindowsCanCancelWithoutCancelingPlayback() {
        assertTrue(cancellableRead("/api/v1/search"))
        assertTrue(cancellableRead("/api/v1/catchup/channels"))
        assertTrue(cancellableRead("/api/v1/catalog/items"))
        assertFalse(cancellableRead("/api/v1/playback"))
    }
}
