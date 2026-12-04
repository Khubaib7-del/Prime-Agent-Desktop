Model-list responses in the shapes each provider's `GET …/models` returns, trimmed to a few
entries, for `src/model_catalog.rs` tests. Field names and nesting follow the providers' API
references (OpenAI `/v1/models`, OpenRouter `/api/v1/models`, Anthropic `/v1/models` with its
paging fields, SubQ's `docs.subq.ai` Models sample, Together's bare-array `/v1/models`); values
are trimmed (descriptions, pricing) and none of them is used by the app at run time.
