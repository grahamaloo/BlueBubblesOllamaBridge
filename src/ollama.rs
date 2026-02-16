use reqwest::Client;
use serde::{Deserialize, Serialize};

pub struct OllamaConfig {
    pub url: String,
    pub model: String,
    pub system_prompt: String,
}

pub async fn query_ollama(
    http_client: &Client,
    config: &OllamaConfig,
    user_message: &str,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{}/api/chat", config.url);

    let request = OllamaChatRequest {
        model: config.model.clone(),
        messages: vec![
            OllamaChatMessage {
                role: "system".to_string(),
                content: config.system_prompt.clone(),
            },
            OllamaChatMessage {
                role: "user".to_string(),
                content: user_message.to_string(),
            },
        ],
        stream: false,
    };

    let response = http_client
        .post(&url)
        .json(&request)
        .send()
        .await?
        .error_for_status()?
        .json::<OllamaChatResponse>()
        .await?;

    Ok(response.message.content)
}

#[derive(Debug, Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaChatMessage>,
    stream: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct OllamaChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct OllamaChatResponse {
    message: OllamaChatMessage,
}
