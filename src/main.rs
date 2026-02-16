// =============================================================================
// PingOllama
// =============================================================================
//
// Architecture:
//
//   [Messaging Platform] → MessagingService::run() → mpsc channel → bridge loop → Ollama
//                                                                        ↓
//   [Messaging Platform] ← MessageSender::send_message()            ← bridge loop
//
mod bridge;
mod config;
mod messaging;
mod ollama;

use reqwest::Client;
use tracing::{error, info};

use crate::config::{Config, MessagingBackend};
use crate::messaging::bluebubbles::{BlueBubblesConfig, BlueBubblesService};
use crate::messaging::slack::{SlackConfig, SlackService};
use crate::messaging::{IncomingMessage, MessagingService};
use crate::ollama::OllamaConfig;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("ping_ollama=info".parse().unwrap()),
        )
        .init();

    let config = Config::from_env();
    let http_client = Client::new();

    let ollama_config = OllamaConfig {
        url: config.bridge.ollama_url,
        model: config.bridge.ollama_model,
        system_prompt: config.bridge.system_prompt,
    };

    info!(
        ollama_url = %ollama_config.url,
        ollama_model = %ollama_config.model,
        "Starting PingOllama"
    );

    // Build the messaging service based on the configured backend
    match config.messaging {
        MessagingBackend::BlueBubbles {
            server_url,
            password,
            listen_host,
            listen_port,
        } => {
            let service = BlueBubblesService::new(
                BlueBubblesConfig {
                    server_url,
                    password,
                    listen_host,
                    listen_port,
                },
                http_client.clone(),
            );

            run_with_service(service, &ollama_config, &http_client).await;
        }
        MessagingBackend::Slack {
            bot_token,
            app_token,
        } => {
            let service = SlackService::new(
                SlackConfig {
                    bot_token,
                    app_token,
                },
                http_client.clone(),
            );

            run_with_service(service, &ollama_config, &http_client).await;
        }
    }
}

/// Wire up a messaging service with the bridge orchestrator and run both concurrently.
async fn run_with_service(
    service: impl MessagingService,
    ollama_config: &OllamaConfig,
    http_client: &Client,
) {
    let sender = service.sender();
    let (tx, rx) = tokio::sync::mpsc::channel::<IncomingMessage>(100);

    tokio::select! {
        result = service.run(tx) => {
            error!("Messaging service exited: {:?}", result);
        }
        _ = bridge::run_bridge(rx, sender, ollama_config, http_client) => {
            error!("Bridge loop exited unexpectedly");
        }
    }
}
