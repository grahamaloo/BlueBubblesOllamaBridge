use std::pin::Pin;
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tracing::{debug, error, info, warn};

use super::{IncomingMessage, MessageSender, MessagingError, MessagingService, OutgoingMessage};

/// Configuration specific to the Slack backend.
pub struct SlackConfig {
    pub bot_token: String,
    pub app_token: String,
}

/// The Slack messaging service.
///
/// Uses Socket Mode (WebSocket) to receive events from Slack,
/// and sends replies via the Slack Web API (`chat.postMessage`).
pub struct SlackService {
    config: Arc<SlackConfig>,
    http_client: Client,
}

impl SlackService {
    pub fn new(config: SlackConfig, http_client: Client) -> Self {
        Self {
            config: Arc::new(config),
            http_client,
        }
    }

    /// Call `auth.test` to retrieve the bot's own user ID so we can filter self-messages.
    async fn get_bot_user_id(&self) -> Result<String, MessagingError> {
        let resp = self
            .http_client
            .post("https://slack.com/api/auth.test")
            .bearer_auth(&self.config.bot_token)
            .send()
            .await?;

        let body: AuthTestResponse = resp.json().await?;
        if !body.ok {
            return Err(format!(
                "auth.test failed: {}",
                body.error.unwrap_or_default()
            )
            .into());
        }

        body.user_id
            .ok_or_else(|| "auth.test response missing user_id".into())
    }

    /// Call `apps.connections.open` to obtain an ephemeral WebSocket URL.
    async fn open_connection(&self) -> Result<String, MessagingError> {
        let resp = self
            .http_client
            .post("https://slack.com/api/apps.connections.open")
            .bearer_auth(&self.config.app_token)
            .send()
            .await?;

        let body: ConnectionOpenResponse = resp.json().await?;
        if !body.ok {
            return Err(format!(
                "apps.connections.open failed: {}",
                body.error.unwrap_or_default()
            )
            .into());
        }

        body.url
            .ok_or_else(|| "apps.connections.open response missing url".into())
    }
}

impl MessagingService for SlackService {
    async fn run(
        self,
        tx: mpsc::Sender<IncomingMessage>,
    ) -> Result<(), MessagingError> {
        let bot_user_id = self.get_bot_user_id().await?;
        info!(bot_user_id = %bot_user_id, "Authenticated with Slack");

        // Outer reconnection loop
        loop {
            let wss_url = self.open_connection().await?;
            info!("Connecting to Slack Socket Mode...");

            let (ws_stream, _) = match connect_async(&wss_url).await {
                Ok(conn) => conn,
                Err(e) => {
                    error!("WebSocket connection failed: {}", e);
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    continue;
                }
            };

            info!("Slack Socket Mode connected");

            let (mut write, mut read) = ws_stream.split();

            // Inner read loop
            while let Some(frame) = read.next().await {
                let msg = match frame {
                    Ok(msg) => msg,
                    Err(e) => {
                        warn!("WebSocket read error: {}", e);
                        break;
                    }
                };

                if msg.is_ping() || msg.is_pong() || msg.is_close() {
                    debug!("Received WebSocket control frame, skipping");
                    continue;
                }

                let text = match msg.into_text() {
                    Ok(t) => t,
                    Err(_) => continue, // skip binary frames
                };

                if text.trim().is_empty() {
                    continue;
                }

                debug!("Received WebSocket frame: {}", text);

                // Slack sends a `hello` message on connect that has no envelope_id.
                if let Ok(generic) = serde_json::from_str::<serde_json::Value>(&text) {
                    if generic.get("type").and_then(|t| t.as_str()) == Some("hello") {
                        debug!("Received Slack hello, connection is healthy");
                        continue;
                    }
                }

                let envelope: SocketEnvelope = match serde_json::from_str(&text) {
                    Ok(e) => e,
                    Err(e) => {
                        warn!("Failed to parse envelope: {}", e);
                        continue;
                    }
                };

                // Acknowledge every envelope immediately
                let ack = serde_json::json!({ "envelope_id": envelope.envelope_id });
                if let Err(e) = write
                    .send(tokio_tungstenite::tungstenite::Message::text(ack.to_string()))
                    .await
                {
                    error!("Failed to send ack: {}", e);
                    break;
                }

                // Handle disconnect requests
                if envelope.r#type == "disconnect" {
                    info!("Received disconnect from Slack, reconnecting...");
                    break;
                }

                // Only process events_api envelopes
                if envelope.r#type != "events_api" {
                    debug!(r#type = %envelope.r#type, "Ignoring non-event envelope");
                    continue;
                }

                let payload = match envelope.payload {
                    Some(p) => p,
                    None => continue,
                };

                let callback: EventCallback = match serde_json::from_value(payload) {
                    Ok(c) => c,
                    Err(e) => {
                        warn!("Failed to parse event callback: {}", e);
                        continue;
                    }
                };

                let event = callback.event;

                // Only handle plain user messages (no subtype)
                if event.r#type != "message" || event.subtype.is_some() {
                    debug!("Ignoring non-message or subtyped event");
                    continue;
                }

                // Filter out the bot's own messages
                if event.user.as_deref() == Some(bot_user_id.as_str()) {
                    debug!("Ignoring message from self");
                    continue;
                }

                let channel = match event.channel {
                    Some(c) => c,
                    None => continue,
                };

                let text = match event.text {
                    Some(t) if !t.is_empty() => t,
                    _ => continue,
                };

                info!(
                    channel = %channel,
                    text = %text,
                    "Received Slack message, forwarding to Ollama"
                );

                if let Err(e) = tx
                    .send(IncomingMessage {
                        chat_id: channel,
                        sender: event.user,
                        text,
                    })
                    .await
                {
                    error!("Failed to forward message to bridge: {}", e);
                    return Err(e.into());
                }
            }

            // If we exit the inner loop, reconnect after a brief pause
            warn!("WebSocket disconnected, reconnecting in 2 seconds...");
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    }

    fn sender(&self) -> Box<dyn MessageSender> {
        Box::new(SlackSender {
            config: Arc::clone(&self.config),
            http_client: self.http_client.clone(),
        })
    }
}

// -- Message sending -----------------------------------------------------------

struct SlackSender {
    config: Arc<SlackConfig>,
    http_client: Client,
}

impl MessageSender for SlackSender {
    fn send_message(
        &self,
        message: OutgoingMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), MessagingError>> + Send + '_>> {
        Box::pin(async move {
            let body = ChatPostMessageRequest {
                channel: message.chat_id,
                text: message.text,
            };

            let resp = self
                .http_client
                .post("https://slack.com/api/chat.postMessage")
                .bearer_auth(&self.config.bot_token)
                .json(&body)
                .send()
                .await?;

            let result: SlackApiResponse = resp.json().await?;
            if !result.ok {
                let err_msg = result.error.unwrap_or_default();
                error!(error = %err_msg, "Slack rejected our message");
                return Err(format!("Slack API error: {}", err_msg).into());
            }

            Ok(())
        })
    }
}

// -- Slack-specific types ------------------------------------------------------

#[derive(Debug, Deserialize)]
struct AuthTestResponse {
    ok: bool,
    user_id: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ConnectionOpenResponse {
    ok: bool,
    url: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SocketEnvelope {
    envelope_id: String,
    r#type: String,
    payload: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct EventCallback {
    event: SlackEvent,
}

#[derive(Debug, Deserialize)]
struct SlackEvent {
    r#type: String,
    subtype: Option<String>,
    channel: Option<String>,
    user: Option<String>,
    text: Option<String>,
}

#[derive(Debug, Serialize)]
struct ChatPostMessageRequest {
    channel: String,
    text: String,
}

#[derive(Debug, Deserialize)]
struct SlackApiResponse {
    ok: bool,
    error: Option<String>,
}
