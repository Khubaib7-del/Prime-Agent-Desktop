//! A provider's real model list, grouped by category for Settings > Providers.
//!
//! The list is whatever the provider's own models endpoint returns (`GET {base}/models`; the
//! request lives in `provider_test::list_models`). Nothing is added: an empty answer is an empty
//! list. Each model gets one category:
//!
//! - **From the API's metadata** when the response carries it: OpenRouter's
//!   `architecture.input_modalities` / `output_modalities` (or the older `architecture.modality`
//!   string) and `supported_parameters` (`reasoning`), a `type` field (Together-style `chat` /
//!   `embedding` / `image` / `audio` / `moderation`), or a `capabilities` object or list.
//! - **From the model's name** otherwise (OpenAI, Anthropic, SubQ and most OpenAI-compatible
//!   servers list only ids). Those are marked [`Source::Name`] and the page says the category was
//!   guessed from the name.
//!
//! Which models are switched on is the user's choice, stored in providers.json as overrides of
//! [`default_enabled`] (chat-capable categories on, the rest off).

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A model's category, in the order the page lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Chat,
    Reasoning,
    Vision,
    Code,
    Embedding,
    Image,
    Audio,
    Video,
    Moderation,
    Other,
}

impl Category {
    pub const ALL: [Category; 10] = [
        Category::Chat,
        Category::Reasoning,
        Category::Vision,
        Category::Code,
        Category::Embedding,
        Category::Image,
        Category::Audio,
        Category::Video,
        Category::Moderation,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Chat => "LLM / chat",
            Category::Reasoning => "Reasoning",
            Category::Vision => "Vision",
            Category::Code => "Code",
            Category::Embedding => "Embedding",
            Category::Image => "Image generation",
            Category::Audio => "Audio and speech",
            Category::Video => "Video",
            Category::Moderation => "Moderation",
            Category::Other => "Other",
        }
    }

    /// Prime Agent can hold a conversation with it (Chat Completions with text out).
    pub fn chat_capable(self) -> bool {
        matches!(self, Category::Chat | Category::Reasoning | Category::Vision | Category::Code)
    }
}

/// How a model's category was decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The provider's response said so (modalities, type, capabilities).
    Metadata,
    /// Guessed from the model id.
    Name,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    /// A display name when the API gives one that differs from the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub category: Category,
    pub source: Source,
    /// Context window in tokens, when the API states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
}

impl Model {
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

/// Parses a models response: `{"data":[…]}` (OpenAI, OpenRouter, Anthropic, SubQ, vLLM,
/// LM Studio), `{"models":[…]}` (Ollama-style) or a bare array (Together); items are objects
/// with an `id` (or `name`) or plain id strings. Repeated ids are kept once.
pub fn parse(body: &str) -> Result<Vec<Model>, String> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| "The provider's answer was not JSON.".to_owned())?;
    let list = value
        .get("data")
        .or_else(|| value.get("models"))
        .unwrap_or(&value)
        .as_array()
        .ok_or_else(|| "The provider's answer has no model list.".to_owned())?;
    let mut out: Vec<Model> = Vec::new();
    for item in list {
        let Some(model) = model(item) else { continue };
        if !out.iter().any(|seen| seen.id == model.id) {
            out.push(model);
        }
    }
    Ok(out)
}

/// Anthropic's list is paged: the `after_id` for the next page when `has_more` is true.
pub fn next_page(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    if value.get("has_more").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    value.get("last_id").and_then(Value::as_str).map(str::to_owned)
}

fn model(item: &Value) -> Option<Model> {
    if let Some(id) = item.as_str() {
        let id = id.trim();
        if id.is_empty() {
            return None;
        }
        return Some(Model { id: id.to_owned(), name: None, category: by_name(id), source: Source::Name, context: None });
    }
    let id = item
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| item.get("name").and_then(Value::as_str))
        .or_else(|| item.get("model").and_then(Value::as_str))?
        .trim();
    if id.is_empty() {
        return None;
    }
    let name = item
        .get("display_name")
        .and_then(Value::as_str)
        .or_else(|| item.get("name").and_then(Value::as_str))
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != id)
        .map(str::to_owned);
    let context = ["context_length", "context_window", "max_input_tokens", "max_context_length"]
        .iter()
        .find_map(|field| item.get(*field).and_then(Value::as_u64))
        .or_else(|| item.pointer("/top_provider/context_length").and_then(Value::as_u64));
    let (category, source) = match by_metadata(item) {
        Some(category) => (category, Source::Metadata),
        None => (by_name(id), Source::Name),
    };
    Some(Model { id: id.to_owned(), name, category, source, context })
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| s.to_ascii_lowercase())
        .collect()
}

fn has(list: &[String], word: &str) -> bool {
    list.iter().any(|s| s == word || s.starts_with(word))
}

/// The category the response itself states, if it states one.
pub fn by_metadata(item: &Value) -> Option<Category> {
    let mut input = strings(item.pointer("/architecture/input_modalities"));
    input.extend(strings(item.get("input_modalities")));
    let mut output = strings(item.pointer("/architecture/output_modalities"));
    output.extend(strings(item.get("output_modalities")));
    // OpenRouter's older single string: "text+image->text".
    if let Some(modality) = item.pointer("/architecture/modality").and_then(Value::as_str)
        && let Some((ins, outs)) = modality.split_once("->")
    {
        input.extend(ins.split('+').map(|s| s.trim().to_ascii_lowercase()));
        output.extend(outs.split('+').map(|s| s.trim().to_ascii_lowercase()));
    }
    let parameters = strings(item.get("supported_parameters"));
    let mut capabilities: Vec<String> = strings(item.get("capabilities"));
    if let Some(map) = item.get("capabilities").and_then(Value::as_object) {
        for (key, value) in map {
            let on = value.as_bool().unwrap_or(false)
                || value.get("supported").and_then(Value::as_bool).unwrap_or(false);
            if on {
                capabilities.push(key.to_ascii_lowercase());
            }
        }
    }
    let kind = item.get("type").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let kind = kind.as_deref();

    if has(&output, "embedding") || kind == Some("embedding") || has(&capabilities, "embedding") {
        return Some(Category::Embedding);
    }
    if has(&output, "image") || kind == Some("image") {
        return Some(Category::Image);
    }
    if has(&output, "audio") || has(&output, "speech") || kind == Some("audio") || kind == Some("transcribe") {
        return Some(Category::Audio);
    }
    if has(&output, "video") || kind == Some("video") {
        return Some(Category::Video);
    }
    if kind == Some("moderation") {
        return Some(Category::Moderation);
    }
    if kind == Some("rerank") {
        return Some(Category::Other);
    }
    let reasoning = has(&parameters, "reasoning")
        || has(&parameters, "include_reasoning")
        || has(&capabilities, "reasoning")
        || has(&capabilities, "thinking");
    let vision = has(&input, "image") || has(&capabilities, "vision") || has(&capabilities, "image_input");
    let stated = !input.is_empty()
        || !output.is_empty()
        || !parameters.is_empty()
        || !capabilities.is_empty()
        || matches!(kind, Some("chat" | "language" | "code"));
    if !stated {
        return None;
    }
    Some(if reasoning {
        Category::Reasoning
    } else if vision {
        Category::Vision
    } else if kind == Some("code") {
        Category::Code
    } else {
        Category::Chat
    })
}

/// The category a model id suggests (used only when the response says nothing).
pub fn by_name(id: &str) -> Category {
    let id = id.to_ascii_lowercase();
    // The part after a vendor prefix ("openai/o3-mini" → "o3-mini").
    let base = id.rsplit('/').next().unwrap_or(id.as_str());
    let any = |words: &[&str]| words.iter().any(|word| id.contains(word));
    if any(&["embed", "bge-", "e5-"]) {
        Category::Embedding
    } else if any(&["moderation", "guard"]) {
        Category::Moderation
    } else if any(&["rerank", "subq-snap"]) {
        // (SubQ Snap is SubQ's Decisions API, not Chat Completions: docs.subq.ai.)
        Category::Other
    } else if any(&["dall-e", "gpt-image", "imagen", "flux", "stable-diffusion", "sdxl", "image-gen", "-image"]) {
        Category::Image
    } else if any(&["sora", "veo-", "video"]) {
        Category::Video
    } else if any(&["whisper", "tts", "audio", "transcribe", "realtime", "speech", "voxtral"]) {
        Category::Audio
    } else if o_series(base)
        || any(&[
            "reason", "thinking", "-r1", "r1-", "qwq", "savant", "gpt-5", "opus-4", "sonnet-4", "haiku-4", "3-7-sonnet",
            "magistral",
        ])
    {
        Category::Reasoning
    } else if any(&["codex", "coder", "codestral", "devstral", "code-"]) {
        Category::Code
    } else if any(&["vision", "-vl", "vl-", "pixtral", "llava", "gpt-4o", "gpt-4.1", "claude-3", "gemini"]) {
        Category::Vision
    } else {
        Category::Chat
    }
}

/// OpenAI's o-series: `o1`, `o3-mini`, `o4-mini-2025-04-16`.
fn o_series(base: &str) -> bool {
    let mut chars = base.chars();
    chars.next() == Some('o')
        && chars.next().is_some_and(|c| c.is_ascii_digit())
        && chars.next().is_none_or(|c| c == '-')
}

/// On unless the user switched it: chat-capable categories start on, the rest off.
pub fn default_enabled(model: &Model) -> bool {
    model.category.chat_capable()
}

/// The models of each category that has any, in [`Category::ALL`] order, keeping the API's
/// order inside a group.
pub fn group<'a>(models: impl IntoIterator<Item = &'a Model>) -> Vec<(Category, Vec<&'a Model>)> {
    let models: Vec<&Model> = models.into_iter().collect();
    Category::ALL
        .iter()
        .filter_map(|&category| {
            let members: Vec<&Model> = models.iter().copied().filter(|m| m.category == category).collect();
            (!members.is_empty()).then_some((category, members))
        })
        .collect()
}

/// Search: id, display name or category label.
pub fn matches(model: &Model, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || model.id.to_lowercase().contains(&query)
        || model.name.as_deref().is_some_and(|name| name.to_lowercase().contains(&query))
        || model.category.label().to_lowercase().contains(&query)
}

/// A fetched list kept between launches
/// (`%LOCALAPPDATA%\Prime Agent Desktop\models\<provider>.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Catalog {
    /// Unix seconds of the fetch.
    pub fetched_at: u64,
    pub models: Vec<Model>,
}

impl Catalog {
    pub fn path(provider: &str) -> io::Result<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|dir| dir.join("Prime Agent Desktop").join("models").join(format!("{provider}.json")))
            .ok_or_else(|| io::Error::other("Windows local application data is unavailable."))
    }

    pub fn load(provider: &str) -> Option<Self> {
        Self::load_from(&Self::path(provider).ok()?)
    }

    pub fn load_from(path: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub fn save(&self, provider: &str) -> io::Result<()> {
        self.save_to(&Self::path(provider)?)
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temporary, path)
    }

    pub fn remove(provider: &str) {
        if let Ok(path) = Self::path(provider) {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// "just now", "5 min ago", "3 h ago", "2 days ago".
pub fn age(fetched_at: u64, now: u64) -> String {
    let s = now.saturating_sub(fetched_at);
    if s < 60 {
        "just now".into()
    } else if s < 3600 {
        format!("{} min ago", s / 60)
    } else if s < 86_400 {
        format!("{} h ago", s / 3600)
    } else if s < 2 * 86_400 {
        "1 day ago".into()
    } else {
        format!("{} days ago", s / 86_400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/models").join(name);
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn find<'a>(models: &'a [Model], id: &str) -> &'a Model {
        models.iter().find(|m| m.id == id).unwrap_or_else(|| panic!("{id} missing"))
    }

    #[test]
    fn openai_list_is_ids_only_so_categories_come_from_names() {
        let models = parse(&fixture("openai.json")).unwrap();
        assert_eq!(models.len(), 12);
        assert!(models.iter().all(|m| m.source == Source::Name && m.name.is_none() && m.context.is_none()));
        assert_eq!(find(&models, "gpt-4.1").category, Category::Vision);
        assert_eq!(find(&models, "o3-mini").category, Category::Reasoning);
        assert_eq!(find(&models, "gpt-5").category, Category::Reasoning);
        assert_eq!(find(&models, "text-embedding-3-small").category, Category::Embedding);
        assert_eq!(find(&models, "dall-e-3").category, Category::Image);
        assert_eq!(find(&models, "gpt-image-1").category, Category::Image);
        assert_eq!(find(&models, "whisper-1").category, Category::Audio);
        assert_eq!(find(&models, "tts-1-hd").category, Category::Audio);
        assert_eq!(find(&models, "gpt-4o-realtime-preview").category, Category::Audio);
        assert_eq!(find(&models, "omni-moderation-latest").category, Category::Moderation);
        assert_eq!(find(&models, "babbage-002").category, Category::Chat);
        assert_eq!(find(&models, "codex-mini-latest").category, Category::Code);
    }

    #[test]
    fn openrouter_categories_come_from_its_metadata() {
        let models = parse(&fixture("openrouter.json")).unwrap();
        assert_eq!(models.len(), 5);
        assert!(models.iter().all(|m| m.source == Source::Metadata));
        let r1 = find(&models, "deepseek/deepseek-r1");
        assert_eq!((r1.category, r1.name.as_deref(), r1.context), (Category::Reasoning, Some("DeepSeek: R1"), Some(163_840)));
        assert_eq!(find(&models, "openai/gpt-4o-mini").category, Category::Vision);
        assert_eq!(find(&models, "mistralai/mistral-nemo").category, Category::Chat);
        assert_eq!(find(&models, "google/gemini-2.5-flash-image-preview").category, Category::Image);
        // The single-string modality of older entries is read too.
        assert_eq!(find(&models, "openai/gpt-4o-audio-preview").category, Category::Audio);
    }

    #[test]
    fn anthropic_pages_and_display_names() {
        let body = fixture("anthropic.json");
        let models = parse(&body).unwrap();
        assert_eq!(models.len(), 3);
        let opus = find(&models, "claude-opus-4-1-20250805");
        assert_eq!(opus.name.as_deref(), Some("Claude Opus 4.1"));
        assert_eq!((opus.category, opus.source), (Category::Reasoning, Source::Name));
        assert_eq!(find(&models, "claude-3-5-haiku-20241022").category, Category::Vision);
        assert_eq!(next_page(&body).as_deref(), Some("claude-3-5-haiku-20241022"));
        assert_eq!(next_page(r#"{"data":[],"has_more":false,"last_id":"x"}"#), None);
    }

    #[test]
    fn subq_lists_savant_and_snap() {
        let models = parse(&fixture("subq.json")).unwrap();
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["subq-savant-1.4", "subq-savant-latest", "subq-snap-1.2"]
        );
        assert_eq!(find(&models, "subq-savant-1.4").name.as_deref(), Some("SubQ Savant 1.4"));
        assert_eq!(find(&models, "subq-savant-latest").category, Category::Reasoning);
        let snap = find(&models, "subq-snap-1.2");
        assert_eq!(snap.category, Category::Other);
        assert!(!default_enabled(snap));
    }

    #[test]
    fn together_style_type_field_is_metadata() {
        let models = parse(&fixture("together.json")).unwrap();
        assert_eq!(find(&models, "BAAI/bge-large-en-v1.5").category, Category::Embedding);
        assert_eq!(find(&models, "black-forest-labs/FLUX.1-schnell").category, Category::Image);
        let llama = find(&models, "meta-llama/Llama-3.3-70B-Instruct-Turbo");
        assert_eq!((llama.category, llama.source), (Category::Chat, Source::Metadata));
        assert_eq!(llama.name.as_deref(), Some("Llama 3.3 70B Instruct Turbo"));
        assert_eq!(llama.context, Some(131_072));
    }

    #[test]
    fn local_servers_and_odd_shapes() {
        // vLLM / LM Studio answer the OpenAI shape with their own extras.
        let vllm = parse(
            r#"{"object":"list","data":[{"id":"Qwen/Qwen2.5-Coder-32B-Instruct","object":"model","owned_by":"vllm","max_model_len":32768}]}"#,
        )
        .unwrap();
        assert_eq!((vllm[0].category, vllm[0].source), (Category::Code, Source::Name));
        // Ollama's /api/tags.
        let ollama =
            parse(r#"{"models":[{"name":"llama3.2:latest","model":"llama3.2:latest"},{"name":"nomic-embed-text:latest"}]}"#)
                .unwrap();
        assert_eq!(ollama.iter().map(|m| m.category).collect::<Vec<_>>(), [Category::Chat, Category::Embedding]);
        assert_eq!(ollama[0].name, None);
        assert_eq!(parse(r#"["a","a","b"]"#).unwrap().len(), 2);
        assert_eq!(parse("<html>").unwrap_err(), "The provider's answer was not JSON.");
        assert_eq!(parse(r#"{"error":"nope"}"#).unwrap_err(), "The provider's answer has no model list.");
        assert!(parse(r#"{"data":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn groups_keep_category_order_and_defaults_follow_chat() {
        let models = parse(&fixture("openai.json")).unwrap();
        let groups = group(&models);
        let order: Vec<Category> = groups.iter().map(|(c, _)| *c).collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted);
        assert_eq!(groups.iter().map(|(_, m)| m.len()).sum::<usize>(), models.len());
        assert!(default_enabled(find(&models, "gpt-4.1")));
        assert!(!default_enabled(find(&models, "whisper-1")));
        assert!(matches(find(&models, "whisper-1"), "speech"));
        assert!(matches(find(&models, "o3-mini"), "O3"));
        assert!(!matches(find(&models, "o3-mini"), "embedding"));
    }

    #[test]
    fn o_series_is_exact() {
        assert!(o_series("o1") && o_series("o3-mini") && o_series("o4-mini-2025-04-16"));
        assert!(!o_series("omni-moderation-latest") && !o_series("o1x") && !o_series("open-mistral"));
    }

    #[test]
    fn catalog_round_trips() {
        let dir = std::env::temp_dir().join(format!("prime-catalog-{}", std::process::id()));
        let path = dir.join("openai.json");
        let catalog = Catalog { fetched_at: 42, models: parse(&fixture("openai.json")).unwrap() };
        catalog.save_to(&path).unwrap();
        assert_eq!(Catalog::load_from(&path), Some(catalog));
        let _ = fs::remove_dir_all(dir);
        assert_eq!(age(100, 100), "just now");
        assert_eq!(age(0, 3 * 3600), "3 h ago");
        assert_eq!(age(0, 86_400), "1 day ago");
        assert_eq!(age(0, 3 * 86_400), "3 days ago");
    }
}
