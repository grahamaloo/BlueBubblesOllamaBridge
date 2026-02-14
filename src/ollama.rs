use serde::{Deserialize, Serialize};

use crate::state::AppState;

pub async fn query_ollama(
    state: &AppState,
    user_message: &str,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{}/api/chat", state.config.ollama_url);

    let request = OllamaChatRequest {
        model: state.config.ollama_model.clone(),
        messages: vec![
            OllamaChatMessage {
                role: "system".to_string(),
                content: state.config.system_prompt.clone(),
            },
            OllamaChatMessage {
                role: "user".to_string(),
                content: user_message.to_string(),
            },
        ],
        stream: false,
    };

    let response = state
        .http_client
        .post(&url)
        .json(&request)
        .send()
        .await?
        .error_for_status()?
        .json::<OllamaChatResponse>()
        .await?;

    Ok(response.message.content)
}

/// Request body for Ollama's /api/chat endpoint.
#[derive(Debug, Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaChatMessage>,
    stream: bool, // false = get the complete response in one shot
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct OllamaChatMessage {
    role: String, // "system", "user", or "assistant"
    content: String,
}

/// Response from Ollama's /api/chat endpoint (non-streaming).
#[derive(Debug, Deserialize)]
struct OllamaChatResponse {
    message: OllamaChatMessage,
}
