/// Core bridge configuration (backend-agnostic).
pub struct BridgeConfig {
    pub ollama_url: String,
    pub ollama_model: String,
    pub system_prompt: String,
}

/// Determines which messaging backend to use.
/// Each variant carries its own configuration.
pub enum MessagingBackend {
    BlueBubbles {
        server_url: String,
        password: String,
        listen_host: String,
        listen_port: u16,
    },
    Slack {
        bot_token: String,
        app_token: String,
    },
}

pub struct Config {
    pub bridge: BridgeConfig,
    pub messaging: MessagingBackend,
}

impl Config {
    /// Load configuration from environment variables.
    pub fn from_env() -> Self {
        let backend = std::env::var("MESSAGING_BACKEND")
            .unwrap_or_else(|_| "bluebubbles".to_string());

        let messaging = match backend.as_str() {
            "bluebubbles" => MessagingBackend::BlueBubbles {
                server_url: std::env::var("BLUEBUBBLES_URL")
                    .expect("BLUEBUBBLES_URL must be set"),
                password: std::env::var("BLUEBUBBLES_PASSWORD")
                    .expect("BLUEBUBBLES_PASSWORD must be set"),
                listen_host: std::env::var("BRIDGE_HOST")
                    .unwrap_or_else(|_| "0.0.0.0".to_string()),
                listen_port: std::env::var("BRIDGE_PORT")
                    .unwrap_or_else(|_| "8090".to_string())
                    .parse()
                    .expect("BRIDGE_PORT must be a valid port number"),
            },
            "slack" => MessagingBackend::Slack {
                bot_token: std::env::var("SLACK_BOT_TOKEN")
                    .expect("SLACK_BOT_TOKEN must be set"),
                app_token: std::env::var("SLACK_APP_TOKEN")
                    .expect("SLACK_APP_TOKEN must be set"),
            },
            other => panic!("Unknown MESSAGING_BACKEND: {}", other),
        };

        Self {
            bridge: BridgeConfig {
                ollama_url: std::env::var("OLLAMA_URL")
                    .unwrap_or_else(|_| "http://localhost:11434".to_string()),
                ollama_model: std::env::var("OLLAMA_MODEL")
                    .unwrap_or_else(|_| "llama3.2".to_string()),
                system_prompt: std::env::var("SYSTEM_PROMPT").unwrap_or_else(|_| {
                    "You are a helpful assistant. Keep responses concise."
                        .to_string()
                }),
            },
            messaging,
        }
    }
}
