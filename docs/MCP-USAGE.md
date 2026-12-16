# Media Hub MCP — bearer authentication quick start

For local assistants (Hermes, OpenJarvis, OpenClaw), Open WebUI with Ollama, and custom scripts. No OAuth server or browser sign-in is required.

**Status:** Configuration examples follow the clients' upstream documentation. A real Codex CLI client has passed bearer-authenticated Streamable HTTP initialization, discovery, cached search, observed playback, pause and resume against the public HTTPS/Nginx endpoint `https://iptv.aalay.top/mcp`. The official Python MCP SDK also passes the isolated integration checks. The current Media Hub adapter uses stateless Streamable HTTP with MCP revision `2025-11-25`.

## 1. Set up Media Hub once

Deploy behind trusted HTTPS as described in [deployment](DEPLOYMENT.md) and [remote deployment requirements](verification/REMOTE-CONTROL.md#deployment-and-operator-administration). The configured public HTTPS hostname is `iptv.aalay.top`. Do not expose the cleartext backend or disable certificate verification.

In the server's `.env` (native or Compose):

```dotenv
MEDIA_HUB_REMOTE_ENABLED=true
MEDIA_HUB_MCP_ENABLED=false
MEDIA_HUB_REMOTE_HOST=iptv.aalay.top
```

Restart the server. On the Android TV, open **Settings → Remote control**, name the TV and enable the listener. Allow background launch if you want play commands to open the app from another app. Boot startup is optional.

## 2. Create one agent token per assistant

Run administration against the same private configuration and persistent database as the server. Choose **one** of these shell functions.

Native Cargo (from the repo root):

```sh
remote_admin() {
  cargo run --locked -p media-hub-server -- --remote-admin "$HOME/.config/media-hub/server.json"
}
```

Docker Compose (from the deployment directory):

```sh
remote_admin() {
  docker compose exec -T media-hub media-hub-server --remote-admin /var/lib/media-hub/server.json
}
```

For rootless Podman, substitute `podman compose` for `docker compose`.

Create a credential in a private directory outside the repository:

```sh
umask 077
mkdir -p "$HOME/.config/media-hub/agents"
printf '%s\n' '{"action":"create_agent","label":"Hermes"}' |
  remote_admin > "$HOME/.config/media-hub/agents/hermes.json"

printf '%s\n' '{"action":"list"}' | remote_admin
```

The private file contains an `agent_id` and a secret `token`. The list shows device IDs and profile IDs, not tokens. Grant the new agent access to a TV and profile (replace all example values):

```sh
printf '%s\n' '{"action":"grant","agent":"AGENT_ID","device":"DEVICE_ID","profile":1,"play":true,"control":true}' |
  remote_admin
```

Use the device's `last_profile` (or its base profile if appropriate), not necessarily profile 1. Repeat the grant for each permitted device/profile. Repeat credential creation with a different label and private filename for each assistant.

Set `MEDIA_HUB_MCP_ENABLED=true` and restart the server with the updated environment (recreate the Compose service if needed, e.g. `docker compose up -d`). The endpoint is `https://iptv.aalay.top/mcp`.

## 3. Connect your assistant

Every example below uses the **agent** token, not a TV credential or ordinary Media Hub login token. Do not give the token to the language model in a prompt. Configure it in the assistant's transport or secret store.

### Hermes Agent

```sh
hermes mcp add mediahub --url https://iptv.aalay.top/mcp
```

When prompted, choose bearer authentication, enter the Hermes agent token privately, and enable the desired tools. The CLI stores the token in its private environment file. Reload MCP or start a new chat.

For manual setup, add the token as `MEDIA_HUB_AGENT_TOKEN` in `~/.hermes/.env` and merge this entry into `~/.hermes/config.yaml`:

```yaml
mcp_servers:
  mediahub:
    url: https://iptv.aalay.top/mcp
    headers:
      Authorization: "Bearer ${MEDIA_HUB_AGENT_TOKEN}"
```

[Hermes MCP documentation](https://hermesagent.com/docs/user-guide/features/mcp).

### OpenJarvis

Merge into your `config.toml`:

```toml
[tools.mcp]
enabled = true
servers = "mcp-servers.json"
```

Create `mcp-servers.json` next to that file (permissions 600):

```json
[
  {
    "name": "mediahub",
    "url": "https://iptv.aalay.top/mcp",
    "token": "REPLACE_WITH_OPENJARVIS_AGENT_TOKEN"
  }
]
```

Preserve any existing server entries. Restart OpenJarvis and use a tool-capable agent rather than its simple agent.

[OpenJarvis MCP documentation](https://open-jarvis.github.io/OpenJarvis/user-guide/mcp-external-servers/).

### OpenClaw

Set `MEDIA_HUB_AGENT_TOKEN` in the private environment of the running OpenClaw process. Merge this into its configuration (normally `~/.openclaw/openclaw.json`):

```json
{
  "mcp": {
    "servers": {
      "mediahub": {
        "url": "https://iptv.aalay.top/mcp",
        "transport": "streamable-http",
        "headers": {
          "Authorization": "Bearer ${MEDIA_HUB_AGENT_TOKEN}"
        }
      }
    }
  }
}
```

Do not set OAuth authentication. Probe from the configured environment:

```sh
openclaw mcp doctor mediahub --probe
```

Ensure the tools are permitted by the agent's tool policy.

[OpenClaw MCP transport documentation](https://docs.openclaw.ai/cli/mcp/transports).

### Open WebUI + Ollama

Ollama supplies the model; Open WebUI makes the MCP requests.

1. As an Open WebUI administrator, open **Settings → Integrations → Tools** and add an MCP connector. Older versions may call this External Tools or Tool Servers.
2. Select Streamable HTTP. Enter URL `https://iptv.aalay.top/mcp`, connection ID `mediahub`, Auth **Bearer**, and the agent token in the Key field (without the Bearer prefix).
3. Verify the connection, save it, and enable the tools in a chat with a tool-calling model.

The URL and TLS certificate must work from the Open WebUI backend/container. The configured bearer credential is shared by users allowed to use this connector, so restrict connector access to trusted users.

[Open WebUI MCP documentation](https://docs.openwebui.com/features/tools/mcp/).

### Custom scripts or other MCP clients

Use Streamable HTTP, not stdio or legacy SSE. Configure:

- URL: `https://iptv.aalay.top/mcp`
- Header: `Authorization: Bearer <agent-token>`
- MCP version: `2025-11-25` (client must support negotiation to this version).

A minimal smoke test from Bash uses curl and reads the token privately. The token is passed through stdin, not curl's process arguments or shell history.

```bash
read -rsp 'Agent token: ' MEDIA_HUB_AGENT_TOKEN; printf '\n'
mcp() {
  printf 'Authorization: Bearer %s\n' "$MEDIA_HUB_AGENT_TOKEN" |
    curl --silent --show-error --fail-with-body \
      -H @- \
      -A 'MediaHub-Test/1.0' \
      -H 'Content-Type: application/json' \
      -H 'Accept: application/json, text/event-stream' \
      -H 'MCP-Protocol-Version: 2025-11-25' \
      --data-binary "$1" https://iptv.aalay.top/mcp
  printf '\n'
}
mcp '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"curl","version":"1"}}}'
mcp '{"jsonrpc":"2.0","method":"notifications/initialized"}'
mcp '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
mcp '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_clients","arguments":{}}}'
unset MEDIA_HUB_AGENT_TOKEN
```

Expect seven tools and only the TVs authorized for the token. A successful initialized notification has no JSON response body.

## 4. Use it

Try these prompts in your assistant:

- "List my Media Hub TVs."
- "Play Interstellar on Living Room TV."
- "Play the next episode of Breaking Bad on Bedroom TV."
- "Pause Living Room TV." / "Resume it." / "Mute it."
- "What is playing on Living Room TV?"

The assistant discovers TVs with `list_clients`, searches the current cache with `search_media`, uses `play_media` or `play_next_episode`, and controls existing playback with `control_playback`. It reads actual state using `get_playback_status` and polls `get_command_status` after commands. An accepted request does not mean playback succeeded. Ask the user to clarify ambiguous results. Use the current scope and playback generation; never replay an unknown command automatically.

## 5. Troubleshooting and token management

| Symptom | Check |
| --- | --- |
| 404 | MCP enabled and correct /mcp URL |
| 401 | Correct, current agent token |
| 403 | Matching Host, no Origin header, device/profile grant |
| 400 / 406 | Streamable HTTP, supported revision and required headers |
| Empty TV list | TV enrolled, agent granted current profile |
| Offline TV | Listener enabled, connection and TLS healthy |
| No search results | Populate the normal catalog cache first |
| Tools found but not used | Model supports tool calling and assistant allows tools |

Media Hub rejects browser-originated MCP requests. Use a server-side connector or a local agent, not direct browser JavaScript. If discovery fails despite valid bearer auth, check protocol negotiation; the custom adapter is not yet qualified against every MCP SDK or client version. For curl checks through the verified Nginx deployment, use `MediaHub-Test/1.0` as the user agent and send `MCP-Protocol-Version: 2025-11-25`; Maestro Ban Shield blocks curl's default user agent. TLS, unauthenticated 401 rejection and authenticated discovery passed, and a real Codex assistant playback/control workflow passed; other client implementations still need independent verification. See [remote-control verification](verification/REMOTE-CONTROL.md#https-mcp-retest--december-15-2026).

Rotate or revoke a credential through the same `remote_admin` function:

```sh
umask 077
printf '%s\n' '{"action":"rotate_agent","agent":"AGENT_ID"}' |
  remote_admin > "$HOME/.config/media-hub/agents/hermes-new.json"
printf '%s\n' '{"action":"revoke_agent","agent":"AGENT_ID"}' |
  remote_admin
```

Rotation invalidates the previous token; update the assistant and reconnect. Revocation is an alternative to rotation when removing access entirely (do not run both unless intended). Keep all credential files owner-only and delete temporary copies after secure import. Use `remove_grant` to withdraw a particular device/profile permission.

See [verification](verification/REMOTE-CONTROL.md) for the full qualification procedure.


## 6. HTTPS reverse proxy troubleshooting

The TV and MCP share the same TLS endpoint, but only the TV socket at `/api/v1/remote/ws` uses a WebSocket upgrade. MCP at `/mcp` is normal HTTP POST (JSON response in the current stateless adapter), not WebSocket. Do not rewrite it to a different path or force an Upgrade header. Forward the original public Host authority exactly once (including any non-default port), Authorization, Content-Type, Accept and MCP-Protocol-Version; do not synthesize Origin or strip a client-supplied Origin to bypass the server's rejection. The backend must not be directly exposed to the internet. Never log Authorization, request bodies or response bodies.

Illustrative NGINX locations inside an **existing TLS virtual host** (not a complete deployment; keep certificate and other security settings). The upstream address assumes NGINX runs in the same network namespace as the native backend; use the correct private upstream for a containerized proxy.

```nginx
location = /mcp {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;
    proxy_set_header Authorization $http_authorization;
    proxy_set_header Connection "";
    proxy_buffering off;
    proxy_read_timeout 60s;
}
location = /api/v1/remote/ws {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;
    proxy_set_header Authorization $http_authorization;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_read_timeout 120s;
}
```

The normal API proxy must also preserve Host and Authorization for enrollment, rename, rotate and DELETE revocation on `/api/v1/remote/devices`. Keep the existing streaming and Range configuration. See [NGINX proxy headers](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_set_header) and [WebSocket proxying](https://nginx.org/en/docs/http/websocket.html). The public client can negotiate HTTP/2 while the private upstream uses HTTP/1.1.

If direct backend calls work but public requests reset (including both HTTP/2 and HTTP/1.1), isolate proxy routing and upstream connection errors before modifying MCP. Run these probes **without a token**, on the backend machine for the loopback check and from the affected client for HTTPS. Substitute your configured host.

```bash
HOST=iptv.aalay.top
BODY='{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
probe() {
  curl --silent --show-error --max-time 15 -o /dev/null \
    -w 'HTTP %{http_code}\n' \
    -A 'MediaHub-Test/1.0' \
    -H 'Content-Type: application/json' \
    -H 'Accept: application/json, text/event-stream' \
    -H 'MCP-Protocol-Version: 2025-11-25' \
    --data-binary "$BODY" "$@"
}
probe -H "Host: $HOST" http://127.0.0.1:8080/mcp
probe --http1.1 "https://$HOST/mcp"
probe --http2 "https://$HOST/mcp"
```

With MCP enabled and the correct host, all three should return HTTP 401 without authentication. A 403 suggests the Host/Origin policy; a 404 suggests routing or feature configuration; HTTP 000/reset or HTTP/2 PROTOCOL_ERROR indicates no usable HTTP response and requires inspecting the TLS terminator, proxy/WAF logs, upstream reachability and path/method routing. Compare with a working health endpoint. If using NGINX, validate with `nginx -t` before reloading; check the error log for the matching request time. Do not disable TLS verification or authentication to diagnose. Once unauthenticated probes agree, repeat the authenticated initialization and tool discovery in section 3. HTTPS, unauthenticated 401 rejection and authenticated discovery have passed through the current Nginx deployment. The previous curl resets were due to Maestro Ban Shield blocking curl's default user agent; use `MediaHub-Test/1.0` and the MCP protocol header for curl checks. A real Codex assistant workflow through the proxy passed; other agents remain independently unqualified. See [remote-control verification](verification/REMOTE-CONTROL.md#https-mcp-retest--december-15-2026).
