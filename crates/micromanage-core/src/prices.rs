//! Dollar estimates from a price table the user can edit. Tokens are the real
//! numbers; dollars are always an estimate.
//!
//! Each response is priced on its own, with its own model, so a run that mixed
//! models and a model with a long-prompt tier are priced correctly. Thinking is
//! part of output and is not priced again.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::run::Session;
use crate::transcript::Usage;

const DEFAULT_TABLE: &str = include_str!("../prices.toml");

/// Dollars per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write_5m: f64,
    pub cache_write_1h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LongPrompt {
    /// The tier applies when a response's prompt tokens are above this.
    pub above_tokens: u64,
    #[serde(flatten)]
    pub rates: Rates,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Price {
    #[serde(flatten)]
    pub rates: Rates,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long_prompt: Option<LongPrompt>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceTable {
    #[serde(default)]
    pub note: String,
    pub models: BTreeMap<String, Price>,
}

/// A dollar estimate and how many responses it could not price.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Estimate {
    pub dollars: f64,
    /// Responses whose model is not in the table. Their cost is not in `dollars`.
    pub unpriced: u32,
}

/// The table shipped with the app.
pub fn default_table() -> PriceTable {
    toml::from_str(DEFAULT_TABLE).expect("the shipped price table parses")
}

impl PriceTable {
    /// Reads a user's table. It replaces the default completely.
    pub fn load(path: &Path) -> Result<PriceTable, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        toml::from_str(&text).map_err(|e| format!("{} is not a price table: {e}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    /// The price for a model id: an exact key, else the longest key the id starts with.
    pub fn lookup(&self, model: &str) -> Option<&Price> {
        self.models.get(model).or_else(|| {
            self.models
                .iter()
                .filter(|(k, _)| model.starts_with(k.as_str()))
                .max_by_key(|(k, _)| k.len())
                .map(|(_, p)| p)
        })
    }

    /// One response's cost, or `None` when its model is not in the table.
    pub fn estimate_usage(&self, model: &str, usage: &Usage) -> Option<f64> {
        let price = self.lookup(model)?;
        let prompt = usage.input + usage.cache_read + usage.cache_write;
        let r = match price.long_prompt {
            Some(lp) if prompt > lp.above_tokens => lp.rates,
            _ => price.rates,
        };
        let one_hour = usage.cache_write_1h.unwrap_or(0).min(usage.cache_write);
        let five_min = usage.cache_write - one_hour;
        let per_m = |tokens: u64, rate: f64| tokens as f64 * rate / 1_000_000.0;
        Some(
            per_m(usage.input, r.input)
                + per_m(usage.output, r.output)
                + per_m(usage.cache_read, r.cache_read)
                + per_m(five_min, r.cache_write_5m)
                + per_m(one_hour, r.cache_write_1h),
        )
    }

    /// One agent's cost. Copies of messages owned by another file are skipped.
    pub fn estimate_agent(&self, session: &Session, agent: usize) -> Estimate {
        let a = &session.agents[agent];
        let mut e = Estimate::default();
        for r in a
            .transcript
            .responses()
            .filter(|r| !a.copies.contains(&r.message_id))
        {
            match self.estimate_usage(&r.model, &r.usage) {
                Some(d) => e.dollars += d,
                None => e.unpriced += 1,
            }
        }
        e
    }

    pub fn estimate_session(&self, session: &Session) -> Estimate {
        (0..session.agents.len())
            .map(|i| self.estimate_agent(session, i))
            .fold(Estimate::default(), |a, b| Estimate {
                dollars: a.dollars + b.dollars,
                unpriced: a.unpriced + b.unpriced,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u64 = 1_000_000;

    fn usage(
        input: u64,
        output: u64,
        cache_read: u64,
        cache_write: u64,
        one_hour: Option<u64>,
    ) -> Usage {
        Usage {
            input,
            output,
            cache_read,
            cache_write,
            cache_write_1h: one_hour,
            thinking: None,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn default_table_parses() {
        let t = default_table();
        assert_eq!(t.models["claude-opus-5-5"].rates.input, 4.0);
        assert!(t.note.contains("estimate") || t.note.contains("Check"));
        assert!(t.models["claude-haiku-5-5"].long_prompt.is_some());
    }

    #[test]
    fn estimate_known_model() {
        let t = default_table();
        let d = t
            .estimate_usage("claude-opus-5-5", &usage(M, M, M, M, Some(0)))
            .unwrap();
        assert!(close(d, 4.0 + 20.0 + 0.2 + 5.0), "{d}");
    }

    #[test]
    fn sonnet_5_5_cache_read_is_005x_input() {
        // The pricing page prices Opus 5.5 and Sonnet 5.5 cache hits at 0.05x input.
        let t = default_table();
        let d = t
            .estimate_usage("claude-sonnet-5-5", &usage(0, 0, M, 0, None))
            .unwrap();
        assert!(close(d, 0.1), "{d}");
    }

    #[test]
    fn one_hour_writes_use_their_rate() {
        let t = default_table();
        let d = t
            .estimate_usage("claude-opus-5-5", &usage(0, 0, 0, M, Some(M / 2)))
            .unwrap();
        assert!(close(d, 2.5 + 4.0), "{d}");
    }

    #[test]
    fn missing_breakdown_is_priced_at_5m() {
        let t = default_table();
        let d = t
            .estimate_usage("claude-opus-5-5", &usage(0, 0, 0, M, None))
            .unwrap();
        assert!(close(d, 5.0), "{d}");
    }

    #[test]
    fn unknown_model_is_none() {
        assert_eq!(
            default_table().estimate_usage("gpt-x", &usage(1, 1, 0, 0, None)),
            None
        );
    }

    #[test]
    fn prefix_lookup() {
        let t = default_table();
        assert_eq!(
            t.lookup("claude-sonnet-5-5-preview"),
            t.lookup("claude-sonnet-5-5")
        );
        // The longest key wins: claude-opus-5-5 over claude-opus-5.
        assert_eq!(t.lookup("claude-opus-5-5").unwrap().rates.input, 4.0);
        assert_eq!(t.lookup("claude-opus-5").unwrap().rates.input, 5.0);
        assert_eq!(t.lookup("<synthetic>"), None);
    }

    #[test]
    fn thinking_not_double_priced() {
        let t = default_table();
        let mut u = usage(0, M, 0, 0, None);
        let without = t.estimate_usage("claude-sonnet-5-5", &u).unwrap();
        u.thinking = Some(M / 2);
        assert_eq!(t.estimate_usage("claude-sonnet-5-5", &u).unwrap(), without);
    }

    #[test]
    fn long_prompt_tier() {
        let t = default_table();
        let short = t
            .estimate_usage("claude-haiku-5-5", &usage(100_000, 0, 0, 0, None))
            .unwrap();
        assert!(close(short, 0.01), "{short}");
        let long = t
            .estimate_usage("claude-haiku-5-5", &usage(100_001, 0, 0, 0, None))
            .unwrap();
        assert!(close(long, 100_001.0 * 0.5 / 1e6), "{long}");
    }

    #[test]
    fn user_file_replaces_default_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prices.toml");
        std::fs::write(&path, "[models.mine]\ninput = 1.0\noutput = 2.0\ncache_read = 0.1\ncache_write_5m = 1.25\ncache_write_1h = 2.0\n").unwrap();
        let t = PriceTable::load(&path).unwrap();
        assert_eq!(t.models.len(), 1);
        assert!(t.lookup("claude-opus-5-5").is_none());
        let out = dir.path().join("saved.toml");
        t.save(&out).unwrap();
        assert_eq!(PriceTable::load(&out).unwrap(), t);
        std::fs::write(&path, "models = 3").unwrap();
        assert!(PriceTable::load(&path).is_err());
    }

    #[test]
    fn session_estimate_sums_responses_and_counts_unpriced() {
        let s = crate::index::tests::indexed_fixtures()
            .sessions()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == "s-orchestrator")
            .unwrap();
        let t = default_table();
        let mut want = 0.0;
        for a in &s.agents {
            for r in a.transcript.responses() {
                want += t.estimate_usage(&r.model, &r.usage).unwrap();
            }
        }
        let e = t.estimate_session(&s);
        assert!(close(e.dollars, want) && e.dollars > 0.0);
        assert_eq!(e.unpriced, 0);

        let mut only_opus = t.clone();
        only_opus.models.retain(|k, _| k == "claude-opus-5-5");
        let e = only_opus.estimate_session(&s);
        assert_eq!(e.unpriced, 7, "the sonnet responses of the two children");
    }
}
