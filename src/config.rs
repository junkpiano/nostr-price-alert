use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    pub jp_stock: Option<StockMarketConfig>,
    pub us_stock: Option<StockMarketConfig>,
    pub crypto: Option<CryptoMarketConfig>,
    pub nostr: NostrConfig,
    #[serde(default)]
    pub schedule: ScheduleConfig,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub retry: RetryConfig,
}

impl AppConfig {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read config file: {}", path.display()))?;
        let cfg = serde_yaml::from_str::<Self>(&raw)
            .with_context(|| format!("failed to parse YAML config: {}", path.display()))?;
        Ok(cfg)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct StockMarketConfig {
    pub symbols: Vec<String>,
    #[serde(default = "default_top_k")]
    pub top_k: usize,
    #[serde(default = "default_bottom_k")]
    pub bottom_k: usize,
    pub threshold_pct: Option<f64>,
    #[serde(default)]
    pub filters: StockFilters,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CryptoMarketConfig {
    pub assets: Vec<CryptoAsset>,
    #[serde(default = "default_top_k")]
    pub top_k: usize,
    #[serde(default = "default_bottom_k")]
    pub bottom_k: usize,
    pub threshold_pct: Option<f64>,
    #[serde(default = "default_quote_currency")]
    pub quote_currency: String,
    #[serde(default = "default_crypto_periods")]
    pub periods: Vec<CryptoPeriod>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CryptoAsset {
    pub symbol: String,
    pub provider_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct StockFilters {
    pub min_volume: Option<f64>,
    pub min_price: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CryptoPeriod {
    #[serde(rename = "1h")]
    OneHour,
    #[serde(rename = "24h")]
    OneDay,
}

impl CryptoPeriod {
    pub fn as_label(&self) -> &'static str {
        match self {
            Self::OneHour => "1h",
            Self::OneDay => "24h",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct NostrConfig {
    pub relays: Vec<String>,
    #[serde(default = "default_private_key_env")]
    pub private_key_env: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ScheduleConfig {
    pub jp_post_time_jst: Option<String>,
    pub us_post_time_jst: Option<String>,
    pub crypto_every_minutes: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StorageConfig {
    #[serde(default = "default_db_path")]
    pub sqlite_path: PathBuf,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            sqlite_path: default_db_path(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RetryConfig {
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    #[serde(default = "default_initial_backoff_ms")]
    pub initial_backoff_ms: u64,
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self {
            max_retries: default_max_retries(),
            initial_backoff_ms: default_initial_backoff_ms(),
        }
    }
}

fn default_top_k() -> usize {
    3
}

fn default_bottom_k() -> usize {
    3
}

fn default_quote_currency() -> String {
    "usd".to_string()
}

fn default_private_key_env() -> String {
    "NOSTR_PRIVATE_KEY".to_string()
}

fn default_crypto_periods() -> Vec<CryptoPeriod> {
    vec![CryptoPeriod::OneHour]
}

fn default_db_path() -> PathBuf {
    PathBuf::from("data/movers_state.db")
}

fn default_max_retries() -> u32 {
    3
}

fn default_initial_backoff_ms() -> u64 {
    700
}
