use crate::state::AppState;
use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};

#[derive(Debug)]
pub struct IncomingMessage {
    pub chat_id: String,
    pub text: String,
}

pub fn parse_message(payload: serde_json::Value) -> Result<Option<IncomingMessage>, String> {
    debug!("parse_message received: {:?}", payload);

    let payload: BlueBubblesWebhook = match serde_json::from_value(payload) {
        Ok(payload) => payload,
        Err(e) => {
            warn!("Failed to parse webhook: {}", e);
            return Err("parse error".to_string());
        }
    };

    // We only care about new messages
    if payload.event_type != "new-message" {
        info!(event = %payload.event_type, "Ignoring non-message event");
        return Ok(None);
    }

    let message: BlueBubblesMessage = match serde_json::from_value(payload.data) {
        Ok(msg) => msg,
        Err(e) => {
            warn!("Failed to parse message data: {}", e);
            return Err("parse error".to_string());
        }
    };

    // Skip messages we sent (avoid infinite loops!)
    if message.is_from_me {
        debug!("Message received is_from_me. Ignoring.");
        return Ok(None);
    }

    let text = message.text.as_deref().unwrap_or("");
    if text.is_empty() {
        info!("Ignoring message with no text (probably an attachment)");
        return Ok(None);
    }

    // Get the chat GUID so we know where to send the reply.
    let chat_guid = match message.chats.as_ref().and_then(|chats| chats.first()) {
        Some(chat) => chat.guid.clone(),
        None => {
            warn!(guid = %message.guid, "Message has no associated chat, skipping");
            return Err("no chat".to_string());
        }
    };

    info!(
        chat = %chat_guid,
        text = %text,
        "Received iMessage, forwarding to Ollama"
    );

    Ok(Some(IncomingMessage {
        chat_id: chat_guid,
        text: text.to_string(),
    }))
}

pub async fn send_imessage(
    state: &AppState,
    chat_guid: &str,
    message: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let url = format!(
        "{}/api/v1/message/text?password={}",
        state.config.bluebubbles_url, state.config.bluebubbles_password
    );

    let body = SendMessageRequest {
        chat_guid: chat_guid.to_string(),
        message: message.to_string(),
        method: "apple-script".to_string(), // safer default; use "private-api" if you've set that up
    };

    let response = state.http_client.post(&url).json(&body).send().await?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        error!(
            status = %status,
            body = %body,
            "BlueBubbles rejected our message"
        );
        return Err(format!("BlueBubbles error: {} - {}", status, body).into());
    }

    Ok(())
}

/// The top-level webhook payload BlueBubbles sends us.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlueBubblesWebhook {
    /// The event type, e.g., "new-message"
    #[serde(rename = "type")]
    event_type: String,
    data: serde_json::Value, // We'll parse this further based on event_type
}

/// A message from the BlueBubbles webhook.
/// We only extract the fields we care about — serde ignores unknown fields by default.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlueBubblesMessage {
    /// Unique identifier for the message
    guid: String,
    /// The message text content
    text: Option<String>, // Option<T> = nullable — the message might have no text (e.g., image-only)
    /// Whether this message was sent by us (the bot)
    is_from_me: bool,
    /// The chat this message belongs to
    chats: Option<Vec<ChatInfo>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatInfo {
    /// The chat GUID, e.g., "iMessage;-;+15551234567"
    guid: String,
}

/// The payload we send to BlueBubbles to send a message back.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SendMessageRequest {
    chat_guid: String,
    message: String,
    /// Which sending method to use
    method: String, // "apple-script" or "private-api"
}
