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

/// Fetch all messages in a Slack thread and convert to (role, content) pairs.
///
/// Uses `conversations.replies` to get the full thread history.
/// Messages from `bot_user_id` are mapped to "assistant", all others to "user".
async fn fetch_thread_history(
    http_client: &Client,
    bot_token: &str,
    channel: &str,
    thread_ts: &str,
    bot_user_id: &str,
) -> Result<Vec<(String, String)>, MessagingError> {
    let url = format!(
        "https://slack.com/api/conversations.replies?channel={}&ts={}",
        channel, thread_ts
    );

    let body: ConversationsRepliesResponse = http_client
        .get(&url)
        .bearer_auth(bot_token)
        .send()
        .await?
        .json()
        .await?;
    if !body.ok {
        return Err(format!(
            "conversations.replies failed: {}",
            body.error.unwrap_or_default()
        )
        .into());
    }

    let messages = body.messages.unwrap_or_default();
    let history: Vec<(String, String)> = messages
        .into_iter()
        .filter_map(|msg| {
            let text = msg.text?;
            if text.is_empty() {
                return None;
            }
            let role = if msg.user.as_deref() == Some(bot_user_id) {
                "assistant".to_string()
            } else {
                "user".to_string()
            };
            Some((role, text))
        })
        .collect();

    Ok(history)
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

            // Inner read loop.
            // Slack sends pings roughly every 30s. If we hear nothing for 60s,
            // the connection is likely dead (e.g. after a machine sleep) — break
            // out and reconnect.
            const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

            loop {
                let frame = match tokio::time::timeout(READ_TIMEOUT, read.next()).await {
                    Ok(Some(frame)) => frame,
                    Ok(None) => {
                        // Stream ended cleanly
                        warn!("WebSocket stream ended");
                        break;
                    }
                    Err(_) => {
                        warn!("No data received in {}s, assuming dead connection", READ_TIMEOUT.as_secs());
                        break;
                    }
                };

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

                // Check if this is a thread reply before destructuring.
                let is_thread_reply = event.is_thread_reply();

                // Destructure the event to avoid partial-move issues.
                let SlackEvent {
                    channel,
                    user,
                    text,
                    ts,
                    thread_ts,
                    ..
                } = event;

                let channel = match channel {
                    Some(c) => c,
                    None => continue,
                };

                let text = match text {
                    Some(t) if !t.is_empty() => t,
                    _ => continue,
                };

                // Determine the thread_ts for this conversation.
                // - If the message is a thread reply, thread_ts is already set.
                // - If it's a new top-level message, use the message's own ts
                //   so the bot's reply creates a thread under that message.
                let effective_thread_ts = thread_ts.or(ts);

                // Fetch thread history if this is a thread reply.
                // For new top-level messages, the history is just the current message.
                let conversation_history = if is_thread_reply {
                    match fetch_thread_history(
                        &self.http_client,
                        &self.config.bot_token,
                        &channel,
                        effective_thread_ts.as_deref().unwrap_or_default(),
                        &bot_user_id,
                    )
                    .await
                    {
                        Ok(history) => history,
                        Err(e) => {
                            warn!("Failed to fetch thread history: {}", e);
                            // Fall back to just the current message
                            vec![("user".to_string(), text.clone())]
                        }
                    }
                } else {
                    vec![("user".to_string(), text.clone())]
                };

                info!(
                    channel = %channel,
                    thread_ts = ?effective_thread_ts,
                    history_len = conversation_history.len(),
                    "Received Slack message, forwarding to Ollama"
                );

                if let Err(e) = tx
                    .send(IncomingMessage {
                        chat_id: channel,
                        sender: user,
                        text,
                        thread_id: effective_thread_ts,
                        conversation_history,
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
                thread_ts: message.thread_id,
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
    /// The message's unique timestamp identifier.
    ts: Option<String>,
    /// If this message is a thread reply, points to the parent message's `ts`.
    thread_ts: Option<String>,
}

impl SlackEvent {
    /// Returns true if the original event had a `thread_ts` field (i.e., this is a thread reply).
    /// We need this because `thread_ts` could be None for a top-level message, and we use
    /// `event.ts` as fallback — but we only want to fetch thread history for actual thread replies.
    fn is_thread_reply(&self) -> bool {
        self.thread_ts.is_some()
    }
}

#[derive(Debug, Serialize)]
struct ChatPostMessageRequest {
    channel: String,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_ts: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SlackApiResponse {
    ok: bool,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ConversationsRepliesResponse {
    ok: bool,
    messages: Option<Vec<ThreadMessage>>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ThreadMessage {
    user: Option<String>,
    text: Option<String>,
}
