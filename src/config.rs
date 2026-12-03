//! ACP session config options (`model`, `thought_level`) and prime-agent's subagent roster rows,
//! parsed from the frames Prime Agent sends (crates/pa-daemon/src/acp/config_options.rs and
//! meta.rs). Values are opaque: a model value is a serialized `[provider, model-id]` pair that is
//! round-tripped to `session/set_config_option`, never parsed.

use serde_json::Value;

/// One ACP `SessionConfigOption` of the select form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigOption {
    pub id: String,
    pub name: String,
    pub category: String,
    pub current: String,
    /// `(value, name)` pairs in the agent's order.
    pub options: Vec<(String, String)>,
}

impl ConfigOption {
    /// Parses `configOptions` (an array); anything malformed is skipped.
    pub fn parse_list(value: &Value) -> Vec<Self> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Self::parse)
            .collect()
    }

    fn parse(value: &Value) -> Option<Self> {
        if value["type"].as_str().is_some_and(|kind| kind != "select") {
            return None;
        }
        let options: Vec<(String, String)> = value["options"]
            .as_array()?
            .iter()
            .filter_map(|option| {
                let value = option["value"].as_str()?.to_owned();
                let name = option["name"].as_str().unwrap_or(&value).to_owned();
                Some((value, name))
            })
            .collect();
        Some(Self {
            id: value["id"].as_str()?.to_owned(),
            name: value["name"].as_str().unwrap_or_default().to_owned(),
            category: value["category"].as_str().unwrap_or_default().to_owned(),
            current: value["currentValue"].as_str().unwrap_or_default().to_owned(),
            options,
        })
    }

    /// The display name of the current value.
    pub fn current_name(&self) -> &str {
        self.options
            .iter()
            .find(|(value, _)| *value == self.current)
            .map_or(self.current.as_str(), |(_, name)| name.as_str())
    }
}

/// The picker options the composer shows, found by category (falling back to the id).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pickers {
    pub options: Vec<ConfigOption>,
}

impl Pickers {
    fn find(&self, key: &str) -> Option<&ConfigOption> {
        self.options
            .iter()
            .find(|option| option.category == key)
            .or_else(|| self.options.iter().find(|option| option.id == key))
    }

    /// The `model` select, when the agent advertises one.
    pub fn model(&self) -> Option<&ConfigOption> {
        self.find("model")
    }

    /// The `thought_level` select, when the current model has selectable levels.
    pub fn effort(&self) -> Option<&ConfigOption> {
        self.find("thought_level")
    }

    /// Optimistically marks `value` current on `config_id` until the agent confirms.
    pub fn select(&mut self, config_id: &str, value: &str) {
        if let Some(option) = self.options.iter_mut().find(|o| o.id == config_id) {
            option.current = value.to_owned();
        }
    }
}

/// Splits a model display name such as `GLM 5.3 (openrouter)` into `("GLM 5.3", "openrouter")`.
pub fn split_provider(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once(" (") {
        Some((model, provider)) if provider.ends_with(')') => {
            (model, Some(&provider[..provider.len() - 1]))
        }
        _ => (name, None),
    }
}

/// One subagent roster row (prime-agent `_meta.subagents[]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subagent {
    pub id: String,
    pub name: Option<String>,
    pub status: String,
    pub model: Option<String>,
    pub tokens: Option<u64>,
    pub error: Option<String>,
}

impl Subagent {
    /// Parses one roster row.
    pub fn parse(value: &Value) -> Option<Self> {
        let id = value["id"].as_str().filter(|id| !id.is_empty())?.to_owned();
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Some(Self {
            id,
            name: text("sessionName"),
            status: text("status").unwrap_or_default(),
            model: text("model"),
            tokens: value["tokenCount"].as_u64(),
            error: text("error"),
        })
    }

    /// Still working by its own status.
    pub fn running(&self) -> bool {
        matches!(
            self.status.as_str(),
            "running" | "pending" | "starting" | "queued" | "waiting"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn options_round_trip_opaque_values() {
        let list = ConfigOption::parse_list(&json!([
            {"id":"model","name":"Model","type":"select","category":"model",
             "currentValue":"[\"openrouter\",\"z-ai/glm-5.3\"]",
             "options":[{"value":"[\"openrouter\",\"z-ai/glm-5.3\"]","name":"GLM 5.3 (openrouter)"},
                        {"value":"[\"subq\",\"savant\"]","name":"Savant (subq)"}]},
            {"id":"thought_level","name":"Reasoning effort","type":"select","category":"thought_level",
             "currentValue":"medium","options":[{"value":"low","name":"low"},{"value":"medium","name":"medium"}]},
            {"id":"broken"}
        ]));
        assert_eq!(list.len(), 2);
        let mut pickers = Pickers { options: list };
        let model = pickers.model().unwrap();
        assert_eq!(model.current_name(), "GLM 5.3 (openrouter)");
        assert_eq!(split_provider(model.current_name()), ("GLM 5.3", Some("openrouter")));
        assert_eq!(pickers.effort().unwrap().current, "medium");
        pickers.select("thought_level", "low");
        assert_eq!(pickers.effort().unwrap().current, "low");
        assert_eq!(model_value_is_untouched(&pickers), "[\"openrouter\",\"z-ai/glm-5.3\"]");
    }

    fn model_value_is_untouched(p: &Pickers) -> &str {
        &p.model().unwrap().options[0].0
    }

    #[test]
    fn subagent_rows_need_an_id() {
        assert!(Subagent::parse(&json!({"status":"running"})).is_none());
        let row = Subagent::parse(&json!({"id":"child-1","sessionName":"worker-a","status":"running"})).unwrap();
        assert!(row.running());
        assert_eq!(row.name.as_deref(), Some("worker-a"));
    }
}
