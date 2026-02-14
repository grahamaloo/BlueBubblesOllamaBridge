use axum::Json;
use axum::extract::State;
use tracing::{error, info};

use crate::bluebubbles::{parse_message, send_imessage};
use crate::ollama::query_ollama;
use crate::state::AppState;

/// Handle incoming webhook events.
#[axum::debug_handler]
pub async fn handle_webhook(
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> &'static str {
    let message = match parse_message(payload) {
        Ok(Some(msg)) => msg,
        Ok(None) => return "ok",
        Err(e) => {
            error!("Webhook parse failed: {}", e);
            return "parse error";
        }
    };

    let chat_id = message.chat_id;

    let ollama_response = query_ollama(&state, &message.text).await;

    match ollama_response {
        Ok(reply) => {
            info!(chat = %chat_id, "Got Ollama response, sending back via BlueBubbles");

            // Send the reply back
            if let Err(e) = send_imessage(&state, &chat_id, &reply).await {
                error!("Failed to send iMessage reply: {}", e);
                return "send error";
            }

            "ok"
        }
        Err(e) => {
            error!("Ollama query failed: {}", e);

            // notify the user that something went wrong
            let _ = send_imessage(
                &state,
                &chat_id,
                "⚠️ Sorry, I couldn't process that — the LLM is unavailable.",
            )
            .await;

            "ollama error"
        }
    }
}
