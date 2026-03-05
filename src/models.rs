use std::fmt;

use chrono::{DateTime, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Market {
    JpStock,
    UsStock,
    Crypto,
}

impl Market {
    pub fn short(&self) -> &'static str {
        match self {
            Self::JpStock => "JP",
            Self::UsStock => "US",
            Self::Crypto => "CRYPTO",
        }
    }
}

impl fmt::Display for Market {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.short())
    }
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub symbol: String,
    pub pct_change: f64,
    pub price: Option<f64>,
    pub volume: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Mover {
    pub symbol: String,
    pub pct_change: f64,
}

#[derive(Debug, Clone)]
pub struct Movers {
    pub gainers: Vec<Mover>,
    pub losers: Vec<Mover>,
    pub monitored_count: usize,
    pub considered_count: usize,
}

#[derive(Debug, Clone)]
pub struct MarketPost {
    pub market: Market,
    pub period: String,
    pub timestamp_utc: DateTime<Utc>,
    pub body: String,
    pub date_key: String,
}

#[derive(Debug, Clone)]
pub struct StockQuote {
    pub symbol: String,
    pub close: f64,
    pub prev_close: f64,
    pub volume: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct CryptoQuote {
    pub symbol: String,
    pub provider_id: String,
    pub price: f64,
    pub pct_change_1h: Option<f64>,
    pub pct_change_24h: Option<f64>,
}
