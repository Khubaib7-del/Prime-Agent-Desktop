# Providers and API keys

How Prime Agent Desktop lets you run Prime Agent on Subquadratic's SubQ Savant (and on Prime
Inference, OpenAI, Anthropic, OpenRouter or any OpenAI-compatible server) with a key you paste into
the app. Research notes first, then what the app does with them.

## How Prime Agent configures providers

Read from the Prime Agent source (github.com/PrimeIntellect-ai/prime-agent at `3b8f40e`).

| Fact | Where |
| --- | --- |
| Built-in providers read their key from fixed env vars: `PRIME_API_KEY` (prime-inference), `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` (or `ANTHROPIC_OAUTH_TOKEN`), `OPENROUTER_API_KEY`, and ~25 more. There is no SubQ built-in. | `crates/pa-ai/src/env_api_keys.rs` |
| The agent dir is `PRIME_AGENT_CODING_AGENT_DIR`, else `~/.prime/agent` (`%USERPROFILE%\.prime\agent` on Windows). | `crates/pa-cli/src/config.rs` (`get_agent_dir`) |
| Custom providers and models live in `<agent dir>/models.json`: `{"providers": {"<id>": {baseUrl, apiKey, api, headers, compat, authHeader, models[], modelOverrides}}}`. Comments and trailing commas are accepted. A provider with models must have `baseUrl`, `apiKey` and an `api` (provider or model level). | `crates/pa-core/src/models/custom.rs` |
| Model fields: `id, name, api, baseUrl, reasoning, thinkingLevelMap, input, cost {input, output, cacheRead, cacheWrite}, contextWindow` (default 128000), `maxTokens` (default 16384), `headers, compat`. | same |
| `apiKey` is resolved as `!command` (run, cached), else an env var of that name, else the literal string. So `"apiKey": "SUBQ_API_KEY"` names a variable and keeps the key out of the file. | `crates/pa-core/src/auth/resolve_config_value.rs` |
| `api: "openai-completions"` is the Chat Completions transport. `compat` (camelCase) tunes it: `supportsStore`, `supportsDeveloperRole`, `supportsReasoningEffort`, `supportsUsageInStreaming`, `maxTokensField` (`max_tokens` / `max_completion_tokens`), `thinkingFormat` (`openai`, `openrouter`, `deepseek`, `zai`, `qwen`, `qwen-chat-template`), … | `crates/pa-ai/src/providers/openai_completions/{mod,params}.rs`, `crates/pa-types/src/ai/compat.rs` |
| Thinking levels are `off, minimal, low, medium, high, xhigh, max`. A `thinkingLevelMap` entry of `null` marks a level unsupported; an unmapped level is sent by its own name (`xhigh`/`max` only when mapped). A null `medium` clamps up to `high`. | `crates/pa-types/src/ai/thinking_levels.rs` |
| `--mode acp` attaches to the Prime Agent daemon (starting it if needed). Its `create` carries the client's **whole environment** (`launch_env`, minus `PRIME_AGENT_INTERNAL_*`) and the session worker runs in it, so env vars set on the ACP child reach the worker that calls the provider even when the daemon was already running. | `crates/pa-cli/src/print_runtime.rs` (`headless_daemon_create`), `crates/pa-types/src/daemon/launch_env.rs` |
| ACP: `session/new` returns `configOptions` with a `model` select (values are the JSON pair `["provider","model-id"]`, names `Model name (provider)`) and a `thought_level` select for the current model's supported levels. `session/set_config_option {sessionId, configId, value}` switches per session and is answered/republished as `config_option_update`. The model list is every model the session can authenticate. | `crates/pa-daemon/src/acp/config_options.rs`, `wire_config.rs` |
| Prime Inference API root: `https://api.pinference.ai/api/v1`. | `crates/pa-models/src/prime_inference.rs` |

## SubQ API (Subquadratic)

| Fact | Source |
| --- | --- |
| Base URL `https://api.subq.ai/v1`; OpenAI-compatible Chat Completions (`POST /v1/chat/completions`) and Responses (`POST /v1/responses`). | https://docs.subq.ai/using-the-api/faq/ , https://docs.subq.ai/cookbook/coding-agents/ |
| Auth: `Authorization: Bearer $SUBQ_API_KEY`; keys from https://console.subq.ai. A missing or invalid key is a 401. | https://docs.subq.ai/using-the-api/authentication |
| Text model: **SubQ Savant**, `subq-savant-1.4`, alias `subq-savant-latest` (the cookbook's choice for coding agents). Text in/out, image input, function calling, structured outputs. **Context 4M tokens shared by input and output.** | https://docs.subq.ai/using-the-api/models |
| Savant is preview/early access, enabled per organization; until then requests return `403 model_not_allowed`. | https://docs.subq.ai/using-the-api/generate-text |
| SubQ Snap (`subq-snap-1.3`, `subq-snap-latest`) is the Decisions API (`POST /v1/systemone`), not Chat Completions, so Prime Agent cannot run on it. | https://docs.subq.ai/endpoints/decisions-api |
| Chat Completions rules: `temperature` must be omitted or `1`; `reasoning_effort` is `low`, `high` (default) or `max` (reasoning cannot be turned off; `none` is a 400); send `max_tokens` (not `max_completion_tokens`), above 16,000 recommended because reasoning shares it; `tool_choice` is `auto` or `none`; roles `system, user, assistant, tool`; `logprobs`, `logit_bias`, audio, `functions` are rejected. Streaming returns reasoning in `delta.reasoning`. | https://docs.subq.ai/endpoints/chat-completions-api |
| Pricing per 1M tokens: input $0.10, cached input $0.01, output $0.50 (reasoning bills as output). | https://docs.subq.ai/using-the-api/models |
| Default limits for `subq-savant-1.4`: 250 requests/min, 5.5M tokens/min, 10 concurrent requests; an alias like `subq-savant-latest` counts in the shared pool, not the model's own. | https://docs.subq.ai/using-the-api/rate-limits |
| Observed 2026-12-04: `GET /v1/models` answers 200 with **any** key (it is public; it listed `subq-savant-1.4`, `subq-savant-latest` and four Snap ids), while `GET /v1/files` and `POST /v1/chat/completions` answer 401 `invalid_api_key` to a made-up key. | live requests from the dev sandbox |

## What the app does

### Where things are stored

- **Keys**: Windows Credential Manager only, as generic credentials named
  `Prime Agent Desktop/<provider>` (`keyring` crate, `windows-native`). Never in the repo,
  providers.json, models.json, session files or logs. In memory a key is a `Secret` whose `Debug`
  prints `Secret(redacted)`, which has no `Display`, and which is wiped on drop.
- **Non-secret settings**: `%LOCALAPPDATA%\Prime Agent Desktop\providers.json` — custom endpoint
  base URL and model ids, the model list each test returned, the default model, and which
  `models.json` entries the app wrote.
- **models.json**: for SubQ and the custom endpoint (not built into Prime Agent) the app writes a
  provider entry into Prime Agent's own `models.json` whose `apiKey` is the **variable name**
  (`SUBQ_API_KEY`, `PRIME_DESKTOP_CUSTOM_API_KEY`). It only adds, replaces or removes entries it
  wrote itself (`managed` in providers.json); a `subq` entry you wrote by hand is left alone and
  the Providers page says so. A models.json with comments is copied once to
  `models.json.desktop-backup` before the first rewrite (rewriting drops comments).

### The SubQ entry it writes

```json
"subq": {
  "name": "SubQ",
  "baseUrl": "https://api.subq.ai/v1",
  "api": "openai-completions",
  "apiKey": "SUBQ_API_KEY",
  "compat": {
    "supportsStore": false,
    "supportsDeveloperRole": false,
    "supportsReasoningEffort": true,
    "maxTokensField": "max_tokens",
    "thinkingFormat": "openai"
  },
  "models": [
    { "id": "subq-savant-latest", "name": "SubQ Savant (latest)", "reasoning": true,
      "thinkingLevelMap": { "off": null, "minimal": null, "low": "low", "medium": null,
                            "high": "high", "xhigh": null, "max": "max" },
      "input": ["text", "image"], "contextWindow": 4000000, "maxTokens": 128000,
      "cost": { "input": 0.10, "output": 0.50, "cacheRead": 0.01, "cacheWrite": 0 } },
    { "id": "subq-savant-1.4", "name": "SubQ Savant 1.4", "...": "same fields" }
  ]
}
```

Why each field: the map offers exactly SubQ's `low`/`high`/`max` (Prime Agent's default `medium`
clamps to `high`, SubQ's default) and never sends `off`/`none`; no `developer` role and no
`store` field; `max_tokens` with a 128k cap (the VS Code recipe's output budget). Prime Agent
sends no `temperature` unless asked, which Savant needs.

### Passing keys to Prime Agent

When a session starts the app reads every stored key and sets the provider's env var on the
`prime-agent --mode acp` child only (`Command::env`), never on its own process. The child forwards
it to the session worker on `create` (above). A key added later applies to sessions started after
it; open sessions keep the environment they started with.

### Test connection

Real requests through Windows' own `curl.exe` (Schannel), with the URL, headers and body passed on
stdin as a curl config so the key is never on a command line. Errors are redacted.

| Provider | Requests |
| --- | --- |
| SubQ | `GET /v1/files` (key check, its time is the latency shown) → `POST /v1/chat/completions` `{"model":"subq-savant-latest","messages":[{"role":"user","content":"ping"}],"max_tokens":1,"reasoning_effort":"low"}` (is Savant enabled for this org; costs a few input tokens and one output token) → `GET /v1/models` (the list, Savant ids kept) |
| Prime Inference, OpenAI, custom | `GET {base}/models` |
| Anthropic | `GET https://api.anthropic.com/v1/models?limit=100` with `x-api-key` and `anthropic-version: 2023-06-01` |
| OpenRouter | `GET /api/v1/key` (key check; `/models` is public) → `GET /api/v1/models` |

### Model lists

Opening a provider in Settings › Providers fetches its whole model list (once; *Refresh list*
fetches again, and adding a key fetches right away). Nothing is added to or invented in the list.

| Provider | Request (`provider_test::list_models`) | Category from |
| --- | --- | --- |
| OpenRouter | `GET /api/v1/models` (public; the key goes along when set) | `architecture.input_modalities` / `output_modalities` (or the older `architecture.modality` string `text+image->text`), `supported_parameters` containing `reasoning` |
| Anthropic | `GET /v1/models?limit=1000`, then `&after_id=<last_id>` while `has_more` (up to 20 pages), `x-api-key` + `anthropic-version` | names (the API gives `id`, `display_name`, `created_at` only) |
| OpenAI, Prime Inference | `GET {base}/models`, Bearer | names (`id`, `owned_by` only); metadata is used if a server sends any |
| SubQ | `GET /v1/models` (public) | names; Snap is filed under Other (it is the Decisions API, not Chat Completions) |
| Custom endpoint | `GET {base}/models`, Bearer when a key is set | metadata if the server sends it (`type`, `capabilities`, modalities), else names |

Categories: LLM / chat, Reasoning, Vision, Code, Embedding, Image generation, Audio and speech,
Video, Moderation, Other. A group header says whether its categories came from the API or were
guessed from model names. Chat-capable categories (chat, reasoning, vision, code) start switched
on and the rest off; a switch the user flips is stored in providers.json as
`providers.<id>.toggles` (only departures from the default). Switched-off models leave the
default-model list and the composer's model menu (Prime Agent still knows them; the app just does
not offer them). The fetched list is kept per provider in
`%LOCALAPPDATA%\Prime Agent Desktop\models\<provider>.json` and dropped from view when the
key is removed only if a new fetch replaces it. Parsing is unit-tested against fixtures in each
provider's response shape (`tests/fixtures/models/`).

### Model choice

- The composer's model menu is Prime Agent's own ACP `model` option: every model of every
  provider it has a key for, grouped by provider, minus the ones switched off in Settings (the
  current one always shows), and switching sends
  `session/set_config_option` for that session only.
- Settings › Providers › *Default model* stores `{provider, model}`; when a **new** session's
  `session/new` answer offers that pair, the app switches the session to it (resumed sessions keep
  their own).

## Not verified yet

- An end-to-end Savant turn through Prime Agent (needs a real key with Savant access and the
  Prime Agent binary). Known: Prime Agent's stream parser reads `delta.reasoning` (its
  `REASONING_FIELDS` are `reasoning_content`, `reasoning`, `reasoning_text`), so Savant's reasoning
  shows as thinking. Unknown: whether SubQ accepts `stream_options: {"include_usage": true}`
  (Prime Agent sends it; it is not on SubQ's restricted list). If a turn fails with a 400 naming
  `stream_options`, add `"supportsUsageInStreaming": false` to the entry's compat.
