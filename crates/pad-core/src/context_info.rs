//! What the app knows about a session's context window, from real sources only.
//!
//! Prime Agent does not report context usage over ACP today (docs/backend-spec.md, U10 is the
//! upstream ask). What it does send, and what the app reads:
//! - `session_info_update` with `_meta["ai.primeintellect.prime-agent"].compaction`
//!   (`tokensBefore`, `summary`) each time it compacts the conversation
//!   (pa-daemon `wire_events.rs`, `compaction_end`).
//! - The context window of the current model, from the provider's own model list (the
//!   Settings › Providers catalog, `crate::model_catalog`), when the provider states it.
//!
//! When Prime Agent adopts U10 (per-turn usage on the `session/prompt` result's `_meta`), the
//! ring and the Context tab fill from it with no other change; until then they say plainly that
//! usage is not reported. Nothing here estimates tokens.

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

/// Token usage reported with a turn (U10's proposed shape:
/// `result._meta["ai.primeintellect.prime-agent"].usage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Tokens sent with the last request: what the window held.
    pub input: u64,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    /// The window, when the engine states it with the usage.
    pub window: Option<u64>,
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

/// The usage on a `session/prompt` result, if the engine sends it.
pub fn usage(result: &Value) -> Option<Usage> {
    let u = result["_meta"][NAMESPACE].get("usage").filter(|u| u.is_object())?;
    Some(Usage {
        input: u["inputTokens"].as_u64()?,
        output: u["outputTokens"].as_u64(),
        cache_read: u["cacheReadTokens"].as_u64(),
        window: u["contextWindow"].as_u64(),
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
    fn ledger_measures_against_the_best_window() {
        let mut ledger = Ledger { usage: Some(Usage { input: 50_000, output: None, cache_read: None, window: None }), ..Ledger::default() };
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
