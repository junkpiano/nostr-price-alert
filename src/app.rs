use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Asia::Tokyo;

use crate::config::{AppConfig, CryptoPeriod, StockMarketConfig};
use crate::data_client::MarketDataClient;
use crate::logic::{build_date_key, rank_movers, render_post};
use crate::models::{Candidate, Market, MarketPost};
use crate::nostr_client::NostrPublisher;
use crate::storage::PostedStore;

#[derive(Debug, Clone, Copy)]
pub enum RunTarget {
    All,
    Jp,
    Us,
    Crypto,
}

impl FromStr for RunTarget {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "all" => Ok(Self::All),
            "jp" => Ok(Self::Jp),
            "us" => Ok(Self::Us),
            "crypto" => Ok(Self::Crypto),
            _ => bail!("invalid market target: {} (expected: all|jp|us|crypto)", s),
        }
    }
}

pub struct App {
    cfg: AppConfig,
    data_client: MarketDataClient,
    storage: PostedStore,
    publisher: NostrPublisher,
}

impl App {
    pub fn new(cfg: AppConfig) -> Result<Self> {
        let data_client = MarketDataClient::new(cfg.retry.clone())?;
        let storage = PostedStore::open(&cfg.storage.sqlite_path)?;
        let publisher = NostrPublisher::new(cfg.nostr.clone());

        Ok(Self {
            cfg,
            data_client,
            storage,
            publisher,
        })
    }

    pub async fn run_once(&self, target: RunTarget) -> Result<()> {
        let now = Utc::now();

        match target {
            RunTarget::All => {
                self.run_jp_if_enabled(now).await?;
                self.run_us_if_enabled(now).await?;
                self.run_crypto_if_enabled(now).await?;
            }
            RunTarget::Jp => self.run_jp_if_enabled(now).await?,
            RunTarget::Us => self.run_us_if_enabled(now).await?,
            RunTarget::Crypto => self.run_crypto_if_enabled(now).await?,
        }

        Ok(())
    }

    pub async fn run_scheduler(&self) -> Result<()> {
        tracing::info!("scheduler started");
        let mut ticker = tokio::time::interval(Duration::from_secs(60));

        loop {
            ticker.tick().await;
            let now = Utc::now();
            let now_jst = now.with_timezone(&Tokyo);

            if self.should_run_daily(now_jst.hour(), now_jst.minute(), self.cfg.schedule.jp_post_time_jst.as_deref())
            {
                self.run_jp_if_enabled(now).await?;
            }

            if self.should_run_daily(now_jst.hour(), now_jst.minute(), self.cfg.schedule.us_post_time_jst.as_deref())
            {
                self.run_us_if_enabled(now).await?;
            }

            if let Some(every) = self.cfg.schedule.crypto_every_minutes {
                if every > 0 && (now_jst.minute() as u64) % every == 0 {
                    self.run_crypto_if_enabled(now).await?;
                }
            }
        }
    }

    async fn run_jp_if_enabled(&self, now: DateTime<Utc>) -> Result<()> {
        let Some(cfg) = self.cfg.jp_stock.as_ref() else {
            return Ok(());
        };

        self.run_stock_market(Market::JpStock, cfg, now).await
    }

    async fn run_us_if_enabled(&self, now: DateTime<Utc>) -> Result<()> {
        let Some(cfg) = self.cfg.us_stock.as_ref() else {
            return Ok(());
        };

        self.run_stock_market(Market::UsStock, cfg, now).await
    }

    async fn run_stock_market(&self, market: Market, cfg: &StockMarketConfig, now: DateTime<Utc>) -> Result<()> {
        if cfg.symbols.is_empty() {
            tracing::warn!(market = %market, "watchlist is empty, skipped");
            return Ok(());
        }

        let quotes = match self.data_client.fetch_stock_quotes(market, &cfg.symbols).await {
            Ok(q) => q,
            Err(err) => {
                tracing::warn!(market = %market, error = %err, "failed to fetch stock data, skipped");
                return Ok(());
            }
        };

        let candidates: Vec<Candidate> = quotes
            .into_iter()
            .filter(|q| cfg.filters.min_volume.map(|mv| q.volume.unwrap_or(0.0) >= mv).unwrap_or(true))
            .filter(|q| cfg.filters.min_price.map(|mp| q.close >= mp).unwrap_or(true))
            .map(|q| Candidate {
                symbol: q.symbol,
                pct_change: (q.close - q.prev_close) / q.prev_close * 100.0,
                price: Some(q.close),
                volume: q.volume,
            })
            .collect();

        let movers = rank_movers(
            candidates,
            cfg.symbols.len(),
            cfg.top_k,
            cfg.bottom_k,
            cfg.threshold_pct,
        );

        let period = "close";
        let post = MarketPost {
            market,
            period: period.to_string(),
            timestamp_utc: now,
            body: render_post(market, period, &movers, now),
            date_key: build_date_key(market, period, now),
        };

        self.publish_with_dedup(post).await
    }

    async fn run_crypto_if_enabled(&self, now: DateTime<Utc>) -> Result<()> {
        let Some(cfg) = self.cfg.crypto.as_ref() else {
            return Ok(());
        };

        if cfg.assets.is_empty() {
            tracing::warn!("crypto watchlist is empty, skipped");
            return Ok(());
        }

        let quotes = match self
            .data_client
            .fetch_crypto_quotes(&cfg.assets, &cfg.quote_currency)
            .await
        {
            Ok(q) => q,
            Err(err) => {
                tracing::warn!(error = %err, "failed to fetch crypto data, skipped");
                return Ok(());
            }
        };

        for period in &cfg.periods {
            let period_label = period.as_label();
            let candidates = quotes
                .iter()
                .filter_map(|q| {
                    let pct = match period {
                        CryptoPeriod::OneHour => q.pct_change_1h,
                        CryptoPeriod::OneDay => q.pct_change_24h,
                    }?;

                    Some(Candidate {
                        symbol: q.symbol.clone(),
                        pct_change: pct,
                        price: Some(q.price),
                        volume: None,
                    })
                })
                .collect::<Vec<_>>();

            let movers = rank_movers(
                candidates,
                cfg.assets.len(),
                cfg.top_k,
                cfg.bottom_k,
                cfg.threshold_pct,
            );

            let post = MarketPost {
                market: Market::Crypto,
                period: period_label.to_string(),
                timestamp_utc: now,
                body: render_post(Market::Crypto, period_label, &movers, now),
                date_key: build_date_key(Market::Crypto, period_label, now),
            };

            self.publish_with_dedup(post).await?;
        }

        Ok(())
    }

    async fn publish_with_dedup(&self, post: MarketPost) -> Result<()> {
        if post.body.trim().is_empty() {
            tracing::warn!(market = %post.market, period = post.period, "empty post body, skipped");
            return Ok(());
        }

        if self
            .storage
            .is_posted(post.market.short(), &post.period, &post.date_key)
            .with_context(|| {
                format!(
                    "failed to check posted state for {} {} {}",
                    post.market, post.period, post.date_key
                )
            })?
        {
            tracing::info!(
                market = %post.market,
                period = post.period,
                date_key = post.date_key,
                "already posted, skipped"
            );
            return Ok(());
        }

        let event_id = self
            .publisher
            .publish_text(&post.body, &self.cfg.retry)
            .await
            .with_context(|| {
                format!(
                    "failed to publish for {} {} {}",
                    post.market, post.period, post.date_key
                )
            })?;

        self.storage
            .mark_posted(post.market.short(), &post.period, &post.date_key, &event_id)
            .with_context(|| {
                format!(
                    "failed to persist posted state for {} {} {}",
                    post.market, post.period, post.date_key
                )
            })?;

        tracing::info!(
            market = %post.market,
            period = post.period,
            date_key = post.date_key,
            "post completed"
        );
        Ok(())
    }

    fn should_run_daily(&self, now_hour: u32, now_min: u32, schedule: Option<&str>) -> bool {
        let Some(schedule) = schedule else {
            return false;
        };

        let Some((target_hour, target_min)) = parse_hhmm(schedule) else {
            tracing::warn!(schedule, "invalid HH:MM format in schedule, skipped");
            return false;
        };

        now_hour == target_hour && now_min == target_min
    }
}

fn parse_hhmm(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.split_once(':')?;
    let hour = h.parse::<u32>().ok()?;
    let minute = m.parse::<u32>().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some((hour, minute))
}
