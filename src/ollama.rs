use reqwest::Client;
use serde::{Deserialize, Serialize};
use tracing::debug;

pub struct OllamaConfig {
    pub url: String,
    pub model: String,
    pub system_prompt: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct OllamaChatMessage {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
}

pub async fn query_ollama(
    http_client: &Client,
    config: &OllamaConfig,
    messages: Vec<OllamaChatMessage>,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{}/api/chat", config.url);

    let request = OllamaChatRequest {
        model: config.model.clone(),
        messages,
        stream: false,
        think: false,
    };

    let raw: serde_json::Value = http_client
        .post(&url)
        .json(&request)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    debug!(response = %raw, "Ollama raw response");

    let response: OllamaChatResponse = serde_json::from_value(raw)?;

    Ok(response.message.content)
}

#[derive(Debug, Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaChatMessage>,
    stream: bool,
    think: bool,
}

#[derive(Debug, Deserialize)]
struct OllamaChatResponse {
    message: OllamaChatMessage,
}
