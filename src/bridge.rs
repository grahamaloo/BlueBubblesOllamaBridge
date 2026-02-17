use reqwest::Client;
use tokio::sync::mpsc;
use tracing::{error, info};

use crate::messaging::{IncomingMessage, MessageSender, OutgoingMessage};
use crate::ollama::{self, OllamaChatMessage, OllamaConfig};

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
            thread_id = ?message.thread_id,
            "Received message, forwarding to Ollama"
        );

        // Build the Ollama message list: system prompt + conversation history
        let mut messages = vec![OllamaChatMessage {
            role: "system".to_string(),
            content: ollama_config.system_prompt.clone(),
            thinking: None,
        }];

        for (role, content) in &message.conversation_history {
            messages.push(OllamaChatMessage {
                role: role.clone(),
                content: content.clone(),
                thinking: None,
            });
        }

        let reply_text =
            match ollama::query_ollama(http_client, ollama_config, messages).await {
                Ok(text) if !text.trim().is_empty() => text,
                Ok(_) => {
                    error!("Ollama returned an empty response");

                    let error_msg = OutgoingMessage {
                        chat_id: message.chat_id.clone(),
                        text: "Sorry, I got an empty response from the LLM.".to_string(),
                        thread_id: message.thread_id.clone(),
                    };
                    if let Err(send_err) = sender.send_message(error_msg).await {
                        error!("Failed to send error notification: {}", send_err);
                    }
                    continue;
                }
                Err(e) => {
                    error!("Ollama query failed: {}", e);

                    let error_msg = OutgoingMessage {
                        chat_id: message.chat_id.clone(),
                        text: "Sorry, I couldn't process that — the LLM is unavailable."
                            .to_string(),
                        thread_id: message.thread_id.clone(),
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
            thread_id: message.thread_id.clone(),
        };

        if let Err(e) = sender.send_message(outgoing).await {
            error!(chat = %message.chat_id, "Failed to send reply: {}", e);
        }
    }
}
