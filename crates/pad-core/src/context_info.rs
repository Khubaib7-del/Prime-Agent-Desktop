//! What the app knows about a session's context window, from real sources only.
//!
//! Prime Agent v0.10.8+ emits standard ACP `usage_update` notifications (`used`, `size`, `cost`)
//! and attaches top-level `usage` (`inputTokens`, `outputTokens`, `cachedReadTokens`,
//! `cachedWriteTokens`, `totalTokens`) on `session/prompt` responses (U10). It also emits:
//! - `session_info_update` with `_meta["ai.primeintellect.prime-agent"].compaction`
//!   (`tokensBefore`, `summary`) each time it compacts the conversation
//!   (pa-daemon `wire_events.rs`, `compaction_end`).
//! - The context window of the current model, from the provider's own model list (the
//!   Settings › Providers catalog, `crate::model_catalog`), when the provider states it.
//!
//! Nothing here estimates or fabricates tokens or cost.

use prime_ui_core::{
    ClockMs,
    composer::context::{CategoryUsage, ContextCategory, ContextUsage},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Prime Agent's `_meta` namespace.
pub const NAMESPACE: &str = "ai.primeintellect.prime-agent";

/// One compaction Prime Agent reported.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compaction {
    pub tokens_before: Option<u64>,
    pub summary: Option<String>,
}

/// Token usage & cost reported with a turn (`usage_update` notification and/or
/// `session/prompt` `usage` / legacy `_meta["ai.primeintellect.prime-agent"].usage`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    /// Tokens sent with the last request: what the window held (`used` or `inputTokens`).
    pub input: u64,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    pub total: Option<u64>,
    /// The window (`size` or `contextWindow`), when the engine states it with the usage.
    pub window: Option<u64>,
    /// Cumulative session cost in micro-dollars (1e-6 USD) to preserve `Eq`.
    pub cost_micros: Option<u64>,
}

impl Usage {
    /// Cumulative session cost in USD when reported by the engine.
    pub fn cost_usd(&self) -> Option<f64> {
        self.cost_micros.map(|m| m as f64 / 1_000_000.0)
    }

    /// Merges a newer usage update into an existing snapshot so split frames (`usage_update`
    /// carrying `size`/`cost` followed by `session/prompt` carrying `output`/`cache_read`/`cache_write`)
    /// preserve every real field without fabricating anything.
    pub fn merged_with(self, newer: Self) -> Self {
        Self {
            input: newer.input,
            output: newer.output.or(self.output),
            cache_read: newer.cache_read.or(self.cache_read),
            cache_write: newer.cache_write.or(self.cache_write),
            total: newer.total.or(self.total),
            window: newer.window.or(self.window),
            cost_micros: newer.cost_micros.or(self.cost_micros),
        }
    }
}

fn usd_to_micros(v: f64) -> Option<u64> {
    (v.is_finite() && v >= 0.0).then(|| (v * 1_000_000.0).round() as u64)
}

/// The compaction in a `session/update` payload, if it carries one.
pub fn compaction(update: &Value) -> Option<Compaction> {
    if update["sessionUpdate"].as_str() != Some("session_info_update") {
        return None;
    }
    let c = update["_meta"][NAMESPACE].get("compaction").filter(|c| c.is_object())?;
    Some(Compaction {
        tokens_before: c["tokensBefore"].as_u64(),
        summary: c["summary"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned),
    })
}

/// The usage in a standard ACP `usage_update` notification (Prime Agent v0.10.8+ U10).
pub fn usage_update(update: &Value) -> Option<Usage> {
    if update["sessionUpdate"].as_str() != Some("usage_update") {
        return None;
    }
    let input = update["used"].as_u64()?;
    let window = update["size"].as_u64().filter(|&n| n > 0);
    let cost_micros = update["cost"]["amount"].as_f64().and_then(usd_to_micros);
    Some(Usage {
        input,
        window,
        cost_micros,
        ..Usage::default()
    })
}

/// The usage on a `session/prompt` result, reading standard ACP top-level `result.usage`
/// (Prime Agent v0.10.8+) or legacy `result._meta["ai.primeintellect.prime-agent"].usage`.
pub fn usage(result: &Value) -> Option<Usage> {
    let u = result
        .get("usage")
        .filter(|u| u.is_object())
        .or_else(|| result["_meta"][NAMESPACE].get("usage").filter(|u| u.is_object()))?;
    Some(Usage {
        input: u["inputTokens"].as_u64()?,
        output: u["outputTokens"].as_u64(),
        cache_read: u["cachedReadTokens"].as_u64().or_else(|| u["cacheReadTokens"].as_u64()),
        cache_write: u["cachedWriteTokens"].as_u64().or_else(|| u["cacheWriteTokens"].as_u64()),
        total: u["totalTokens"].as_u64(),
        window: u["contextWindow"].as_u64().filter(|&n| n > 0),
        cost_micros: u["cost"]["amount"]
            .as_f64()
            .or_else(|| u["costUsd"].as_f64())
            .and_then(usd_to_micros),
    })
}

/// A session's context facts as they arrived.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ledger {
    pub compactions: Vec<Compaction>,
    pub usage: Option<Usage>,
}

impl Ledger {
    /// Records a real usage event, merging fields across `usage_update` and `session/prompt.usage`.
    pub fn record_usage(&mut self, incoming: Usage) {
        self.usage = Some(match self.usage {
            Some(prev) => prev.merged_with(incoming),
            None => incoming,
        });
    }
    /// The window to measure against: the engine's own figure, else the model list's.
    pub fn window(&self, catalog_window: Option<u64>) -> Option<u64> {
        self.usage.and_then(|u| u.window).or(catalog_window)
    }

    /// The meter's report (the kit's `ContextUsage`), only when usage was reported. The engine
    /// gives one total, so it is one "History" share; no breakdown is invented.
    pub fn meter(&self, catalog_window: Option<u64>, at: ClockMs) -> Option<ContextUsage> {
        let usage = self.usage?;
        let clamp = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        Some(ContextUsage {
            window: self.window(catalog_window).map(clamp),
            categories: vec![CategoryUsage { category: ContextCategory::History, tokens: clamp(usage.input) }],
            exact: true,
            at,
        })
    }

    /// The share of the window in use, when both are known (may pass 1.0).
    pub fn ratio(&self, catalog_window: Option<u64>) -> Option<f32> {
        let usage = self.usage?;
        let window = self.window(catalog_window)?;
        Some(usage.input as f32 / window.max(1) as f32)
    }
}

/// `1.2 MB`, `340 KB`, `12 B`.
pub fn human_bytes(n: u64) -> String {
    const KB: f64 = 1024.;
    let f = n as f64;
    if f < KB {
        format!("{n} B")
    } else if f < KB * KB {
        format!("{:.0} KB", (f / KB).max(1.))
    } else if f < KB * KB * KB {
        let mb = f / KB / KB;
        if mb < 10. { format!("{mb:.1} MB") } else { format!("{mb:.0} MB") }
    } else {
        format!("{:.1} GB", f / KB / KB / KB)
    }
}

/// Tokens as `128K`, `4M`, `1.05M` (the kit's `format_tokens`, upper-case `K`).
pub fn tokens(n: u64) -> String {
    prime_ui_core::text::format_tokens(n, false).to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_prime_agents_compaction_frame() {
        // The frame pa-daemon publishes for `compaction_end` (wire_events.rs).
        let update = json!({"sessionUpdate":"session_info_update",
            "_meta":{"ai.primeintellect.prime-agent":{"compaction":{"tokensBefore":182_400,"summary":"Kept the plan"},"promptTurnId":3}}});
        assert_eq!(
            compaction(&update),
            Some(Compaction { tokens_before: Some(182_400), summary: Some("Kept the plan".into()) })
        );
        // Subagent rows are not a compaction.
        let roster = json!({"sessionUpdate":"session_info_update","_meta":{"ai.primeintellect.prime-agent":{"subagents":[]}}});
        assert_eq!(compaction(&roster), None);
        assert_eq!(compaction(&json!({"sessionUpdate":"agent_message_chunk"})), None);
    }

    #[test]
    fn usage_only_when_the_engine_sends_it() {
        assert_eq!(usage(&json!({"stopReason":"end_turn"})), None);
        let result = json!({"stopReason":"end_turn","_meta":{"ai.primeintellect.prime-agent":{"usage":{
            "inputTokens":51_234,"outputTokens":2_210,"cacheReadTokens":40_000}}}});
        let u = usage(&result).unwrap();
        assert_eq!((u.input, u.output, u.cache_read, u.window), (51_234, Some(2_210), Some(40_000), None));
    }

    #[test]
    fn ledger_reports_nothing_without_usage() {
        let ledger = Ledger::default();
        assert_eq!(ledger.ratio(Some(200_000)), None);
        assert_eq!(ledger.meter(Some(200_000), ClockMs(0)), None);
        assert_eq!(ledger.window(Some(200_000)), Some(200_000));
    }

    #[test]
    fn reads_v0108_usage_update_and_top_level_prompt_usage() {
        let upd = json!({
            "sessionUpdate": "usage_update",
            "used": 180,
            "size": 128_000,
            "cost": { "amount": 0.0025, "currency": "USD" }
        });
        let u1 = usage_update(&upd).unwrap();
        assert_eq!(u1.input, 180);
        assert_eq!(u1.window, Some(128_000));
        assert_eq!(u1.cost_micros, Some(2_500));
        assert!((u1.cost_usd().unwrap() - 0.0025).abs() < 1e-9);

        let prompt_res = json!({
            "stopReason": "end_turn",
            "usage": {
                "inputTokens": 210,
                "outputTokens": 45,
                "cachedReadTokens": 120,
                "cachedWriteTokens": 30,
                "totalTokens": 255
            }
        });
        let u2 = usage(&prompt_res).unwrap();
        assert_eq!(u2.input, 210);
        assert_eq!(u2.output, Some(45));
        assert_eq!(u2.cache_read, Some(120));
        assert_eq!(u2.cache_write, Some(30));
        assert_eq!(u2.total, Some(255));

        let mut ledger = Ledger::default();
        ledger.record_usage(u1);
        ledger.record_usage(u2);
        let merged = ledger.usage.unwrap();
        assert_eq!(merged.input, 210);
        assert_eq!(merged.window, Some(128_000));
        assert_eq!(merged.cost_micros, Some(2_500));
        assert_eq!(merged.output, Some(45));
        assert_eq!(merged.cache_read, Some(120));
    }

    #[test]
    fn ledger_measures_against_the_best_window() {
        let mut ledger = Ledger {
            usage: Some(Usage {
                input: 50_000,
                ..Usage::default()
            }),
            ..Ledger::default()
        };
        assert_eq!(ledger.ratio(Some(200_000)), Some(0.25));
        assert_eq!(ledger.ratio(None), None);
        let meter = ledger.meter(Some(200_000), ClockMs(5)).unwrap();
        assert_eq!(meter.used(), 50_000);
        assert_eq!(meter.ratio(), Some(0.25));
        // The engine's own window wins over the model list.
        ledger.usage.as_mut().unwrap().window = Some(100_000);
        assert_eq!(ledger.ratio(Some(200_000)), Some(0.5));
    }

    #[test]
    fn sizes_and_tokens_read_short() {
        assert_eq!(human_bytes(12), "12 B");
        assert_eq!(human_bytes(340 * 1024), "340 KB");
        assert_eq!(human_bytes(1_258_291), "1.2 MB");
        assert_eq!(human_bytes(25 * 1024 * 1024), "25 MB");
        assert_eq!(tokens(128_000), "128K");
        assert_eq!(tokens(4_000_000), "4M");
    }
}
