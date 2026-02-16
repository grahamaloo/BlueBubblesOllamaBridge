use reqwest::Client;
use tokio::sync::mpsc;
use tracing::{error, info};

use crate::messaging::{IncomingMessage, MessageSender, OutgoingMessage};
use crate::ollama::{self, OllamaConfig};

/// The bridge orchestrator. Reads messages from the channel, queries Ollama,
/// and sends replies back through the messaging sender.
pub async fn run_bridge(
    mut rx: mpsc::Receiver<IncomingMessage>,
    sender: Box<dyn MessageSender>,
    ollama_config: &OllamaConfig,
    http_client: &Client,
) {
    while let Some(message) = rx.recv().await {
        info!(
            chat = %message.chat_id,
            sender = ?message.sender,
            "Received message, forwarding to Ollama"
        );

        let reply_text = match ollama::query_ollama(http_client, ollama_config, &message.text).await
        {
            Ok(text) => text,
            Err(e) => {
                error!("Ollama query failed: {}", e);

                // Notify the user that something went wrong
                let error_msg = OutgoingMessage {
                    chat_id: message.chat_id.clone(),
                    text: "Sorry, I couldn't process that — the LLM is unavailable.".to_string(),
                };
                if let Err(send_err) = sender.send_message(error_msg).await {
                    error!("Failed to send error notification: {}", send_err);
                }
                continue;
            }
        };

        info!(chat = %message.chat_id, "Got Ollama response, sending reply");

        let outgoing = OutgoingMessage {
            chat_id: message.chat_id.clone(),
            text: reply_text,
        };

        if let Err(e) = sender.send_message(outgoing).await {
            error!(chat = %message.chat_id, "Failed to send reply: {}", e);
        }
    }
}
