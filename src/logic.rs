use chrono::{DateTime, Utc};
use chrono_tz::{Asia::Tokyo, US::Eastern};

use crate::models::{Candidate, Market, Mover, Movers};

pub fn rank_movers(
    candidates: Vec<Candidate>,
    monitored_count: usize,
    top_k: usize,
    bottom_k: usize,
    threshold_pct: Option<f64>,
) -> Movers {
    let filtered: Vec<Candidate> = candidates
        .into_iter()
        .filter(|c| c.pct_change.is_finite())
        .filter(|c| {
            threshold_pct
                .map(|t| c.pct_change.abs() >= t)
                .unwrap_or(true)
        })
        .collect();

    let considered_count = filtered.len();

    let mut gainers = filtered.clone();
    gainers.sort_by(|a, b| {
        b.pct_change
            .partial_cmp(&a.pct_change)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut losers = filtered;
    losers.sort_by(|a, b| {
        a.pct_change
            .partial_cmp(&b.pct_change)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let gainers = gainers
        .into_iter()
        .take(top_k)
        .map(|c| Mover {
            symbol: c.symbol,
            pct_change: c.pct_change,
        })
        .collect();

    let losers = losers
        .into_iter()
        .take(bottom_k)
        .map(|c| Mover {
            symbol: c.symbol,
            pct_change: c.pct_change,
        })
        .collect();

    Movers {
        gainers,
        losers,
        monitored_count,
        considered_count,
    }
}

pub fn render_post(market: Market, period: &str, movers: &Movers, now_utc: DateTime<Utc>) -> String {
    let title = match market {
        Market::JpStock => "🇯🇵 JP Market Movers (Close)",
        Market::UsStock => "🇺🇸 US Market Movers (Close)",
        Market::Crypto => {
            if period == "24h" {
                "🚨 Crypto Movers (24h)"
            } else {
                "🚨 Crypto Movers (1h)"
            }
        }
    };

    let basis = match market {
        Market::JpStock | Market::UsStock => "前日終値比",
        Market::Crypto => {
            if period == "24h" {
                "24h騰落率"
            } else {
                "1h騰落率"
            }
        }
    };

    let dt_line = match market {
        Market::JpStock => format!("{} (JST)", now_utc.with_timezone(&Tokyo).format("%Y-%m-%d %H:%M")),
        Market::UsStock => format!("{} (ET)", now_utc.with_timezone(&Eastern).format("%Y-%m-%d %H:%M")),
        Market::Crypto => format!("{} (UTC)", now_utc.format("%Y-%m-%d %H:%M")),
    };

    [
        title.to_string(),
        format!("監視: {}銘柄 / 集計: {}銘柄", movers.monitored_count, movers.considered_count),
        format!("📈 急騰: {}", format_movers(&movers.gainers)),
        format!("📉 急落: {}", format_movers(&movers.losers)),
        format!("基準: {} / 時刻: {}", basis, dt_line),
    ]
    .join("\n")
}

pub fn build_date_key(market: Market, period: &str, now_utc: DateTime<Utc>) -> String {
    match market {
        Market::JpStock | Market::UsStock => now_utc.with_timezone(&Tokyo).format("%Y-%m-%d").to_string(),
        Market::Crypto => {
            if period == "1h" {
                now_utc.with_timezone(&Tokyo).format("%Y-%m-%dT%H").to_string()
            } else {
                now_utc.with_timezone(&Tokyo).format("%Y-%m-%d").to_string()
            }
        }
    }
}

fn format_movers(movers: &[Mover]) -> String {
    if movers.is_empty() {
        return "該当なし".to_string();
    }

    movers
        .iter()
        .map(|m| format!("{} ({:+.2}%)", m.symbol, m.pct_change))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    #[test]
    fn ranking_and_threshold_work() {
        let c = vec![
            Candidate {
                symbol: "A".to_string(),
                pct_change: 4.0,
                price: Some(1.0),
                volume: Some(100.0),
            },
            Candidate {
                symbol: "B".to_string(),
                pct_change: -5.0,
                price: Some(1.0),
                volume: Some(100.0),
            },
            Candidate {
                symbol: "C".to_string(),
                pct_change: 1.0,
                price: Some(1.0),
                volume: Some(100.0),
            },
        ];

        let movers = rank_movers(c, 3, 2, 2, Some(3.0));
        assert_eq!(movers.considered_count, 2);
        assert_eq!(movers.gainers[0].symbol, "A");
        assert_eq!(movers.losers[0].symbol, "B");
    }

    #[test]
    fn render_contains_required_fields() {
        let movers = Movers {
            gainers: vec![Mover {
                symbol: "AAA".to_string(),
                pct_change: 3.2,
            }],
            losers: vec![Mover {
                symbol: "BBB".to_string(),
                pct_change: -2.4,
            }],
            monitored_count: 10,
            considered_count: 8,
        };

        let text = render_post(Market::JpStock, "close", &movers, Utc::now());
        assert!(text.contains("JP Market Movers"));
        assert!(text.contains("監視:"));
        assert!(text.contains("基準:"));
    }
}
