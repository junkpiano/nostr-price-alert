use std::collections::HashMap;

use anyhow::{Context, Result, anyhow, bail};
use futures::future::join_all;
use reqwest::StatusCode;
use serde::Deserialize;

use crate::config::{CryptoAsset, RetryConfig};
use crate::models::{CryptoQuote, Market, StockQuote};
use crate::retry::retry_async;

const YAHOO_CHART_URL: &str = "https://query1.finance.yahoo.com/v8/finance/chart";
const COINGECKO_MARKETS_URL: &str = "https://api.coingecko.com/api/v3/coins/markets";
const COINGECKO_CHART_URL: &str = "https://api.coingecko.com/api/v3/coins";

#[derive(Clone)]
pub struct MarketDataClient {
    http: reqwest::Client,
    retry: RetryConfig,
}

impl MarketDataClient {
    pub fn new(retry: RetryConfig) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent("nostr-movers-bot/0.1")
            .build()
            .context("failed to create HTTP client")?;
        Ok(Self { http, retry })
    }

    pub async fn fetch_stock_quotes(&self, market: Market, symbols: &[String]) -> Result<Vec<StockQuote>> {
        let futures = symbols.iter().map(|raw_symbol| {
            let symbol = raw_symbol.clone();
            async move {
                let fetch_symbol = normalize_stock_symbol(market, &symbol);
                self.fetch_stock_quote(&symbol, &fetch_symbol).await
            }
        });

        let results = join_all(futures).await;
        let mut out = Vec::new();

        for result in results {
            match result {
                Ok(quote) => out.push(quote),
                Err(err) => {
                    tracing::warn!(error = %err, "stock quote skipped due to fetch/parse failure");
                }
            }
        }

        if out.is_empty() {
            bail!("no valid stock quotes fetched");
        }

        Ok(out)
    }

    pub async fn fetch_crypto_quotes(
        &self,
        assets: &[CryptoAsset],
        quote_currency: &str,
    ) -> Result<Vec<CryptoQuote>> {
        if assets.is_empty() {
            bail!("crypto asset list is empty");
        }

        let id_by_symbol: HashMap<String, String> = assets
            .iter()
            .map(|asset| {
                let id = asset
                    .provider_id
                    .clone()
                    .unwrap_or_else(|| asset.symbol.to_lowercase());
                (asset.symbol.to_uppercase(), id)
            })
            .collect();

        let ids = id_by_symbol.values().cloned().collect::<Vec<_>>().join(",");
        let resp = self
            .http
            .get(COINGECKO_MARKETS_URL)
            .query(&[
                ("vs_currency", quote_currency),
                ("ids", ids.as_str()),
                ("price_change_percentage", "1h,24h"),
            ])
            .send()
            .await
            .context("failed to call CoinGecko markets endpoint")?;

        if !resp.status().is_success() {
            bail!("CoinGecko markets failed with status {}", resp.status());
        }

        let payload = resp
            .json::<Vec<CoinGeckoMarket>>()
            .await
            .context("failed to parse CoinGecko markets response")?;

        let by_id = payload
            .into_iter()
            .map(|row| (row.id.clone(), row))
            .collect::<HashMap<_, _>>();

        let mut out = Vec::new();

        for (symbol, id) in id_by_symbol {
            let Some(row) = by_id.get(&id) else {
                tracing::warn!(symbol, id, "missing asset in CoinGecko response");
                continue;
            };

            let mut pct1h = row.price_change_percentage_1h_in_currency;
            let mut pct24h = row.price_change_percentage_24h_in_currency;

            if pct1h.is_none() || pct24h.is_none() {
                match self.fetch_crypto_fallback_changes(&id, quote_currency).await {
                    Ok((fallback_1h, fallback_24h)) => {
                        pct1h = pct1h.or(Some(fallback_1h));
                        pct24h = pct24h.or(Some(fallback_24h));
                    }
                    Err(err) => {
                        tracing::warn!(symbol, id, error = %err, "crypto fallback change calc failed");
                    }
                }
            }

            out.push(CryptoQuote {
                symbol,
                provider_id: id,
                price: row.current_price,
                pct_change_1h: pct1h,
                pct_change_24h: pct24h,
            });
        }

        if out.is_empty() {
            bail!("no valid crypto quotes fetched");
        }

        Ok(out)
    }

    async fn fetch_stock_quote(&self, display_symbol: &str, fetch_symbol: &str) -> Result<StockQuote> {
        let quote = retry_async(self.retry.max_retries, self.retry.initial_backoff_ms, |_| async {
            self.fetch_stock_quote_once(display_symbol, fetch_symbol).await
        })
        .await
        .with_context(|| format!("failed to fetch stock quote for {}", display_symbol))?;

        Ok(quote)
    }

    async fn fetch_stock_quote_once(&self, display_symbol: &str, fetch_symbol: &str) -> Result<StockQuote> {
        let url = format!("{YAHOO_CHART_URL}/{fetch_symbol}");
        let response = self
            .http
            .get(url)
            .query(&[("interval", "1d"), ("range", "5d")])
            .send()
            .await
            .context("failed to call Yahoo chart endpoint")?;

        if response.status() == StatusCode::NOT_FOUND {
            bail!("symbol not found: {}", fetch_symbol);
        }

        if !response.status().is_success() {
            bail!("Yahoo chart failed with status {}", response.status());
        }

        let body = response
            .json::<YahooChartResponse>()
            .await
            .context("failed to parse Yahoo chart response")?;

        let result = body
            .chart
            .result
            .and_then(|mut r| r.drain(..).next())
            .ok_or_else(|| anyhow!("missing result in Yahoo response"))?;

        let quote = result
            .indicators
            .quote
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("missing quote array in Yahoo response"))?;

        let closes = quote.close.into_iter().flatten().collect::<Vec<_>>();

        if closes.len() < 2 {
            bail!("not enough close values for {}", fetch_symbol);
        }

        let close = closes[closes.len() - 1];
        let prev_close = closes[closes.len() - 2];

        if prev_close == 0.0 {
            bail!("prev_close is zero for {}", fetch_symbol);
        }

        let volume = quote
            .volume
            .and_then(|rows| rows.into_iter().flatten().last())
            .map(|v| v as f64);

        Ok(StockQuote {
            symbol: display_symbol.to_uppercase(),
            close,
            prev_close,
            volume,
        })
    }

    async fn fetch_crypto_fallback_changes(&self, id: &str, quote_currency: &str) -> Result<(f64, f64)> {
        let url = format!("{COINGECKO_CHART_URL}/{id}/market_chart");
        let response = self
            .http
            .get(url)
            .query(&[("vs_currency", quote_currency), ("days", "2"), ("interval", "hourly")])
            .send()
            .await
            .context("failed to call CoinGecko market_chart endpoint")?;

        if !response.status().is_success() {
            bail!("CoinGecko market_chart failed with status {}", response.status());
        }

        let body = response
            .json::<CoinGeckoChart>()
            .await
            .context("failed to parse CoinGecko market_chart response")?;

        if body.prices.len() < 2 {
            bail!("insufficient chart points from CoinGecko");
        }

        let latest = body
            .prices
            .last()
            .copied()
            .ok_or_else(|| anyhow!("missing latest price in market chart"))?;

        let pct_1h = calc_change_from_history(&body.prices, latest, 1)
            .ok_or_else(|| anyhow!("failed to derive 1h change from market chart"))?;
        let pct_24h = calc_change_from_history(&body.prices, latest, 24)
            .ok_or_else(|| anyhow!("failed to derive 24h change from market chart"))?;

        Ok((pct_1h, pct_24h))
    }
}

fn normalize_stock_symbol(market: Market, raw_symbol: &str) -> String {
    match market {
        Market::JpStock => {
            if raw_symbol.chars().all(|c| c.is_ascii_digit()) {
                format!("{}.T", raw_symbol)
            } else {
                raw_symbol.to_string()
            }
        }
        Market::UsStock | Market::Crypto => raw_symbol.to_string(),
    }
}

fn calc_change_from_history(points: &[[f64; 2]], latest: [f64; 2], hours_back: i64) -> Option<f64> {
    let target_ms = latest[0] - (hours_back * 3600 * 1000) as f64;
    let maybe_prev = points
        .iter()
        .rev()
        .find(|p| p[0] <= target_ms)
        .or_else(|| points.first())?;

    let prev_price = maybe_prev[1];
    if prev_price == 0.0 {
        return None;
    }

    Some((latest[1] - prev_price) / prev_price * 100.0)
}

#[derive(Debug, Deserialize)]
struct YahooChartResponse {
    chart: YahooChart,
}

#[derive(Debug, Deserialize)]
struct YahooChart {
    result: Option<Vec<YahooResult>>,
}

#[derive(Debug, Deserialize)]
struct YahooResult {
    indicators: YahooIndicators,
}

#[derive(Debug, Deserialize)]
struct YahooIndicators {
    quote: Vec<YahooQuote>,
}

#[derive(Debug, Deserialize)]
struct YahooQuote {
    close: Vec<Option<f64>>,
    volume: Option<Vec<Option<u64>>>,
}

#[derive(Debug, Deserialize)]
struct CoinGeckoMarket {
    id: String,
    current_price: f64,
    price_change_percentage_1h_in_currency: Option<f64>,
    price_change_percentage_24h_in_currency: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct CoinGeckoChart {
    prices: Vec<[f64; 2]>,
}
