use std::pin::Pin;
use std::sync::Arc;

use axum::extract::State;
use axum::{Json, Router, routing::post};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn};

use super::{IncomingMessage, MessageSender, MessagingError, MessagingService, OutgoingMessage};

/// Configuration specific to the BlueBubbles backend.
pub struct BlueBubblesConfig {
    pub server_url: String,
    pub password: String,
    pub listen_host: String,
    pub listen_port: u16,
}

/// The BlueBubbles messaging service.
///
/// Runs an axum HTTP server to receive webhooks from BlueBubbles Server,
/// and sends replies back via the BlueBubbles REST API.
pub struct BlueBubblesService {
    config: Arc<BlueBubblesConfig>,
    http_client: Client,
}

impl BlueBubblesService {
    pub fn new(config: BlueBubblesConfig, http_client: Client) -> Self {
        Self {
            config: Arc::new(config),
            http_client,
        }
    }
}

impl MessagingService for BlueBubblesService {
    async fn run(
        self,
        tx: mpsc::Sender<IncomingMessage>,
    ) -> Result<(), MessagingError> {
        let bind_addr = format!("{}:{}", self.config.listen_host, self.config.listen_port);

        let app = Router::new()
            .route("/webhook", post(handle_webhook))
            .with_state(WebhookState { tx });

        let listener = tokio::net::TcpListener::bind(&bind_addr).await?;

        info!(address = %bind_addr, "BlueBubbles webhook server listening");
        info!(
            "Configure BlueBubbles webhook to POST to: http://<this-host>:{}/webhook",
            self.config.listen_port
        );

        axum::serve(listener, app).await?;
        Ok(())
    }

    fn sender(&self) -> Box<dyn MessageSender> {
        Box::new(BlueBubblesSender {
            config: Arc::clone(&self.config),
            http_client: self.http_client.clone(),
        })
    }
}

// -- Webhook handler (axum) ---------------------------------------------------

#[derive(Clone)]
struct WebhookState {
    tx: mpsc::Sender<IncomingMessage>,
}

async fn handle_webhook(
    State(state): State<WebhookState>,
    Json(payload): Json<serde_json::Value>,
) -> &'static str {
    match parse_message(payload) {
        Ok(Some(msg)) => {
            if let Err(e) = state.tx.send(msg).await {
                error!("Failed to forward message to bridge: {}", e);
                return "channel error";
            }
            "ok"
        }
        Ok(None) => "ok",
        Err(e) => {
            error!("Webhook parse failed: {}", e);
            "parse error"
        }
    }
}

// -- Message parsing (BlueBubbles-specific) ------------------------------------

fn parse_message(payload: serde_json::Value) -> Result<Option<IncomingMessage>, String> {
    debug!("parse_message received: {:?}", payload);

    let payload: BlueBubblesWebhook = match serde_json::from_value(payload) {
        Ok(payload) => payload,
        Err(e) => {
            warn!("Failed to parse webhook: {}", e);
            return Err("parse error".to_string());
        }
    };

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

    if message.is_from_me {
        debug!("Message received is_from_me. Ignoring.");
        return Ok(None);
    }

    let text = message.text.as_deref().unwrap_or("");
    if text.is_empty() {
        info!("Ignoring message with no text (probably an attachment)");
        return Ok(None);
    }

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
        "Received message, forwarding to Ollama"
    );

    Ok(Some(IncomingMessage {
        chat_id: chat_guid,
        sender: None,
        text: text.to_string(),
        thread_id: None,
        conversation_history: vec![("user".to_string(), text.to_string())],
    }))
}

// -- Message sending -----------------------------------------------------------

struct BlueBubblesSender {
    config: Arc<BlueBubblesConfig>,
    http_client: Client,
}

impl MessageSender for BlueBubblesSender {
    fn send_message(
        &self,
        message: OutgoingMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), MessagingError>> + Send + '_>> {
        Box::pin(async move {
            let url = format!(
                "{}/api/v1/message/text?password={}",
                self.config.server_url, self.config.password
            );

            let body = SendMessageRequest {
                chat_guid: message.chat_id,
                message: message.text,
                method: "apple-script".to_string(),
            };

            let response = self.http_client.post(&url).json(&body).send().await?;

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
        })
    }
}

// -- BlueBubbles-specific types ------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlueBubblesWebhook {
    #[serde(rename = "type")]
    event_type: String,
    data: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlueBubblesMessage {
    guid: String,
    text: Option<String>,
    is_from_me: bool,
    chats: Option<Vec<ChatInfo>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatInfo {
    guid: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SendMessageRequest {
    chat_guid: String,
    message: String,
    method: String,
}
