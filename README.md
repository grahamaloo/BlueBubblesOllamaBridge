# PingOllama

A messaging-agnostic bridge to a locally-hosted LLM (via Ollama). Any messaging backend can be plugged in via the `MessagingService` trait.

```
[Messaging Platform] → MessagingService::run() → mpsc channel → bridge loop → Ollama
                     ← MessageSender::send_message()            ← bridge loop
```

Currently supported backends:
- **BlueBubbles** (iMessage)
- **Slack** (via Socket Mode)

## Prerequisites

1. **Ollama** running on your machine — `ollama serve`
2. **Rust** — install via [rustup](https://rustup.rs/): `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
3. **A messaging backend** — see below for backend-specific requirements

### BlueBubbles (iMessage)

- A **Mac** (physical or VM) running [BlueBubbles Server](https://bluebubbles.app/)
- BlueBubbles needs to be signed in to an iMessage-capable Apple ID
- Enable the REST API in BlueBubbles settings and set a password

### Slack

- A [Slack app](https://api.slack.com/apps) with **Socket Mode** enabled
- A **Bot Token** (`xoxb-...`) with scopes: `chat:write`, `channels:history`
- An **App-Level Token** (`xapp-...`) with the `connections:write` scope
- Event subscriptions enabled with `message.channels` (and optionally `message.groups`, `message.im`)

## Setup

```bash
# Clone and enter the project
cd PingOllama

# Create a .env file (see Configuration below)
# Build and run (first build downloads + compiles dependencies — takes a minute)
cargo run

# Or build an optimized release binary
cargo build --release
./target/release/ping-ollama
```

## Configuration

Set these via environment variables or a `.env` file.

### Core settings

| Variable | Required | Default | Description |
|---|---|---|---|
| `MESSAGING_BACKEND` | No | `bluebubbles` | Which messaging backend to use |
| `OLLAMA_URL` | No | `http://localhost:11434` | Ollama server URL |
| `OLLAMA_MODEL` | No | `llama3.2` | Ollama model name |
| `SYSTEM_PROMPT` | No | `You are a helpful assistant. Keep responses concise.` | System prompt for the LLM |

### BlueBubbles settings

| Variable | Required | Default | Description |
|---|---|---|---|
| `BLUEBUBBLES_URL` | Yes | — | Base URL of the BlueBubbles server |
| `BLUEBUBBLES_PASSWORD` | Yes | — | BlueBubbles REST API password |
| `BRIDGE_HOST` | No | `0.0.0.0` | Host to bind the webhook listener |
| `BRIDGE_PORT` | No | `8090` | Port to bind the webhook listener |

### Slack settings

| Variable | Required | Default | Description |
|---|---|---|---|
| `SLACK_BOT_TOKEN` | Yes | — | Bot User OAuth Token (`xoxb-...`) |
| `SLACK_APP_TOKEN` | Yes | — | App-Level Token (`xapp-...`) with `connections:write` scope |

### Configure BlueBubbles Webhook

In BlueBubbles Server settings:

1. Go to **API & Webhooks**
2. Add a new webhook:
   - **URL**: `http://<bridge-ip>:8090/webhook`
   - **Events**: Select at minimum `new-message`
3. Save

If BlueBubbles and this bridge are on different machines, make sure the bridge host is reachable from the Mac (adjust firewalls as needed).

### Configure Slack App

1. Go to [api.slack.com/apps](https://api.slack.com/apps) and create a new app (or select an existing one)
2. **Socket Mode** — enable it in the left sidebar
3. **OAuth & Permissions** — add bot scopes: `chat:write`, `channels:history`
4. **Event Subscriptions** — enable and subscribe to bot events: `message.channels`
5. **Install to Workspace** — install the app and copy the Bot Token (`xoxb-...`)
6. **Basic Information → App-Level Tokens** — generate a token with `connections:write` scope (`xapp-...`)
7. **Invite the bot** to a channel in Slack: `/invite @YourBotName`

## Architecture

The bridge is designed around a `MessagingService` trait that abstracts the messaging layer:

- **`MessagingService`** — each backend implements this to handle its own transport (webhooks, websockets, polling, etc.) and push received messages into an `mpsc` channel
- **`MessageSender`** — an object-safe handle for sending replies back through the platform
- **Bridge loop** — reads from the channel, queries Ollama, sends the response back via the sender

To add a new backend, implement `MessagingService` and `MessageSender`, add a variant to `MessagingBackend` in `config.rs`, and wire it up in `main.rs`. The bridge loop doesn't change.

## Next Steps

- **Add conversation history**: Store recent messages per chat for multi-turn context
- **Add `/commands`**: Parse incoming messages for `/model`, `/help`, etc.
- **Custom error types**: Replace `Box<dyn Error>` with a proper error enum using `thiserror`
- **Add tests**: Rust has built-in test support — `#[cfg(test)]` modules with `#[test]` functions
- **More backends**: Discord, Telegram, Signal, etc.
- **Slack threads**: Reply in-thread instead of top-level channel messages
