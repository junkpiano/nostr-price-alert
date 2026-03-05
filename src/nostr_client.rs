use std::env;

use anyhow::{Context, Result, bail};
use nostr_sdk::{Client, Keys};

use crate::config::{NostrConfig, RetryConfig};
use crate::retry::retry_async;

#[derive(Clone)]
pub struct NostrPublisher {
    cfg: NostrConfig,
}

impl NostrPublisher {
    pub fn new(cfg: NostrConfig) -> Self {
        Self { cfg }
    }

    pub async fn publish_text(&self, content: &str, retry_cfg: &RetryConfig) -> Result<String> {
        let secret = env::var(&self.cfg.private_key_env).with_context(|| {
            format!(
                "missing Nostr private key env var: {}",
                self.cfg.private_key_env
            )
        })?;

        let mut success = Vec::new();

        for relay in &self.cfg.relays {
            let relay = relay.clone();
            let secret = secret.clone();
            let content = content.to_string();

            let publish = retry_async(
                retry_cfg.max_retries,
                retry_cfg.initial_backoff_ms,
                |_| async {
                    publish_once(&relay, &secret, &content).await.with_context(|| {
                        format!("failed to publish to relay {}", relay)
                    })
                },
            )
            .await;

            match publish {
                Ok(event_id) => {
                    tracing::info!(relay, event_id, "nostr publish succeeded");
                    success.push(format!("{}:{}", relay, event_id));
                }
                Err(err) => {
                    tracing::warn!(relay, error = %err, "nostr publish failed on relay");
                }
            }
        }

        if success.is_empty() {
            bail!("publish failed on all relays");
        }

        Ok(success.join(","))
    }
}

async fn publish_once(relay: &str, secret: &str, content: &str) -> Result<String> {
    let keys = Keys::parse(secret).context("invalid Nostr private key format")?;
    let client = Client::new(keys);
    client
        .add_relay(relay)
        .await
        .with_context(|| format!("failed to add relay {}", relay))?;

    client.connect();

    let output = client
        .publish_text_note(content, [])
        .await
        .with_context(|| format!("failed to publish text note to {}", relay))?;

    let event_id = format!("{:?}", output);
    client.disconnect().await;

    Ok(event_id)
}
