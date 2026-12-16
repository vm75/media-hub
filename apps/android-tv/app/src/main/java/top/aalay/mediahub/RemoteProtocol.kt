package top.aalay.mediahub

import org.json.JSONObject

/** Shared, bounded v1 message validation; no player or Android UI dependency. */
internal object RemoteProtocol {
    val secret = Regex("[a-f0-9]{64}")
    val installation = Regex("[a-fA-F0-9-]{36}")
    val control = setOf("pause", "resume", "stop", "mute", "unmute", "seek")
    val actions = control + "play"
    const val MAX_FRAME = 64 * 1024
    fun identifier(value: String): Boolean = value.isNotEmpty() && value.length <= 512 && value.none { it.isISOControl() }
    fun label(value: String): Boolean = value.isNotBlank() && value.length <= 128 && value.none { it.isISOControl() }
    fun keys(value: JSONObject, allowed: Set<String>): Boolean = value.keys().asSequence().all { it in allowed }

    data class Command(val id: String, val scope: String, val action: String, val payload: JSONObject,
                       val ackAt: Long, var expires: Long, var approved: Boolean = false, var claimed: Boolean = false)

    fun command(value: JSONObject, scope: String, now: Long): Command? = runCatching {
        require(value.getInt("v") == 1 && value.getString("type") == "command")
        require(keys(value, setOf("v", "type", "scope_id", "request_id", "action", "payload")))
        val id = value.getString("request_id")
        val action = value.getString("action")
        require(secret.matches(id) && value.getString("scope_id") == scope && action in actions)
        val payload = value.getJSONObject("payload")
        if (action == "play") {
            val kind = payload.getString("kind")
            require(kind in setOf("movie", "series") && identifier(payload.getString("id")) &&
                payload.getString("start") in setOf("resume", "beginning"))
            require(keys(payload, if (kind == "series") setOf("kind", "id", "start", "season", "episode", "title")
                else setOf("kind", "id", "start", "title")))
            if (kind == "series") require(identifier(payload.getString("season")) && identifier(payload.getString("episode")))
            if (payload.has("title")) require(payload.getString("title").length <= 1024)
        } else {
            require(payload.getLong("playback_generation") >= 0)
            require(keys(payload, if (action == "seek") setOf("playback_generation", "position_ms")
                else setOf("playback_generation")))
            if (action == "seek") require(payload.getLong("position_ms") in 0..86_400_000L)
        }
        Command(id, scope, action, JSONObject(payload.toString()), now, now + if (action == "play") 45_000 else 5_000)
    }.getOrNull()

    /** ACK time, not execute receipt time, anchors the conservative deadline. */
    fun approve(command: Command, value: JSONObject, now: Long): Boolean = runCatching {
        require(!command.approved && value.getInt("v") == 1 && value.getString("type") == "execute" &&
            value.getString("request_id") == command.id && value.getString("scope_id") == command.scope)
        val remaining = value.getLong("remaining_ms")
        require(remaining in 1L..(if (command.action == "play") 45_000L else 5_000L))
        command.expires = minOf(command.expires, command.ackAt + remaining)
        require(now < command.expires)
        command.approved = true
        true
    }.getOrDefault(false)

    fun claim(command: Command, now: Long): Boolean {
        if (!command.approved || command.claimed || now >= command.expires) return false
        command.claimed = true
        return true
    }
}

/** Private same-UID Messenger protocol. Never exposed to WebView or external Intents. */
internal object RemoteIpc {
    const val ENROLL = 1
    const val HELLO = 2
    const val STATE = 3
    const val RESULT = 4
    const val SUSPEND = 5
    const val GONE = 6
    const val DISABLE = 7
    const val RENAME = 8
    const val ROTATE = 9
    const val BOOT = 10
    const val CLEANUP = 11
    const val STATUS = 20
    const val DELIVER = 21
    const val CANCEL = 22
    const val RESPONSE = 23
}
