// =============================================================================
// iMessage ↔ Ollama Bridge
// =============================================================================
//
// Architecture:
//
//   iPhone (iMessage) → BlueBubbles Server (Mac) → webhook POST → this bridge → Ollama
//                                                                    ↓
//   iPhone (iMessage) ← BlueBubbles Server (Mac) ← REST API call ← this bridge
//
mod bluebubbles;
mod config;
mod handler;
mod ollama;
mod state;

use axum::{Router, routing::get, routing::post};
use reqwest::Client;
use std::sync::Arc;
use tracing::info;

use crate::config::Config;
use crate::handler::handle_webhook;
use crate::state::AppState;

/// Simple health check — useful for verifying the bridge is running.
async fn health() -> &'static str {
    "imessage-ollama-bridge is running"
}

#[tokio::main]
async fn main() {
    // Load .env file if present (does nothing if file doesn't exist)
    dotenvy::dotenv().ok();

    // Initialize the tracing subscriber for structured logging.
    // Reads RUST_LOG env var for filter level (e.g., RUST_LOG=debug).
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("imessage_ollama_bridge=info".parse().unwrap()),
        )
        .init();

    let config = Config::from_env();
    let bind_addr = format!("{}:{}", config.bridge_host, config.bridge_port);

    info!(
        ollama_url = %config.ollama_url,
        ollama_model = %config.ollama_model,
        bluebubbles_url = %config.bluebubbles_url,
        "Starting iMessage ↔ Ollama bridge"
    );

    let state = AppState {
        config: Arc::new(config),
        http_client: Client::new(),
    };

    let app = Router::new()
        .route("/webhook", post(handle_webhook))
        .route("/health", get(health))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&bind_addr)
        .await
        .expect("Failed to bind to address");

    info!(address = %bind_addr, "Bridge is listening");
    info!(
        "Configure BlueBubbles webhook to POST to: http://<this-host>:{}/webhook",
        bind_addr.split(':').next_back().unwrap_or("8090")
    );

    axum::serve(listener, app).await.expect("Server error");
}
