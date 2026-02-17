pub mod bluebubbles;
pub mod slack;

use std::future::Future;
use std::pin::Pin;
use tokio::sync::mpsc;

/// A message received from any messaging platform.
#[derive(Debug, Clone)]
pub struct IncomingMessage {
    /// Opaque conversation/chat identifier. Each backend defines its own format.
    /// The bridge treats this as opaque — it only passes it back to `send_message`.
    pub chat_id: String,
    /// The sender's display name or identifier, if available.
    pub sender: Option<String>,
    /// The text content of the message.
    pub text: String,
    /// Backend-specific thread identifier for threaded conversations.
    /// For Slack this is `thread_ts`. Backends without threading set this to `None`.
    pub thread_id: Option<String>,
    /// Conversation history for this thread, as (role, content) pairs.
    /// The backend fetches this from the platform API (e.g. Slack `conversations.replies`).
    /// Roles are "user" or "assistant". Does not include the system prompt.
    pub conversation_history: Vec<(String, String)>,
}

/// A message to send back through the messaging platform.
#[derive(Debug, Clone)]
pub struct OutgoingMessage {
    /// Must match the `chat_id` from the corresponding `IncomingMessage`.
    pub chat_id: String,
    /// The text content to send.
    pub text: String,
    /// If set, the backend should reply within this thread.
    /// e.g., for Slack this becomes the `thread_ts` parameter on `chat.postMessage`.
    pub thread_id: Option<String>,
}

pub type MessagingError = Box<dyn std::error::Error + Send + Sync>;

/// The core abstraction for any messaging platform.
///
/// Each implementation manages its own transport (HTTP server for webhooks,
/// websocket connection, long-polling, etc.) and pushes received messages
/// into the provided channel.
pub trait MessagingService: Send + Sync + 'static {
    /// Start receiving messages.
    ///
    /// The implementation should set up its transport, push each received
    /// `IncomingMessage` into `tx`, and run indefinitely. This future only
    /// resolves on fatal error or shutdown.
    ///
    /// Takes ownership of `self` so implementations can move into spawned tasks.
    /// Call `sender()` before `run()` to get the sending handle.
    fn run(
        self,
        tx: mpsc::Sender<IncomingMessage>,
    ) -> impl Future<Output = Result<(), MessagingError>> + Send;

    /// Get a clonable, object-safe handle for sending messages back.
    /// Must be called before `run()` consumes `self`.
    fn sender(&self) -> Box<dyn MessageSender>;
}

/// Object-safe handle for sending messages back through a messaging platform.
///
/// Separated from `MessagingService` because `run()` consumes `self` —
/// the orchestrator needs an independent handle for replies.
pub trait MessageSender: Send + Sync {
    fn send_message(
        &self,
        message: OutgoingMessage,
    ) -> Pin<Box<dyn Future<Output = Result<(), MessagingError>> + Send + '_>>;
}
