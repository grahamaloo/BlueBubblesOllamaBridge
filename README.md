# iMessage ↔ Ollama Bridge

A lightweight Rust service that connects iMessage (via BlueBubbles) to a locally-hosted LLM (via Ollama).

```
iPhone (iMessage) → BlueBubbles (Mac) → this bridge → Ollama
                  ← BlueBubbles (Mac) ← this bridge ←
```

🦀 Implemented in Rust largely as a learning exercise for me.

⚠️ Untested at present. This is just an initial commit.

## Prerequisites

1. **A Mac** (physical or VM) running [BlueBubbles Server](https://bluebubbles.app/)
   - BlueBubbles needs to be signed in to an iMessage-capable Apple ID
   - Enable the REST API in BlueBubbles settings and set a password
2. **Ollama** running on your machine — `ollama serve`
3. **Rust** — install via [rustup](https://rustup.rs/): `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`

## Setup

```bash
# Clone and enter the project
cd imessage-ollama-bridge

# Create a .env file with your BlueBubbles URL and password
# See config.rs for all available environment variables

# Build and run (first build downloads + compiles dependencies — takes a minute)
cargo run

# Or build an optimized release binary
cargo build --release
./target/release/imessage-ollama-bridge
```

## Configure BlueBubbles Webhook

In BlueBubbles Server settings:

1. Go to **API & Webhooks**
2. Add a new webhook:
   - **URL**: `http://<bridge-ip>:8090/webhook`
   - **Events**: Select at minimum `new-message`
3. Save

If BlueBubbles and this bridge are on different machines, make sure the bridge
host is reachable from the Mac (adjust firewalls as needed).

## Usage

Send an iMessage to the phone number / Apple ID linked to your BlueBubbles server.
The bridge will forward your message to Ollama and send the response back as an iMessage.

### Next Steps to Explore

- **Add conversation history**: Store recent messages per chat in a `HashMap<String, Vec<OllamaChatMessage>>` (you'll learn about `Mutex` or `RwLock` for thread-safe mutation)
- **Add `/commands`**: Parse incoming messages for `/model`, `/help`, etc. (pattern matching practice)
- **Custom error types**: Replace `Box<dyn Error>` with a proper error enum using `thiserror` crate
- **Add tests**: Rust has built-in test support — `#[cfg(test)]` modules with `#[test]` functions
