package top.aalay.mediahub

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class RemoteProtocolTest {
    private val id = "a".repeat(64)
    private val scope = "b".repeat(64)
    private fun command(action: String = "play", payload: JSONObject = JSONObject("""{"kind":"movie","id":"7","start":"resume"}""")) =
        JSONObject().put("v", 1).put("type", "command").put("scope_id", scope).put("request_id", id)
            .put("action", action).put("payload", payload)
    private fun execute(remaining: Long) = JSONObject().put("v", 1).put("type", "execute").put("scope_id", scope)
        .put("request_id", id).put("remaining_ms", remaining)

    @Test fun ackDoesNotAuthorizeAndExecuteCanOnlyBeClaimedOnce() {
        val c = requireNotNull(RemoteProtocol.command(command(), scope, 1000))
        assertFalse(RemoteProtocol.claim(c, 1001))
        assertTrue(RemoteProtocol.approve(c, execute(5000), 1200))
        assertEquals(6000L, c.expires)
        assertTrue(RemoteProtocol.claim(c, 1300))
        assertFalse(RemoteProtocol.claim(c, 1301))
        assertFalse(RemoteProtocol.approve(c, execute(5000), 1302))
    }
    @Test fun lateAndWrongScopeApprovalsAreRejected() {
        val c = requireNotNull(RemoteProtocol.command(command(), scope, 1000))
        assertFalse(RemoteProtocol.approve(c, execute(100).put("scope_id", "other"), 1001))
        assertFalse(RemoteProtocol.approve(c, execute(100), 1100))
        assertFalse(RemoteProtocol.claim(c, 1101))
        assertNull(RemoteProtocol.command(command(), "other", 1000))
    }
    @Test fun missingCredentialRecoversDisabledStateAndPreservesRevocationId() {
        val stale = JSONObject().put("enabled", true).put("connected", true)
            .put("boot", true).put("deviceId", id)
        val recovered = RemoteStore.reconcileStatus(stale, false)
        assertFalse(recovered.getBoolean("enabled"))
        assertFalse(recovered.getBoolean("connected"))
        assertFalse(recovered.getBoolean("boot"))
        assertEquals(id, recovered.getJSONArray("pendingRevocations").getString(0))
        assertEquals(1, RemoteStore.reconcileStatus(recovered, false).getJSONArray("pendingRevocations").length())
    }
    @Test fun deadListenerWithCredentialRemainsOptedInButDisconnected() {
        val stale = JSONObject().put("enabled", true).put("connected", true).put("revoking", true)
        val recovered = RemoteStore.reconcileStatus(stale, true)
        assertTrue(recovered.getBoolean("enabled"))
        assertFalse(recovered.getBoolean("connected"))
        assertFalse(recovered.getBoolean("revoking"))
    }
    @Test fun invalidPayloadsDoNotCrossIpc() {
        assertNull(RemoteProtocol.command(command().put("url", "https://example.test"), scope, 0))
        assertNull(RemoteProtocol.command(command(payload=JSONObject("""{"kind":"movie","id":"7","start":"resume","url":"x"}""")), scope, 0))
        assertNull(RemoteProtocol.command(command("seek", JSONObject("""{"playback_generation":1,"position_ms":-1}""")), scope, 0))
        assertNull(RemoteProtocol.command(command("resume", JSONObject("""{"playback_generation":-1}""")), scope, 0))
    }
}
