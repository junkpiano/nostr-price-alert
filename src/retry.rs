use std::future::Future;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::time::sleep;

pub async fn retry_async<F, Fut, T>(max_retries: u32, initial_backoff_ms: u64, mut op: F) -> Result<T>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<T>>,
{
    let mut attempt = 0;
    loop {
        attempt += 1;
        match op(attempt).await {
            Ok(v) => return Ok(v),
            Err(err) if attempt <= max_retries => {
                let backoff = initial_backoff_ms.saturating_mul(2_u64.saturating_pow(attempt - 1));
                tracing::warn!(attempt, backoff_ms = backoff, error = %err, "retrying operation");
                sleep(Duration::from_millis(backoff)).await;
            }
            Err(err) => {
                return Err(err).with_context(|| format!("operation failed after {} attempts", attempt));
            }
        }
    }
}
