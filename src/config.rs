/// Application configuration
pub struct Config {
    pub bluebubbles_url: String,
    pub bluebubbles_password: String,
    pub ollama_url: String,
    pub ollama_model: String,
    pub bridge_host: String,
    pub bridge_port: u16,
    pub system_prompt: String,
}

impl Config {
    /// Load configuration from environment variables.
    pub fn from_env() -> Self {
        Self {
            bluebubbles_url: std::env::var("BLUEBUBBLES_URL").expect("BLUEBUBBLES_URL must be set"),
            bluebubbles_password: std::env::var("BLUEBUBBLES_PASSWORD")
                .expect("BLUEBUBBLES_PASSWORD must be set"),
            ollama_url: std::env::var("OLLAMA_URL")
                .unwrap_or_else(|_| "http://localhost:11434".to_string()),
            ollama_model: std::env::var("OLLAMA_MODEL").unwrap_or_else(|_| "llama3.2".to_string()),
            bridge_host: std::env::var("BRIDGE_HOST").unwrap_or_else(|_| "0.0.0.0".to_string()),
            bridge_port: std::env::var("BRIDGE_PORT")
                .unwrap_or_else(|_| "8090".to_string())
                .parse() // str → u16
                .expect("BRIDGE_PORT must be a valid port number"),
            system_prompt: std::env::var("SYSTEM_PROMPT").unwrap_or_else(|_| {
                "You are a helpful assistant responding via iMessage. \
                     Keep responses concise."
                    .to_string()
            }),
        }
    }
}
