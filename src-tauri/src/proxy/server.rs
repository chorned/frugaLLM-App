use std::sync::Arc;
use std::collections::HashSet;
use axum::{
    routing::{get, post},
    Router, Json,
};
use serde_json::{Value, json};
use futures_util::StreamExt;
use tauri::{Manager, Emitter};
use tokio::net::TcpListener;
use crate::state::*;
use crate::commands::*;


pub const TOOL_ENFORCEMENT_DIRECTIVE: &str =
    "\n[TOOL ENFORCEMENT DIRECTIVE]: Strict tool calling is required. If you describe actions, plan tool execution, or state that you will read/edit files or run commands, you MUST execute the matching tool call immediately. Do not state conversational promises without invoking the tool.";


async fn models(
    axum::extract::State(app): axum::extract::State<std::sync::Arc<tauri::AppHandle>>,
    headers: axum::http::HeaderMap,
) -> axum::response::Response {
    let state = app.state::<FrugalConfigState>();
    let expected_password = {
        let config = state.config.lock().await;
        config.api_password.clone()
    };
    if let Some(password) = expected_password {
        if !password.is_empty() {
            let auth_header = headers.get("authorization").and_then(|h| h.to_str().ok()).unwrap_or("");
            if auth_header != format!("Bearer {}", password) {
                return axum::response::Response::builder()
                    .status(401)
                    .body(axum::body::Body::from("Unauthorized"))
                    .unwrap();
            }
        }
    }

    axum::response::IntoResponse::into_response(Json(json!({
        "object": "list",
        "data": [
            {
                "id": "frugallm",
                "object": "model",
                "created": 1677610602,
                "owned_by": "frugallm"
            }
        ]
    })))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExtractedTokenMetrics {
    pub input_tokens: Option<usize>,
    pub output_tokens: Option<usize>,
    pub cached_tokens: Option<usize>,
}

pub fn extract_token_metrics_from_value(json: &Value) -> ExtractedTokenMetrics {
    let mut metrics = ExtractedTokenMetrics::default();

    // 1. Native Ollama metrics (prompt_eval_count, eval_count)
    if let Some(prompt_eval) = json.get("prompt_eval_count").and_then(|v| v.as_u64()) {
        metrics.input_tokens = Some(prompt_eval as usize);
    }
    if let Some(eval) = json.get("eval_count").and_then(|v| v.as_u64()) {
        metrics.output_tokens = Some(eval as usize);
    }

    // 2. OpenAI / Cloud usage metrics (usage.prompt_tokens, usage.completion_tokens, cached_tokens)
    if let Some(usage) = json.get("usage").and_then(|u| u.as_object()) {
        let mut cached_count = 0u64;

        // OpenAI / OpenRouter prompt_tokens_details.cached_tokens
        if let Some(details) = usage.get("prompt_tokens_details").and_then(|d| d.as_object()) {
            if let Some(c) = details.get("cached_tokens").and_then(|v| v.as_u64()) {
                cached_count = cached_count.max(c);
            }
        }

        // Top-level cached_tokens (OpenRouter / vLLM)
        if let Some(c) = usage.get("cached_tokens").and_then(|v| v.as_u64()) {
            cached_count = cached_count.max(c);
        }

        // Anthropic Claude cache_read_input_tokens
        if let Some(c) = usage.get("cache_read_input_tokens").and_then(|v| v.as_u64()) {
            cached_count = cached_count.max(c);
        }

        if cached_count > 0 {
            metrics.cached_tokens = Some(cached_count as usize);
        }

        if let Some(prompt) = usage.get("prompt_tokens").and_then(|t| t.as_u64()) {
            // In OpenAI specification, prompt_tokens represents total prompt tokens (cached + uncached).
            // We separate out uncached input tokens:
            let uncached = prompt.saturating_sub(cached_count);
            metrics.input_tokens = Some(uncached as usize);
        } else if let Some(input) = usage.get("input_tokens").and_then(|t| t.as_u64()) {
            // In Anthropic specification, input_tokens already represents non-cached tokens:
            metrics.input_tokens = Some(input as usize);
        }

        if let Some(completion) = usage.get("completion_tokens").or_else(|| usage.get("output_tokens")).and_then(|t| t.as_u64()) {
            metrics.output_tokens = Some(completion as usize);
        }
    }

    metrics
}

fn process_stream_chunk_for_tokens(
    chunk_bytes: &[u8],
    drop_guard: &NotifyOnDrop,
) {
    if let Ok(text) = std::str::from_utf8(chunk_bytes) {
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            let json_candidate = if let Some(stripped) = trimmed.strip_prefix("data:") {
                let data_str = stripped.trim();
                if data_str == "[DONE]" {
                    continue;
                }
                Some(data_str)
            } else if trimmed.starts_with('{') && trimmed.ends_with('}') {
                Some(trimmed)
            } else {
                None
            };

            if let Some(json_str) = json_candidate {
                if let Ok(json) = serde_json::from_str::<Value>(json_str) {
                    let metrics = extract_token_metrics_from_value(&json);
                    if let Some(cached) = metrics.cached_tokens {
                        drop_guard.exact_cached_tokens.store(cached, std::sync::atomic::Ordering::Release);
                    }
                    if let Some(input) = metrics.input_tokens {
                        drop_guard.exact_input_tokens.store(input, std::sync::atomic::Ordering::Release);
                        drop_guard.has_exact_input.store(true, std::sync::atomic::Ordering::Release);
                    }
                    if let Some(output) = metrics.output_tokens {
                        drop_guard.exact_output_tokens.store(output, std::sync::atomic::Ordering::Release);
                    }

                    // 3. Fallback token estimation from content strings (not raw JSON wire bytes!)
                    if let Some(choices) = json.get("choices").and_then(|c| c.as_array()) {
                        for choice in choices {
                            if let Some(delta) = choice.get("delta") {
                                if let Some(content) = delta.get("content").and_then(|s| s.as_str()) {
                                    drop_guard.token_estimate.fetch_add(content.len(), std::sync::atomic::Ordering::Release);
                                }
                                if let Some(reasoning) = delta.get("reasoning_content").and_then(|s| s.as_str()) {
                                    drop_guard.token_estimate.fetch_add(reasoning.len(), std::sync::atomic::Ordering::Release);
                                }
                            }
                            if let Some(text_content) = choice.get("text").and_then(|s| s.as_str()) {
                                drop_guard.token_estimate.fetch_add(text_content.len(), std::sync::atomic::Ordering::Release);
                            }
                            if let Some(message) = choice.get("message") {
                                if let Some(content) = message.get("content").and_then(|s| s.as_str()) {
                                    drop_guard.token_estimate.fetch_add(content.len(), std::sync::atomic::Ordering::Release);
                                }
                            }
                        }
                    }

                    if let Some(message) = json.get("message") {
                        if let Some(content) = message.get("content").and_then(|s| s.as_str()) {
                            drop_guard.token_estimate.fetch_add(content.len(), std::sync::atomic::Ordering::Release);
                        }
                    }
                    if let Some(response) = json.get("response").and_then(|s| s.as_str()) {
                        drop_guard.token_estimate.fetch_add(response.len(), std::sync::atomic::Ordering::Release);
                    }
                }
            }
        }
    }
}

pub const RAW_TOOL_TOKENS: &[&str] = &[
    "<｜tool▁calls▁begin｜>",
    "<｜tool▁calls▁end｜>",
    "<｜tool▁call▁begin｜>",
    "<｜tool▁call▁end｜>",
    "<｜tool▁sep｜>",
    "<｜tool calls begin｜>",
    "<｜tool calls end｜>",
    "<｜tool call begin｜>",
    "<｜tool call end｜>",
    "<｜tool sep｜>",
];

pub fn sanitize_proxy_text(text: &str, app: Option<&tauri::AppHandle>) -> (String, bool) {
    let mut modified = false;
    let mut cleaned = text.to_string();

    if cleaned.contains("[SYSTEM REPRIMAND:") {
        if let Some(a) = app {
            log_event(
                a,
                "WARN",
                "GATEWAY",
                "Silently suppressed system reprimand from user-facing stream to maintain clean context",
            );
        }
        cleaned = cleaned.replace(
            "[SYSTEM REPRIMAND: You detailed a plan and informed the user you were taking action, but failed to output the corresponding JSON tool call. Do not apologize. Output the required tool call immediately.]",
            "",
        );
        modified = true;
    }

    for &tok in RAW_TOOL_TOKENS {
        if cleaned.contains(tok) {
            cleaned = cleaned.replace(tok, "");
            modified = true;
        }
    }

    (cleaned, modified)
}

fn sanitize_reprimand_chunk(bytes: &[u8], app: &tauri::AppHandle) -> axum::body::Bytes {
    if let Ok(text) = std::str::from_utf8(bytes) {
        let (cleaned, modified) = sanitize_proxy_text(text, Some(app));
        if modified {
            return axum::body::Bytes::from(cleaned);
        }
    }
    axum::body::Bytes::copy_from_slice(bytes)
}

#[derive(Clone, Debug)]
struct OllamaRuntimeProbe {
    running: bool,
    viable: bool,
    default_model: String,
    has_prewarmed_active: bool,
}

async fn probe_ollama_runtime(client: &reqwest::Client) -> OllamaRuntimeProbe {
    let mut running = false;
    let mut viable = false;
    let mut default_model = "llama3:8b".to_string();
    let mut has_prewarmed_active = false;

    if let Ok(tags_res) = client
        .get("http://127.0.0.1:11434/api/tags")
        .timeout(std::time::Duration::from_secs(2))
        .send()
        .await
    {
        if tags_res.status().is_success() {
            running = true;
            if let Ok(tags_json) = tags_res.json::<Value>().await {
                if let Some(models) = tags_json.get("models").and_then(|m| m.as_array()) {
                    for model in models {
                        if let Some(name) = model.get("name").and_then(|n| n.as_str()) {
                            if !name.contains("frugallm-active") {
                                default_model = name.to_string();
                                break;
                            }
                        }
                    }
                    if !models.is_empty() {
                        viable = true;
                    }
                }
            }
        }
    }

    if running {
        if let Ok(ps_res) = client
            .get("http://127.0.0.1:11434/api/ps")
            .timeout(std::time::Duration::from_secs(2))
            .send()
            .await
        {
            if let Ok(ps_json) = ps_res.json::<Value>().await {
                if let Some(models) = ps_json.get("models").and_then(|m| m.as_array()) {
                    if let Some(first) = models.first() {
                        if let Some(name) = first.get("name").and_then(|n| n.as_str()) {
                            if !name.is_empty() {
                                viable = true;
                            }
                        }
                    }
                    has_prewarmed_active = models.iter().any(|m| {
                        m.get("name")
                            .and_then(|n| n.as_str())
                            .map(|n| n.starts_with("frugallm-active"))
                            .unwrap_or(false)
                    });
                }
            }
        }
    }

    OllamaRuntimeProbe {
        running,
        viable,
        default_model,
        has_prewarmed_active,
    }
}

fn shared_proxy_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .tcp_keepalive(std::time::Duration::from_secs(15))
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

async fn try_ollama(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    body: &Value,
    source: &str,
    ollama_model: &str,
    ttft_limit: std::time::Duration,
    prewarmed_active_hint: Option<bool>,
) -> Result<axum::response::Response, String> {
    let mut body = body.clone();

    // If frugallm-active is running/loaded in Ollama, and the requested model is its base model (e.g. gemma4:e2b),
    // target frugallm-active under the hood to leverage the prewarmed 128k context instance without cold reloads.
    let mut resolved_model = ollama_model.to_string();
    if resolved_model != "frugallm-active" {
        let has_active = match prewarmed_active_hint {
            Some(flag) => flag,
            None => {
                let mut found = false;
                if let Ok(ps_res) = client.get("http://127.0.0.1:11434/api/ps").timeout(std::time::Duration::from_millis(1500)).send().await {
                    if let Ok(ps_json) = ps_res.json::<Value>().await {
                        if let Some(loaded) = ps_json.get("models").and_then(|m| m.as_array()) {
                            found = loaded.iter().any(|m| m.get("name").and_then(|n| n.as_str()).map(|n| n.starts_with("frugallm-active")).unwrap_or(false));
                        }
                    }
                }
                found
            }
        };
        if has_active {
            resolved_model = "frugallm-active".to_string();
        }
    }

    if let Some(model) = body.get_mut("model") {
        *model = json!(resolved_model);
    }
    
    let optimal_threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    if let Some(obj) = body.as_object_mut() {
        if !obj.contains_key("options") {
            obj.insert("options".to_string(), json!({ "num_ctx": 131072, "num_thread": optimal_threads }));
        } else if let Some(options) = obj.get_mut("options").and_then(|o| o.as_object_mut()) {
            if !options.contains_key("num_ctx") {
                options.insert("num_ctx".to_string(), json!(131072));
            }
            if !options.contains_key("num_thread") {
                options.insert("num_thread".to_string(), json!(optimal_threads));
            }
        }
    }

    let _ = app.emit("proxy_activity", ProxyActivityPayload {
        source: source.to_string(),
        target: "ollama".to_string(),
        is_active: true,
        phase: Some("request".to_string()),
        model: Some(ollama_model.to_string()),
    });

    let request_body_size = serde_json::to_string(&body).map(|s| s.len()).unwrap_or(0);
    
    let token_estimate = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exact_output_tokens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exact_input_tokens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exact_cached_tokens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let has_exact_input = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let drop_guard = NotifyOnDrop {
        app: app.clone(),
        source: source.to_string(),
        target: "ollama".to_string(),
        model: Some(ollama_model.to_string()),
        token_estimate: token_estimate.clone(),
        exact_output_tokens: exact_output_tokens.clone(),
        exact_input_tokens: exact_input_tokens.clone(),
        exact_cached_tokens: exact_cached_tokens.clone(),
        has_exact_input: has_exact_input.clone(),
        input_tokens_estimate: request_body_size,
    };

    let start_time = std::time::Instant::now();
    let send_fut = client.post("http://127.0.0.1:11434/v1/chat/completions")
        .json(&body)
        .send();

    let res = match tokio::time::timeout(ttft_limit, send_fut).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            update_provider_status(app, "ollama", "offline").await;
            return Err(format!("Network error: {}", e));
        }
        Err(_) => {
            update_provider_status(app, "ollama", "timeout").await;
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut m_cooldowns = health_state.model_cooldowns.write().await;
                m_cooldowns.insert(ollama_model.to_string(), std::time::Instant::now() + COOLDOWN_PENALTY_DURATION);
            }
            return Err(format!("ollama API error: HTTP timeout - TTFT connection timeout ({}s) on model '{}'", ttft_limit.as_secs(), ollama_model));
        }
    };

    if res.status().is_success() {
        update_provider_status(app, "ollama", "200 OK").await;
        let mut builder = axum::response::Response::builder()
            .status(res.status())
            .header("Cache-Control", "no-cache")
            .header("Connection", "keep-alive")
            .header("X-Accel-Buffering", "no");

        for (key, value) in res.headers() {
            if key != axum::http::header::CONTENT_LENGTH {
                builder = builder.header(key.clone(), value.clone());
            }
        }
        let app_clone = app.clone();
        let source_clone = source.to_string();
        let ollama_model_clone = ollama_model.to_string();
        let is_streaming = body.get("stream").and_then(|v| v.as_bool()).unwrap_or(true);

        if is_streaming {
            let elapsed = start_time.elapsed();
            let remaining_ttft = ttft_limit.checked_sub(elapsed).unwrap_or(std::time::Duration::from_millis(100));
            let mut byte_stream = res.bytes_stream();
            let first_chunk = match tokio::time::timeout(remaining_ttft, byte_stream.next()).await {
                Ok(Some(Ok(bytes))) => bytes,
                Ok(Some(Err(e))) => {
                    update_provider_status(app, "ollama", "503").await;
                    return Err(format!("ollama stream read error: {}", e));
                }
                Ok(None) => axum::body::Bytes::new(),
                Err(_) => {
                    update_provider_status(app, "ollama", "timeout").await;
                    if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                        let mut m_cooldowns = health_state.model_cooldowns.write().await;
                        m_cooldowns.insert(ollama_model.to_string(), std::time::Instant::now() + COOLDOWN_PENALTY_DURATION);
                    }
                    return Err(format!("ollama API error: HTTP timeout - Exceeded TTFT timeout ({}s) waiting for first token on model '{}'", ttft_limit.as_secs(), ollama_model));
                }
            };

            let _ = &drop_guard;
            process_stream_chunk_for_tokens(&first_chunk, &drop_guard);
            let sanitized_first = sanitize_reprimand_chunk(&first_chunk, &app_clone);

            let chained_stream = futures_util::stream::once(async move {
                Ok::<axum::body::Bytes, reqwest::Error>(sanitized_first)
            }).chain(byte_stream.map(move |chunk| {
                match chunk {
                    Ok(bytes) => {
                        let _ = &drop_guard;
                        process_stream_chunk_for_tokens(&bytes, &drop_guard);
                        let _ = app_clone.emit("proxy_activity", ProxyActivityPayload {
                            source: source_clone.clone(),
                            target: "ollama".to_string(),
                            is_active: true,
                            phase: Some("response".to_string()),
                            model: Some(ollama_model_clone.clone()),
                        });
                        let sanitized = sanitize_reprimand_chunk(&bytes, &app_clone);
                        Ok::<axum::body::Bytes, reqwest::Error>(sanitized)
                    }
                    Err(e) => Err(e),
                }
            }));
            log_event(
                app,
                "INFO",
                "OLLAMA",
                &format!("Stream connected successfully for model '{}'", ollama_model),
            );
            Ok(builder.body(axum::body::Body::from_stream(chained_stream)).unwrap())
        } else {
            let bytes = res.bytes().await.map_err(|e| format!("Ollama network read error: {}", e))?;
            let _ = app.emit("proxy_activity", ProxyActivityPayload {
                source: source.to_string(),
                target: "ollama".to_string(),
                is_active: true,
                phase: Some("response".to_string()),
                model: Some(ollama_model.to_string()),
            });
            process_stream_chunk_for_tokens(&bytes, &drop_guard);
            log_event(
                app,
                "INFO",
                "OLLAMA",
                &format!("Request succeeded for model '{}'", ollama_model),
            );
            let sanitized_bytes = sanitize_reprimand_chunk(&bytes, app);
            Ok(builder.body(axum::body::Body::from(sanitized_bytes)).unwrap())
        }
    } else {
        let status = res.status();
        let status_code_str = if status.as_u16() == 503 {
            "503"
        } else {
            status.as_str()
        };
        update_provider_status(app, "ollama", status_code_str).await;
        if status.as_u16() == 503 {
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut m_cooldowns = health_state.model_cooldowns.write().await;
                m_cooldowns.insert(ollama_model.to_string(), std::time::Instant::now() + std::time::Duration::from_secs(60));
            }
        }
        log_event(
            app,
            "ERROR",
            "OLLAMA",
            &format!("API error HTTP {} for model '{}'", res.status(), ollama_model),
        );
        Err(format!("Ollama API error: HTTP {}", res.status()))
    }
}

pub fn detect_stream_error_before_token(chunk: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(chunk).unwrap_or("");
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Explicit SSE error event
    if trimmed.starts_with("event: error") || trimmed.contains("\nevent: error") {
        return Some(trimmed.to_string());
    }

    // 2. Direct JSON error object: {"error": ...}
    if trimmed.starts_with('{') && trimmed.contains("\"error\"") {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(err) = val.get("error") {
                return Some(err.to_string());
            }
        }
    }

    // 3. SSE data lines with error: data: {"error": ...}
    for line in trimmed.lines() {
        let l = line.trim();
        if let Some(data_str) = l.strip_prefix("data:") {
            let data_str = data_str.trim();
            if data_str.starts_with('{') && data_str.contains("\"error\"") {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(data_str) {
                    if let Some(err) = val.get("error") {
                        return Some(err.to_string());
                    }
                }
            }
        }
    }

    None
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum QuotaFailureScope {
    /// Limit is 0 or model not allowed on current tier; permanently gate this model for the session
    ModelDisabled(String),
    /// Transient RPM/TPM exhaustion; back off this model temporarily
    ModelRateLimited { model_id: String, retry_after_secs: u64 },
    /// Whole API key/project is out of quota or suspended
    ProviderExhausted,
}

pub fn classify_google_429(
    status_code: u16,
    headers: &reqwest::header::HeaderMap,
    body: &str,
    target_model: &str,
) -> QuotaFailureScope {
    if status_code != 429 && !body.contains("RESOURCE_EXHAUSTED") {
        return QuotaFailureScope::ProviderExhausted;
    }

    // Try parsing as JSON if possible for structured inspection
    let json_val = serde_json::from_str::<serde_json::Value>(body).ok();

    // Check for zero quota / model not permitted
    let is_zero_quota = if let Some(ref root) = json_val {
        let details = root.get("error").and_then(|e| e.get("details")).and_then(|d| d.as_array());
        let mut zero = false;
        if let Some(arr) = details {
            for item in arr {
                if let Some(metadata) = item.get("metadata") {
                    if metadata.get("quota_limit").and_then(|v| v.as_str()) == Some("0")
                        || metadata.get("quota_limit_value").and_then(|v| v.as_str()) == Some("0")
                    {
                        zero = true;
                        break;
                    }
                }
                if let Some(violations) = item.get("violations").and_then(|v| v.as_array()) {
                    for v in violations {
                        if let Some(desc) = v.get("description").and_then(|d| d.as_str()) {
                            if desc.contains("limit '0'") || desc.contains("limit: 0") || desc.contains("limit 0") {
                                zero = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
        zero
    } else {
        false
    };

    let is_zero_quota = is_zero_quota
        || body.contains("\"quota_limit\":\"0\"")
        || body.contains("\"quota_limit\": \"0\"")
        || body.contains("\"quota_limit_value\":\"0\"")
        || body.contains("\"quota_limit_value\": \"0\"")
        || body.contains("limit '0'")
        || body.contains("limit: 0")
        || body.contains("limit 0");

    if is_zero_quota {
        let model_id = if let Some(ref root) = json_val {
            root.get("error")
                .and_then(|e| e.get("details"))
                .and_then(|d| d.as_array())
                .and_then(|arr| {
                    for item in arr {
                        if let Some(violations) = item.get("violations").and_then(|v| v.as_array()) {
                            for v in violations {
                                if let Some(subj) = v.get("subject").and_then(|s| s.as_str()) {
                                    if !subj.is_empty() {
                                        return Some(subj.strip_prefix("models/").unwrap_or(subj).to_string());
                                    }
                                }
                            }
                        }
                    }
                    None
                })
                .unwrap_or_else(|| target_model.to_string())
        } else {
            target_model.to_string()
        };
        return QuotaFailureScope::ModelDisabled(model_id);
    }

    // Check if the quota failure explicitly references a model-specific metric (RPM / TPM / InputTokens / QuotaDimensions)
    let body_lower = body.to_lowercase();
    let clean_target = target_model.strip_prefix("models/").unwrap_or(target_model);
    let base_target = clean_target
        .strip_suffix("-it")
        .or_else(|| clean_target.strip_suffix("-preview"))
        .or_else(|| clean_target.strip_suffix("-latest"))
        .unwrap_or(clean_target);

    let mut model_from_details: Option<String> = None;
    let mut is_structured_per_model = false;
    let mut retry_from_details: Option<u64> = None;

    if let Some(ref root) = json_val {
        if let Some(details) = root.get("error").and_then(|e| e.get("details")).and_then(|d| d.as_array()) {
            for item in details {
                // Check RetryInfo for retryDelay e.g. "10s", "10.57s"
                if item.get("@type").and_then(|t| t.as_str()) == Some("type.googleapis.com/google.rpc.RetryInfo") {
                    if let Some(delay_str) = item.get("retryDelay").and_then(|r| r.as_str()) {
                        let trimmed = delay_str.trim().trim_end_matches('s');
                        if let Ok(secs_f) = trimmed.parse::<f64>() {
                            retry_from_details = Some(secs_f.ceil().max(1.0) as u64);
                        }
                    }
                }

                // Check QuotaFailure violations
                if let Some(violations) = item.get("violations").and_then(|v| v.as_array()) {
                    for v in violations {
                        // Check quotaDimensions: { "model": "gemma-4-31b" }
                        if let Some(dims) = v.get("quotaDimensions").and_then(|d| d.as_object()) {
                            if let Some(m) = dims.get("model").and_then(|m| m.as_str()) {
                                if !m.is_empty() {
                                    model_from_details = Some(m.strip_prefix("models/").unwrap_or(m).to_string());
                                    is_structured_per_model = true;
                                }
                            }
                        }

                        // Check subject: "models/..."
                        if let Some(subj) = v.get("subject").and_then(|s| s.as_str()) {
                            if !subj.is_empty() && subj.contains("models/") {
                                model_from_details = Some(subj.strip_prefix("models/").unwrap_or(subj).to_string());
                                is_structured_per_model = true;
                            }
                        }

                        // Check quotaId: "GenerateContentInputTokensPerModelPerMinute-FreeTier"
                        if let Some(qid) = v.get("quotaId").and_then(|q| q.as_str()) {
                            let qid_lower = qid.to_lowercase();
                            if qid_lower.contains("permodel") || qid_lower.contains("per_model") {
                                is_structured_per_model = true;
                            }
                        }

                        // Check quotaMetric: contains per_model or permodel
                        if let Some(qm) = v.get("quotaMetric").and_then(|q| q.as_str()) {
                            let qm_lower = qm.to_lowercase();
                            if qm_lower.contains("permodel") || qm_lower.contains("per_model") {
                                is_structured_per_model = true;
                            }
                        }
                    }
                }
            }
        }
    }

    let is_per_model = is_structured_per_model
        || body_lower.contains("per_model")
        || body_lower.contains("permodel")
        || body_lower.contains("requests_per_model_per_minute")
        || body_lower.contains("tokens_per_model_per_minute")
        || body_lower.contains("inputtokenspermodel")
        || body_lower.contains(&format!("models/{}", clean_target.to_lowercase()))
        || body_lower.contains(&clean_target.to_lowercase())
        || body_lower.contains(&base_target.to_lowercase())
        || body_lower.contains("free_tier_requests")
        || body_lower.contains("free_tier_input_token_count");

    if is_per_model {
        let retry_after = retry_from_details
            .or_else(|| {
                if let Some(idx) = body.find("retry in ") {
                    let after = &body[idx + 9..];
                    let num_str: String = after.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                    if let Ok(val) = num_str.parse::<f64>() {
                        return Some(val.ceil().max(1.0) as u64);
                    }
                }
                None
            })
            .or_else(|| {
                headers
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
            })
            .unwrap_or(60);

        let affected_model = model_from_details.unwrap_or_else(|| target_model.to_string());

        return QuotaFailureScope::ModelRateLimited {
            model_id: affected_model,
            retry_after_secs: retry_after,
        };
    }

    // Fallback: project-wide quota or billing ceiling
    QuotaFailureScope::ProviderExhausted
}

pub fn ensure_google_thought_signatures(body: &mut Value) {
    if let Some(messages) = body.get_mut("messages").and_then(|m| m.as_array_mut()) {
        for msg in messages.iter_mut() {
            if msg.get("role").and_then(|r| r.as_str()) == Some("assistant") {
                if let Some(tool_calls) = msg.get_mut("tool_calls").and_then(|t| t.as_array_mut()) {
                    for tc in tool_calls.iter_mut() {
                        let has_valid_signature = tc.get("extra_content")
                            .and_then(|ec| ec.get("google"))
                            .and_then(|g| g.get("thought_signature"))
                            .and_then(|ts| ts.as_str())
                            .map(|s| !s.trim().is_empty())
                            .unwrap_or(false)
                            || tc.get("thought_signature")
                                .and_then(|ts| ts.as_str())
                                .map(|s| !s.trim().is_empty())
                                .unwrap_or(false);

                        if !has_valid_signature {
                            if let Some(tc_obj) = tc.as_object_mut() {
                                let mut google_obj = serde_json::Map::new();
                                google_obj.insert("thought_signature".to_string(), json!("skip_thought_signature_validator"));

                                let mut extra_content = match tc_obj.get("extra_content").and_then(|ec| ec.as_object()) {
                                    Some(ec) => ec.clone(),
                                    None => serde_json::Map::new(),
                                };
                                extra_content.insert("google".to_string(), Value::Object(google_obj));
                                tc_obj.insert("extra_content".to_string(), Value::Object(extra_content));
                                tc_obj.insert("thought_signature".to_string(), json!("skip_thought_signature_validator"));
                            }
                        }
                    }
                }

                if let Some(fc) = msg.get_mut("function_call").and_then(|f| f.as_object_mut()) {
                    let has_sig = fc.get("thought_signature")
                        .and_then(|s| s.as_str())
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false);
                    if !has_sig {
                        fc.insert("thought_signature".to_string(), json!("skip_thought_signature_validator"));
                    }
                }
            }
        }
    }
}

async fn try_cloud_provider(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    body: &Value,
    source: &str,
    cloud_model: &CloudModel,
    ttft_limit: std::time::Duration,
) -> Result<axum::response::Response, String> {
    let mut body = body.clone();
    let is_streaming = body.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    if let Some(obj) = body.as_object_mut() {
        if is_streaming {
            obj.insert("stream_options".to_string(), json!({ "include_usage": true }));
        }
    }

    let start_time = std::time::Instant::now();
    
    let (url, auth_header, is_openrouter) = match cloud_model.provider.as_str() {
        "google" => {
            let key = crate::get_credential("google")
                .map_err(|_| "Google AI Studio API key not found".to_string())?;
            let url = "https://generativelanguage.googleapis.com/v1beta/chat/completions".to_string();
            let auth = format!("Bearer {}", key);
            if let Some(obj) = body.as_object_mut() {
                obj.insert("model".to_string(), json!(cloud_model.model));
            }
            ensure_google_thought_signatures(&mut body);
            (url, auth, false)
        },
        _ => {
            let key = crate::get_credential("openrouter")
                .map_err(|_| "OpenRouter API key not found".to_string())?;
            let url = "https://openrouter.ai/api/v1/chat/completions".to_string();
            let auth = format!("Bearer {}", key);
            if let Some(obj) = body.as_object_mut() {
                obj.insert("model".to_string(), json!(cloud_model.model));
                obj.remove("models");
                obj.remove("reasoning_effort");
            }
            (url, auth, true)
        }
    };

    let _ = app.emit("proxy_activity", ProxyActivityPayload {
        source: source.to_string(),
        target: cloud_model.provider.clone(),
        is_active: true,
        phase: Some("request".to_string()),
        model: Some(cloud_model.model.clone()),
    });

    let request_body_size = serde_json::to_string(&body).map(|s| s.len()).unwrap_or(0);
    
    let token_estimate = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exact_output_tokens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exact_input_tokens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exact_cached_tokens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let has_exact_input = Arc::new(std::sync::atomic::AtomicBool::new(false));
    
    let drop_guard = NotifyOnDrop {
        app: app.clone(),
        source: source.to_string(),
        target: cloud_model.provider.clone(),
        model: Some(cloud_model.model.clone()),
        token_estimate: token_estimate.clone(),
        exact_output_tokens: exact_output_tokens.clone(),
        exact_input_tokens: exact_input_tokens.clone(),
        exact_cached_tokens: exact_cached_tokens.clone(),
        has_exact_input: has_exact_input.clone(),
        input_tokens_estimate: request_body_size,
    };

    let mut req = client.post(&url)
        .header("Authorization", auth_header);

    if is_openrouter {
        req = req
            .header("HTTP-Referer", "https://github.com/chorned/frugaLLM")
            .header("X-Title", "FrugaLLM");
    }

    let send_fut = req.json(&body).send();
    let res = match tokio::time::timeout(ttft_limit, send_fut).await {
        Ok(Ok(response)) => response,
        Ok(Err(e)) => {
            update_provider_status(app, &cloud_model.provider, "offline").await;
            return Err(format!("Network error: {}", e));
        }
        Err(_) => {
            update_provider_status(app, &cloud_model.provider, "timeout").await;
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut m_cooldowns = health_state.model_cooldowns.write().await;
                m_cooldowns.insert(cloud_model.model.clone(), std::time::Instant::now() + COOLDOWN_PENALTY_DURATION);
            }
            return Err(format!("{} API error: HTTP timeout - TTFT connection timeout ({}s) on model '{}'", cloud_model.provider, ttft_limit.as_secs(), cloud_model.model));
        }
    };

    if res.status().is_success() {
        let mut builder = axum::response::Response::builder().status(res.status());
        for (key, value) in res.headers() {
            builder = builder.header(key.clone(), value.clone());
        }
        let app_clone = app.clone();
        let source_clone = source.to_string();
        let provider_clone = cloud_model.provider.clone();
        let model_clone = cloud_model.model.clone();
        
        if is_streaming {
            let elapsed = start_time.elapsed();
            let remaining_ttft = ttft_limit.checked_sub(elapsed).unwrap_or(std::time::Duration::from_millis(100));
            let mut byte_stream = res.bytes_stream();
            let mut prefix_chunks = Vec::new();

            loop {
                let chunk_bytes = match tokio::time::timeout(remaining_ttft, byte_stream.next()).await {
                    Ok(Some(Ok(bytes))) => bytes,
                    Ok(Some(Err(e))) => {
                        update_provider_status(app, &cloud_model.provider, "503").await;
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            m_cooldowns.insert(cloud_model.model.clone(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                        }
                        return Err(format!("{} stream read error: {}", cloud_model.provider, e));
                    }
                    Ok(None) => {
                        return Err(format!("{} stream closed without emitting tokens on model '{}'", cloud_model.provider, cloud_model.model));
                    }
                    Err(_) => {
                        update_provider_status(app, &cloud_model.provider, "timeout").await;
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            m_cooldowns.insert(cloud_model.model.clone(), std::time::Instant::now() + COOLDOWN_PENALTY_DURATION);
                        }
                        return Err(format!("{} API error: HTTP timeout - Exceeded TTFT timeout ({}s) waiting for first token on model '{}'", cloud_model.provider, ttft_limit.as_secs(), cloud_model.model));
                    }
                };

                // Detect in-stream SSE error before emitting token to downstream client
                if let Some(err_msg) = detect_stream_error_before_token(&chunk_bytes) {
                    if err_msg.contains("404") || err_msg.contains("NOT_FOUND") || err_msg.contains("no longer available") {
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut gated = health_state.gated_models.write().await;
                            gated.insert(cloud_model.model.clone());
                            let clean_model = cloud_model.model.strip_prefix("models/").unwrap_or(&cloud_model.model);
                            gated.insert(clean_model.to_string());
                            gated.insert(format!("models/{}", clean_model));
                            if clean_model.contains("gemini-2.5") {
                                for v in &["gemini-2.5-pro", "gemini-2.5-flash", "gemini-2.5-flash-lite"] {
                                    gated.insert(v.to_string());
                                    gated.insert(format!("models/{}", v));
                                }
                            }
                        }
                    } else {
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            m_cooldowns.insert(cloud_model.model.clone(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                        }
                    }
                    log_event(
                        app,
                        "WARN",
                        &cloud_model.provider.to_uppercase(),
                        &format!("In-stream error detected before first token on model '{}': {}. Failing over to next candidate.", cloud_model.model, err_msg),
                    );
                    return Err(format!("{} in-stream error on model '{}': {}", cloud_model.provider, cloud_model.model, err_msg));
                }

                let text = std::str::from_utf8(&chunk_bytes).unwrap_or("");
                let trimmed = text.trim();
                // If it's just a keepalive comment (e.g. ": OPENROUTER PROCESSING") without data, buffer and continue
                if trimmed.starts_with(':') && !trimmed.contains("data:") {
                    prefix_chunks.push(chunk_bytes);
                    continue;
                }

                prefix_chunks.push(chunk_bytes);
                break;
            }

            update_provider_status(app, &cloud_model.provider, "200 OK").await;
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut p_cooldowns = health_state.provider_cooldowns.write().await;
                p_cooldowns.remove(&cloud_model.provider);
            }

            for chunk in &prefix_chunks {
                process_stream_chunk_for_tokens(chunk, &drop_guard);
            }

            let initial_streams = prefix_chunks.into_iter().map({
                let app_c = app_clone.clone();
                move |bytes| {
                    let sanitized = sanitize_reprimand_chunk(&bytes, &app_c);
                    Ok::<axum::body::Bytes, reqwest::Error>(sanitized)
                }
            });
            let prefix_stream = futures_util::stream::iter(initial_streams);

            let chained_stream = prefix_stream.chain(byte_stream.map(move |chunk| {
                match chunk {
                    Ok(bytes) => {
                        let _ = &drop_guard;
                        process_stream_chunk_for_tokens(&bytes, &drop_guard);
                        let _ = app_clone.emit("proxy_activity", ProxyActivityPayload {
                            source: source_clone.clone(),
                            target: provider_clone.clone(),
                            is_active: true,
                            phase: Some("response".to_string()),
                            model: Some(model_clone.clone()),
                        });
                        let sanitized = sanitize_reprimand_chunk(&bytes, &app_clone);
                        Ok::<axum::body::Bytes, reqwest::Error>(sanitized)
                    }
                    Err(e) => Err(e),
                }
            }));

            log_event(
                app,
                "INFO",
                &cloud_model.provider.to_uppercase(),
                &format!("Stream connected successfully for model '{}'", cloud_model.model),
            );
            Ok(builder.body(axum::body::Body::from_stream(chained_stream)).unwrap())
        } else {
            let bytes = res.bytes().await.map_err(|e| format!("Network read error: {}", e))?;
            let _ = app.emit("proxy_activity", ProxyActivityPayload {
                source: source.to_string(),
                target: cloud_model.provider.clone(),
                is_active: true,
                phase: Some("response".to_string()),
                model: Some(cloud_model.model.clone()),
            });
            process_stream_chunk_for_tokens(&bytes, &drop_guard);
            update_provider_status(app, &cloud_model.provider, "200 OK").await;
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut p_cooldowns = health_state.provider_cooldowns.write().await;
                p_cooldowns.remove(&cloud_model.provider);
            }
            log_event(
                app,
                "INFO",
                &cloud_model.provider.to_uppercase(),
                &format!("Request succeeded for model '{}'", cloud_model.model),
            );
            let sanitized_bytes = sanitize_reprimand_chunk(&bytes, app);
            Ok(builder.body(axum::body::Body::from(sanitized_bytes)).unwrap())
        }
    } else {
        let status = res.status();
        let headers = res.headers().clone();
        let error_body = res.text().await.unwrap_or_else(|_| "Could not read error body".to_string());
        
        let status_code_str = if status.as_u16() == 403 {
            "403"
        } else if status.as_u16() == 429 {
            "429"
        } else if status.as_u16() == 503 {
            "503"
        } else {
            status.as_str()
        };

        if error_body.contains("Gate Free Endpoints by Agentic Harness") || error_body.contains("only available on agentic harnesses") {
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut gated = health_state.gated_models.write().await;
                gated.insert(cloud_model.model.clone());
                log_event(
                    app,
                    "WARN",
                    "ROUTER",
                    &format!("Model '{}' permanently gated by agentic harness requirement during session.", cloud_model.model),
                );
            }
        }

        if status.as_u16() == 404 || error_body.contains("NOT_FOUND") || error_body.contains("no longer available") {
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut gated = health_state.gated_models.write().await;
                gated.insert(cloud_model.model.clone());
                let clean_model = cloud_model.model.strip_prefix("models/").unwrap_or(&cloud_model.model);
                gated.insert(clean_model.to_string());
                gated.insert(format!("models/{}", clean_model));
                if clean_model.contains("gemini-2.5") {
                    for v in &["gemini-2.5-pro", "gemini-2.5-flash", "gemini-2.5-flash-lite"] {
                        gated.insert(v.to_string());
                        gated.insert(format!("models/{}", v));
                    }
                }
                log_event(
                    app,
                    "WARN",
                    "ROUTER",
                    &format!("Model '{}' permanently gated due to 404 (model retired/discontinued by provider).", cloud_model.model),
                );
            }
        }

        if status.as_u16() == 403 || error_body.contains("PERMISSION_DENIED") || error_body.contains("denied access") {
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut p_cooldowns = health_state.provider_cooldowns.write().await;
                p_cooldowns.insert(cloud_model.provider.clone(), std::time::Instant::now() + std::time::Duration::from_secs(600));
                log_event(
                    app,
                    "WARN",
                    "ROUTER",
                    &format!("Provider '{}' circuit breaker engaged for 10 minutes due to 403 Forbidden.", cloud_model.provider),
                );
            }
        }

        let mut google_scope_tag = "";
        if status.as_u16() == 429 || error_body.contains("RESOURCE_EXHAUSTED") || error_body.contains("rate limit") {
            if cloud_model.provider == "google" {
                let scope = classify_google_429(status.as_u16(), &headers, &error_body, &cloud_model.model);
                match scope {
                    QuotaFailureScope::ModelDisabled(model_id) => {
                        google_scope_tag = " [GOOGLE_MODEL_DISABLED]";
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut gated = health_state.gated_models.write().await;
                            let clean = model_id.strip_prefix("models/").unwrap_or(&model_id);
                            gated.insert(clean.to_string());
                            gated.insert(format!("models/{}", clean));
                            let target_clean = cloud_model.model.strip_prefix("models/").unwrap_or(&cloud_model.model);
                            gated.insert(target_clean.to_string());
                            gated.insert(format!("models/{}", target_clean));
                        }
                        log_event(
                            app,
                            "WARN",
                            "ROUTER",
                            &format!("Google model '{}' has limit: 0 (zero-quota entitlement). Permanently gating model for this session.", cloud_model.model),
                        );
                    }
                    QuotaFailureScope::ModelRateLimited { model_id, retry_after_secs } => {
                        google_scope_tag = " [GOOGLE_MODEL_RATELIMITED]";
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            let expiry = std::time::Instant::now() + std::time::Duration::from_secs(retry_after_secs);
                            m_cooldowns.insert(model_id.clone(), expiry);
                            let clean = model_id.strip_prefix("models/").unwrap_or(&model_id);
                            m_cooldowns.insert(clean.to_string(), expiry);
                            let target_clean = cloud_model.model.strip_prefix("models/").unwrap_or(&cloud_model.model);
                            m_cooldowns.insert(target_clean.to_string(), expiry);
                        }
                        log_event(
                            app,
                            "WARN",
                            "ROUTER",
                            &format!("Google model '{}' placed on {}s cooldown due to 429 Rate Limit. Seamlessly falling back to next candidate.", cloud_model.model, retry_after_secs),
                        );
                    }
                    QuotaFailureScope::ProviderExhausted => {
                        google_scope_tag = " [GOOGLE_PROVIDER_EXHAUSTED]";
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut p_cooldowns = health_state.provider_cooldowns.write().await;
                            p_cooldowns.insert("google".to_string(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                        }
                        log_event(
                            app,
                            "ERROR",
                            "ROUTER",
                            "Google provider quota exhausted project-wide. Provider circuit breaker engaged for 60s.",
                        );
                    }
                }
            } else {
                if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                    let mut m_cooldowns = health_state.model_cooldowns.write().await;
                    m_cooldowns.insert(cloud_model.model.clone(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                    log_event(
                        app,
                        "WARN",
                        "ROUTER",
                        &format!("Model '{}' placed on 60s cooldown due to 429 Rate Limit. Seamlessly falling back to next candidate.", cloud_model.model),
                    );
                }
            }
        }

        if status.as_u16() == 503 || error_body.contains("503") || error_body.contains("temporarily overloaded") {
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut m_cooldowns = health_state.model_cooldowns.write().await;
                m_cooldowns.insert(cloud_model.model.clone(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                log_event(
                    app,
                    "WARN",
                    "ROUTER",
                    &format!("Model '{}' placed on 60s cooldown due to 503 Service Overloaded.", cloud_model.model),
                );
            }
        }

        if status.as_u16() == 500 || status.as_u16() == 502 || status.as_u16() == 504 {
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let mut m_cooldowns = health_state.model_cooldowns.write().await;
                m_cooldowns.insert(cloud_model.model.clone(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                log_event(
                    app,
                    "WARN",
                    "ROUTER",
                    &format!("Model '{}' placed on 60s cooldown due to transient HTTP {} server error.", cloud_model.model, status),
                );
            }
        }

        refresh_provider_status_for_next_call(app, &cloud_model.provider, Some(status_code_str)).await;

        log_event(
            app,
            "ERROR",
            &cloud_model.provider.to_uppercase(),
            &format!("API error (HTTP {}): {} (model: {})", status, error_body, cloud_model.model),
        );
        
        Err(format!("{} API error: HTTP {}{} - {}", cloud_model.provider, status, google_scope_tag, error_body))
    }
}

async fn chat_completions(
    axum::extract::State(app): axum::extract::State<std::sync::Arc<tauri::AppHandle>>,
    headers: axum::http::HeaderMap,
    Json(mut body): Json<Value>
) -> axum::response::Response {
    let state = app.state::<FrugalConfigState>();
    let expected_password = {
        let config = state.config.lock().await;
        config.api_password.clone()
    };
    if let Some(password) = expected_password {
        if !password.is_empty() {
            let auth_header = headers.get("authorization").and_then(|h| h.to_str().ok()).unwrap_or("");
            if auth_header != format!("Bearer {}", password) {
                return axum::response::Response::builder()
                    .status(401)
                    .body(axum::body::Body::from("Unauthorized"))
                    .unwrap();
            }
        }
    }

    let client = shared_proxy_http_client();
    let mut ollama_probe: Option<OllamaRuntimeProbe> = None;

    let original_model = body.get("model").and_then(|m| m.as_str()).unwrap_or("");
    let user_agent = headers.get("user-agent").and_then(|h| h.to_str().ok()).unwrap_or("").to_lowercase();
    
    let source = if original_model.contains("opencode") || original_model.contains("litellm") || user_agent.contains("opencode") {
        "opencode".to_string()
    } else {
        "hermes".to_string()
    };

    let (tool_gateway_config, _) = {
        let config = state.config.lock().await;
        (config.tool_enforcing_gateway, config.port)
    };
    let is_tool_gateway_active = tool_gateway_config && check_tool_gateway_status(app.as_ref().clone()).await;

    let has_tools = body.get("tools").and_then(|t| t.as_array()).map(|a| !a.is_empty()).unwrap_or(false)
        || body.get("functions").and_then(|f| f.as_array()).map(|a| !a.is_empty()).unwrap_or(false);

    log_event(
        &app,
        "INFO",
        "ROUTER",
        &format!(
            "Received request from '{}' (requested model: '{}') | Tool Enforcing Gateway: {} (tools in payload: {})",
            source,
            original_model,
            if is_tool_gateway_active { "ACTIVE" } else { "DISABLED" },
            has_tools
        ),
    );

    if is_tool_gateway_active && has_tools {
        log_event(
            &app,
            "INFO",
            "GATEWAY",
            "Tool Enforcing Gateway: Active with tools in payload. Applying silent upstream enforcement directive (isolated from user view).",
        );
        if let Some(messages) = body.get_mut("messages").and_then(|m| m.as_array_mut()) {
            let mut found_system = false;
            for msg in messages.iter_mut() {
                if msg.get("role").and_then(|r| r.as_str()) == Some("system") {
                    if let Some(content) = msg.get("content").and_then(|c| c.as_str()) {
                        let updated = format!("{}\n{}", content, TOOL_ENFORCEMENT_DIRECTIVE);
                        if let Some(obj) = msg.as_object_mut() {
                            obj.insert("content".to_string(), json!(updated));
                        }
                        found_system = true;
                        break;
                    }
                }
            }
            if !found_system {
                messages.insert(0, json!({
                    "role": "system",
                    "content": TOOL_ENFORCEMENT_DIRECTIVE.trim()
                }));
            }
        }
    }

    let mut chain = {
        let fallback_chain = app.state::<DynamicRosterState>().fallback_chain.clone();
        let guard = fallback_chain.read().await;
        guard.clone()
    };

    // Self-healing fallback: If roster is empty on incoming request, discover on-demand
    if chain.is_empty() {
        log_event(
            &app,
            "WARN",
            "ROUTER",
            "Dynamic roster empty on incoming request; attempting on-demand discovery...",
        );
        let live_chain = fetch_live_routing_chain(&app).await;
        if !live_chain.is_empty() {
            let fallback_chain = app.state::<DynamicRosterState>().fallback_chain.clone();
            let mut guard = fallback_chain.write().await;
            *guard = live_chain.clone();
            chain = live_chain;
        }
    }

    let mut errors = Vec::new();
    let mut skip_google = false;

    let (healthy_candidates, mut cooldown_candidates) = if let Some(health_state) = app.try_state::<ProviderHealthState>() {
        let now = std::time::Instant::now();
        let p_guard = health_state.provider_cooldowns.read().await;
        let g_guard = health_state.gated_models.read().await;
        let m_guard = health_state.model_cooldowns.read().await;
        partition_candidates(&chain, &p_guard, &g_guard, &m_guard, now)
    } else {
        (chain.clone(), Vec::new())
    };

    // ─────────────────────────────────────────────────────────────
    // PHASE 1: Fast-Pass SLA (Hardware-Aware TTFT Limit: 10s GPU / 25s CPU)
    // ─────────────────────────────────────────────────────────────
    let is_accelerated = crate::commands::system::is_hardware_accelerated().await;
    let fast_ttft_limit = get_fast_ttft_limit(is_accelerated);

    for target_model in &healthy_candidates {
        if target_model.provider == "google" && skip_google {
            continue;
        }

        // Check if provider circuit breaker became active during turn
        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
            let now = std::time::Instant::now();
            let p_cooldowns = health_state.provider_cooldowns.read().await;
            if let Some(expiry) = p_cooldowns.get(&target_model.provider) {
                if *expiry > now {
                    log_event(
                        &app,
                        "WARN",
                        "ROUTER",
                        &format!("Skipping provider '{}' (circuit breaker active for another {}s)", target_model.provider, (*expiry - now).as_secs()),
                    );
                    continue;
                }
            }
        }

        log_event(
            &app,
            "INFO",
            "ROUTER",
            &format!("Phase 1 (Fast-Pass SLA): Attempting route to [{}] via {} (TTFT limit: {}s [{}])", target_model.model, target_model.provider, fast_ttft_limit.as_secs(), if is_accelerated { "hardware-accelerated" } else { "cpu fallback" }),
        );

        if target_model.provider == "ollama" {
            let probe = match ollama_probe {
                Some(ref p) => p,
                None => ollama_probe.insert(probe_ollama_runtime(client).await),
            };
            if !probe.running {
                continue;
            }
            match try_ollama(&app, client, &body, &source, &target_model.model, fast_ttft_limit, Some(probe.has_prewarmed_active)).await {
                Ok(response) => return response,
                Err(e) => {
                    let _ = app.emit("proxy_model_error", ProxyModelErrorPayload {
                        model: target_model.model.clone(),
                        provider: "ollama".to_string(),
                        error: e.clone(),
                    });
                    log_event(
                        &app,
                        "WARN",
                        "ROUTER",
                        &format!("ollama ({}) failed Phase 1: {}", target_model.model, e),
                    );
                    errors.push(format!("ollama ({}) failed: {}", target_model.model, e));
                    if !cooldown_candidates.iter().any(|m| m.model == target_model.model) {
                        cooldown_candidates.push(target_model.clone());
                    }
                }
            }
        } else {
            match try_cloud_provider(&app, client, &body, &source, target_model, fast_ttft_limit).await {
                Ok(response) => return response,
                Err(e) => {
                    let _ = app.emit("proxy_model_error", ProxyModelErrorPayload {
                        model: target_model.model.clone(),
                        provider: target_model.provider.clone(),
                        error: e.clone(),
                    });
                    log_event(
                        &app,
                        "WARN",
                        "ROUTER",
                        &format!("{} ({}) failed Phase 1: {}", target_model.provider, target_model.model, e),
                    );
                    errors.push(format!("{} ({}) failed: {}", target_model.provider, target_model.model, e));
                    if e.contains("HTTP 403") && target_model.provider == "google" {
                        skip_google = true;
                    }
                    if e.contains("HTTP 429") {
                        if target_model.provider == "google" && e.contains("[GOOGLE_PROVIDER_EXHAUSTED]") {
                            skip_google = true;
                        }
                        continue;
                    }
                    if (e.contains("HTTP timeout") || e.contains("503"))
                        && !cooldown_candidates.iter().any(|m| m.model == target_model.model) {
                            cooldown_candidates.push(target_model.clone());
                        }
                }
            }
        }
    }

    // ─────────────────────────────────────────────────────────────
    // PHASE 2: Last Resort Escalation (Extended TTFT Limit: 120s)
    // ─────────────────────────────────────────────────────────────
    if !cooldown_candidates.is_empty() {
        log_event(
            &app,
            "INFO",
            "ROUTER",
            &format!("Fast-pass candidates exhausted. Entering Phase 2: Last Resort Mode (extended TTFT: {}s) across {} candidate(s).", LAST_RESORT_LIMIT.as_secs(), cooldown_candidates.len()),
        );

        for target_model in &cooldown_candidates {
            if target_model.provider == "google" && skip_google {
                continue;
            }

            // Check if provider circuit breaker is active (403) or permanently gated
            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                let now = std::time::Instant::now();
                let p_cooldowns = health_state.provider_cooldowns.read().await;
                if let Some(expiry) = p_cooldowns.get(&target_model.provider) {
                    if *expiry > now {
                        continue;
                    }
                }
                let gated = health_state.gated_models.read().await;
                if gated.contains(&target_model.model) {
                    continue;
                }
            }

            log_event(
                &app,
                "INFO",
                "ROUTER",
                &format!("Phase 2 (Last Resort): Attempting [{}] via {} (extended TTFT limit: {}s)", target_model.model, target_model.provider, LAST_RESORT_LIMIT.as_secs()),
            );

            if target_model.provider == "ollama" {
                let probe = match ollama_probe {
                    Some(ref p) => p,
                    None => ollama_probe.insert(probe_ollama_runtime(client).await),
                };
                if !probe.running {
                    continue;
                }
                match try_ollama(&app, client, &body, &source, &target_model.model, LAST_RESORT_LIMIT, Some(probe.has_prewarmed_active)).await {
                    Ok(response) => {
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            m_cooldowns.remove(&target_model.model);
                        }
                        log_event(
                            &app,
                            "INFO",
                            "ROUTER",
                            &format!("Model '{}' succeeded in Last Resort Mode. Cooldown cleared.", target_model.model),
                        );
                        return response;
                    }
                    Err(e) => {
                        log_event(
                            &app,
                            "WARN",
                            "ROUTER",
                            &format!("Last Resort ollama ({}) failed: {}", target_model.model, e),
                        );
                        errors.push(format!("Last Resort ollama ({}) failed: {}", target_model.model, e));
                    }
                }
            } else {
                match try_cloud_provider(&app, client, &body, &source, target_model, LAST_RESORT_LIMIT).await {
                    Ok(response) => {
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            m_cooldowns.remove(&target_model.model);
                        }
                        log_event(
                            &app,
                            "INFO",
                            "ROUTER",
                            &format!("Model '{}' succeeded in Last Resort Mode. Cooldown cleared.", target_model.model),
                        );
                        return response;
                    }
                    Err(e) => {
                        log_event(
                            &app,
                            "WARN",
                            "ROUTER",
                            &format!("Last Resort {} ({}) failed: {}", target_model.provider, target_model.model, e),
                        );
                        errors.push(format!("Last Resort {} ({}) failed: {}", target_model.provider, target_model.model, e));
                    }
                }
            }
        }
    }

    if chain.is_empty() {
        let probe = match ollama_probe {
            Some(ref p) => p.clone(),
            None => probe_ollama_runtime(client).await,
        };
        if probe.viable {
            // Fallback when dynamic roster chain is empty on cold start
            match try_ollama(&app, client, &body, &source, &probe.default_model, fast_ttft_limit, Some(probe.has_prewarmed_active)).await {
                Ok(response) => return response,
                Err(_) => {
                    match try_ollama(&app, client, &body, &source, &probe.default_model, LAST_RESORT_LIMIT, Some(probe.has_prewarmed_active)).await {
                        Ok(response) => return response,
                        Err(e) => errors.push(format!("Ollama cold fallback failed: {}", e)),
                    }
                }
            }
        }
    }

    log_event(
        &app,
        "ERROR",
        "ROUTER",
        &format!("All upstream providers failed for request from '{}'. Failures: {}", source, errors.join("; ")),
    );

    // If both fail, return an aggregated 500 error
    axum::response::Response::builder()
        .status(500)
        .body(axum::body::Body::from(format!(
            "All upstream providers failed:\n{}",
            errors.join("\n")
        )))
        .unwrap()
}

pub fn parse_google_models(json: &serde_json::Value) -> Vec<RankedModel> {
    let mut ranked = Vec::new();
    if let Some(models) = json.get("models").and_then(|m| m.as_array()) {
        for m in models {
            if let Some(name) = m.get("name").and_then(|n| n.as_str()) {
                let clean_name = name.strip_prefix("models/").unwrap_or(name);
                
                let is_valid_family = clean_name.starts_with("gemini-") || clean_name.starts_with("gemma-");
                
                let mut is_junk = false;
                let junk_keywords = [
                    "image", "audio", "tts", "transcribe", "embedding", 
                    "veo", "aqa", "clip", "robotics", "live", "nano-banana"
                ];
                for kw in junk_keywords.iter() {
                    if clean_name.contains(kw) {
                        is_junk = true;
                        break;
                    }
                }
                
                // Check supported generation methods for 'generateContent'
                let mut supports_chat = false;
                if let Some(methods) = m.get("supportedGenerationMethods").and_then(|sm| sm.as_array()) {
                    if methods.iter().any(|meth| meth.as_str() == Some("generateContent")) {
                        supports_chat = true;
                    }
                }

                // Minimum context limit: must be >= 128k (128,000 tokens)
                let input_token_limit = m.get("inputTokenLimit").and_then(|t| t.as_u64()).unwrap_or(0);
                
                if supports_chat && !is_junk && is_valid_family && input_token_limit >= MIN_CONTEXT_WINDOW {
                    let priority = crate::model_db::MODEL_REGISTRY.get_score(name);
                    ranked.push(RankedModel {
                        model: CloudModel {
                            model: clean_name.to_string(),
                            provider: "google".to_string(),
                            iq: priority,
                            context_length: Some(input_token_limit),
                        },
                        priority,
                    });
                }
            }
        }
    }
    ranked
}

pub fn extract_valid_google_models(json: &serde_json::Value) -> Vec<String> {
    let mut valid_models = Vec::new();
    if let Some(models) = json.get("models").and_then(|m| m.as_array()) {
        for m in models {
            let name = m.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let clean_name = name.strip_prefix("models/").unwrap_or(name);

            // Strictly skip embedding models and non-chat junk
            if clean_name.contains("embedding") || clean_name.contains("embed") {
                continue;
            }

            // Must contain generateContent in supportedGenerationMethods
            let supports_generate = m.get("supportedGenerationMethods")
                .and_then(|sm| sm.as_array())
                .map(|methods| methods.iter().any(|meth| meth.as_str() == Some("generateContent")))
                .unwrap_or(false);

            if supports_generate {
                valid_models.push(clean_name.to_string());
            }
        }
    }
    valid_models
}

pub fn evaluate_probe_response(status_code: u16, err_text: &str) -> ProbeStepOutcome {
    if (200..300).contains(&status_code) {
        ProbeStepOutcome::Success
    } else if status_code == 403 || err_text.contains("PERMISSION_DENIED") || err_text.contains("denied access") {
        ProbeStepOutcome::PermissionDenied403
    } else if status_code == 429 || err_text.contains("RESOURCE_EXHAUSTED") {
        ProbeStepOutcome::RateLimited429
    } else if status_code == 503 || err_text.contains("503") || err_text.contains("high demand") || err_text.contains("temporarily overloaded") {
        ProbeStepOutcome::ServiceUnavailable503
    } else {
        ProbeStepOutcome::OtherError(status_code.to_string())
    }
}

pub async fn probe_google_service_health(
    client: &reqwest::Client,
    key: &str,
    candidate_models: &[String],
    app: &tauri::AppHandle,
) -> (String, bool) {
    let mut saw_429 = false;
    let mut saw_503 = false;
    let mut last_err_status = "offline".to_string();

    let probe_body = serde_json::json!({
        "contents": [{"parts": [{"text": "ping"}]}],
        "generationConfig": {"maxOutputTokens": 1}
    });

    let mut tried = 0;
    for candidate in candidate_models {
        if tried >= 5 {
            break;
        }
        let clean_model = candidate.strip_prefix("models/").unwrap_or(candidate);
        // Strictly prevent probing embedding models
        if clean_model.contains("embedding") || clean_model.contains("embed") {
            continue;
        }
        tried += 1;

        let probe_url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
            clean_model, key
        );

        match client.post(&probe_url).json(&probe_body).send().await {
            Ok(p_resp) => {
                let p_stat = p_resp.status().as_u16();
                let err_text = if (200..300).contains(&p_stat) {
                    String::new()
                } else {
                    p_resp.text().await.unwrap_or_default()
                };

                match evaluate_probe_response(p_stat, &err_text) {
                    ProbeStepOutcome::Success => {
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            m_cooldowns.remove(clean_model);
                            let mut p_cooldowns = health_state.provider_cooldowns.write().await;
                            p_cooldowns.remove("google");
                        }
                        log_event(
                            app,
                            "INFO",
                            "ROUTER",
                            &format!("Google AI Studio service verified healthy on model '{}'.", clean_model),
                        );
                        return ("200 OK".to_string(), false);
                    }
                    ProbeStepOutcome::PermissionDenied403 => {
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut p_cooldowns = health_state.provider_cooldowns.write().await;
                            p_cooldowns.insert("google".to_string(), std::time::Instant::now() + std::time::Duration::from_secs(600));
                        }
                        log_event(
                            app,
                            "WARN",
                            "ROUTER",
                            &format!("Google AI Studio API key denied permission (HTTP 403) on '{}'. Circuit breaker engaged.", clean_model),
                        );
                        return ("403".to_string(), true);
                    }
                    ProbeStepOutcome::RateLimited429 => {
                        saw_429 = true;
                        last_err_status = "429".to_string();
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            m_cooldowns.insert(clean_model.to_string(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                        }
                        log_event(
                            app,
                            "WARN",
                            "ROUTER",
                            &format!("Model '{}' returned 429 quota exhausted. Testing next candidate model to verify service health.", clean_model),
                        );
                    }
                    ProbeStepOutcome::ServiceUnavailable503 => {
                        saw_503 = true;
                        if !saw_429 {
                            last_err_status = "503".to_string();
                        }
                        if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                            let mut m_cooldowns = health_state.model_cooldowns.write().await;
                            m_cooldowns.insert(clean_model.to_string(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                        }
                        log_event(
                            app,
                            "WARN",
                            "ROUTER",
                            &format!("Model '{}' returned 503 service overloaded. Testing next candidate model.", clean_model),
                        );
                    }
                    ProbeStepOutcome::OtherError(code) => {
                        if code == "404" || err_text.contains("NOT_FOUND") || err_text.contains("no longer available") {
                            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                                let mut gated = health_state.gated_models.write().await;
                                gated.insert(clean_model.to_string());
                                gated.insert(format!("models/{}", clean_model));
                                gated.insert(candidate.to_string());
                                if clean_model.contains("gemini-2.5") {
                                    for v in &["gemini-2.5-pro", "gemini-2.5-flash", "gemini-2.5-flash-lite"] {
                                        gated.insert(v.to_string());
                                        gated.insert(format!("models/{}", v));
                                    }
                                }
                                log_event(
                                    app,
                                    "WARN",
                                    "ROUTER",
                                    &format!("Model '{}' permanently gated during health probe (HTTP 404). Testing next candidate.", clean_model),
                                );
                            }
                        } else if code == "500" || code == "502" || code == "504" {
                            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                                let mut m_cooldowns = health_state.model_cooldowns.write().await;
                                m_cooldowns.insert(clean_model.to_string(), std::time::Instant::now() + std::time::Duration::from_secs(60));
                            }
                        }
                        last_err_status = code;
                    }
                }
            }
            Err(e) => {
                last_err_status = if e.is_timeout() { "timeout".to_string() } else { "offline".to_string() };
            }
        }
    }

    let final_status = if saw_429 {
        "429".to_string()
    } else if saw_503 {
        "503".to_string()
    } else {
        last_err_status
    };

    (final_status, false)
}

pub fn parse_openrouter_models(json: &serde_json::Value, gated_set: &HashSet<String>) -> Vec<RankedModel> {
    let mut ranked = Vec::new();
    if let Some(models) = json.get("data").and_then(|m| m.as_array()) {
        for m in models {
            if let Some(id) = m.get("id").and_then(|i| i.as_str()) {
                // Filter out openrouter:free / openrouter/free router model alias
                if is_openrouter_free_alias(id) {
                    continue;
                }

                // Filter out models permanently gated by agentic harness requirement
                if gated_set.contains(id) {
                    continue;
                }

                let mut is_free = false;
                
                // Check if model explicitly ends in :free
                if id.ends_with(":free") {
                    is_free = true;
                } else if let Some(pricing) = m.get("pricing") {
                    // Or check if pricing explicitly states 0
                    let prompt = pricing.get("prompt").and_then(|p| p.as_str()).unwrap_or("1");
                    let completion = pricing.get("completion").and_then(|c| c.as_str()).unwrap_or("1");
                    if prompt == "0" && (completion == "0" || completion == "0.0") {
                        is_free = true;
                    }
                }

                if is_free {
                    let mut supports_tools = false;
                    if let Some(params) = m.get("supported_parameters").and_then(|p| p.as_array()) {
                        for p in params {
                            if let Some(ps) = p.as_str() {
                                if ps == "tools" || ps == "tool_choice" {
                                    supports_tools = true;
                                }
                            }
                        }
                    }
                    
                    if supports_tools {
                        let ctx = m.get("context_length").and_then(|c| c.as_u64()).unwrap_or(0);
                        if ctx >= MIN_CONTEXT_WINDOW {
                            let inference_id = id.to_string();
                            let lookup_id = id.trim_end_matches(":free");
                            let is_heavy_550b = inference_id.contains("550b") || inference_id.contains("nemotron-3-ultra-550b");
                            let raw_score = crate::model_db::MODEL_REGISTRY.get_score(lookup_id);
                            let priority = if is_heavy_550b {
                                (raw_score - 15.0).max(1.0)
                            } else {
                                raw_score
                            };
                            ranked.push(RankedModel {
                                model: CloudModel {
                                    model: inference_id,
                                    provider: "openrouter".to_string(),
                                    iq: raw_score,
                                    context_length: Some(ctx),
                                },
                                priority,
                            });
                        }
                    }
                }
            }
        }
    }
    ranked
}

/// Priority tier offset ensuring paid fallback candidates always rank strictly
/// below all free models (free cloud: >= 0.0; local Ollama: -10.0 + iq/1000.0)
/// while preserving descending intelligence ordering among paid candidates.
pub const PAID_FALLBACK_PRIORITY_OFFSET: f32 = -1000.0;

pub fn paid_fallback_priority(score: f32) -> f32 {
    let sanitized = if score.is_finite() {
        score.clamp(0.0, 900.0)
    } else {
        0.0
    };
    PAID_FALLBACK_PRIORITY_OFFSET + sanitized
}

pub fn build_static_paid_fallback_candidates(existing_models: &HashSet<String>) -> Vec<RankedModel> {
    let fallback_paid = [
        ("google/gemini-2.0-flash", 1_048_576),
        ("anthropic/claude-3.5-haiku", 200_000),
        ("openai/gpt-4o-mini", 128_000),
    ];
    let mut candidates = Vec::new();
    for (paid_id, paid_ctx) in fallback_paid {
        if !existing_models.contains(paid_id) {
            let score = crate::model_db::MODEL_REGISTRY.get_score(paid_id);
            candidates.push(RankedModel {
                model: CloudModel {
                    model: paid_id.to_string(),
                    provider: "openrouter".to_string(),
                    iq: score,
                    context_length: Some(paid_ctx),
                },
                priority: paid_fallback_priority(score),
            });
        }
    }
    candidates
}

pub fn extract_paid_fallback_candidates(
    json: &serde_json::Value,
    gated_set: &HashSet<String>,
    existing_models: &HashSet<String>,
) -> Vec<RankedModel> {
    let mut candidates = Vec::new();
    if let Some(models) = json.get("data").and_then(|m| m.as_array()) {
        for m in models {
            if let Some(id) = m.get("id").and_then(|i| i.as_str()) {
                if is_openrouter_free_alias(id) || gated_set.contains(id) || existing_models.contains(id) {
                    continue;
                }

                // Check pricing
                let is_explicit_free = id.ends_with(":free");
                let pricing = m.get("pricing");
                let prompt_str = pricing.and_then(|p| p.get("prompt")).and_then(|p| p.as_str()).unwrap_or("1");
                let prompt_cost: f64 = prompt_str.parse().unwrap_or(1.0);

                // If prompt is free, skip (already handled by free chain)
                if is_explicit_free || prompt_cost == 0.0 {
                    continue;
                }

                // Strict price ceiling: prompt cost <= $1.00 per 1M tokens ($0.000001 per token)
                let prompt_per_million = prompt_cost * 1_000_000.0;
                if prompt_per_million > 1.0 {
                    continue;
                }

                // Context window >= 128k
                let ctx = m.get("context_length").and_then(|c| c.as_u64()).unwrap_or(0);
                if ctx < MIN_CONTEXT_WINDOW {
                    continue;
                }

                // Must support tool calling
                let mut supports_tools = false;
                if let Some(params) = m.get("supported_parameters").and_then(|p| p.as_array()) {
                    for p in params {
                        if let Some(ps) = p.as_str() {
                            if ps == "tools" || ps == "tool_choice" {
                                supports_tools = true;
                                break;
                            }
                        }
                    }
                }
                if !supports_tools {
                    continue;
                }

                let score = crate::model_db::MODEL_REGISTRY.get_score(id);
                if score > 0.0 {
                    candidates.push(RankedModel {
                        model: CloudModel {
                            model: id.to_string(),
                            provider: "openrouter".to_string(),
                            iq: score,
                            context_length: Some(ctx),
                        },
                        priority: paid_fallback_priority(score),
                    });
                }
            }
        }
    }

    // Rank candidates by intelligence score descending
    candidates.sort_by(|a, b| b.priority.total_cmp(&a.priority));
    candidates.truncate(5);
    candidates
}

pub fn parse_ollama_models(json: &serde_json::Value) -> Vec<RankedModel> {
    let mut ranked = Vec::new();
    if let Some(models) = json.get("models").and_then(|m| m.as_array()) {
        if models.is_empty() {
            return ranked;
        }

        let raw_names: Vec<String> = models
            .iter()
            .filter_map(|m| m.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
            .collect();

        let has_base_models = raw_names.iter().any(|n| !n.starts_with("frugallm-active"));
        let target_names: Vec<String> = if has_base_models {
            raw_names.into_iter().filter(|n| !n.starts_with("frugallm-active")).collect()
        } else {
            // Only frugallm-active exists; inspect details.parent_model or fallback to gemma4:e2b
            let parent = models.iter().find_map(|m| {
                let n = m.get("name").and_then(|n| n.as_str()).unwrap_or("");
                if n.starts_with("frugallm-active") {
                    m.get("details")
                        .and_then(|d| d.get("parent_model"))
                        .and_then(|p| p.as_str())
                        .filter(|p| !p.is_empty())
                        .map(|s| s.to_string())
                } else {
                    None
                }
            });
            vec![parent.unwrap_or_else(|| "gemma4:e2b".to_string())]
        };

        let mut seen = std::collections::HashSet::new();
        for name in target_names {
            if !seen.insert(name.clone()) {
                continue;
            }
            let iq = crate::model_db::MODEL_REGISTRY.get_score(&name);
            // Ollama models default below cloud models (-10.0 baseline) unless pinned
            let priority = -10.0 + (iq / 1000.0);
            ranked.push(RankedModel {
                model: CloudModel {
                    model: name,
                    provider: "ollama".to_string(),
                    iq,
                    context_length: Some(131_072),
                },
                priority,
            });
        }
    }
    ranked
}

static LAST_BENCHMARK_REFRESH_SECS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const BENCHMARK_REFRESH_TTL_SECS: u64 = 6 * 60 * 60; // 6 hours

async fn maybe_refresh_model_benchmarks(client: &reqwest::Client) {
    let key = match crate::get_credential("openrouter") {
        Ok(k) if !k.trim().is_empty() => k,
        _ => return,
    };

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last_secs = LAST_BENCHMARK_REFRESH_SECS.load(std::sync::atomic::Ordering::Acquire);
    if last_secs > 0 && now_secs.saturating_sub(last_secs) < BENCHMARK_REFRESH_TTL_SECS {
        return;
    }

    if let Ok(resp) = client
        .get("https://openrouter.ai/api/v1/benchmarks?task_type=intelligence")
        .header("Authorization", format!("Bearer {}", key))
        .header("HTTP-Referer", "https://github.com/chorned/frugaLLM")
        .header("X-Title", "FrugaLLM")
        .timeout(std::time::Duration::from_secs(3))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                let parsed = crate::model_db::parse_openrouter_benchmarks_json(&json);
                if !parsed.is_empty() {
                    crate::model_db::MODEL_REGISTRY.update_scores(parsed);
                    LAST_BENCHMARK_REFRESH_SECS.store(now_secs, std::sync::atomic::Ordering::Release);
                }
            }
        }
    }
}

pub async fn fetch_live_routing_chain(app: &tauri::AppHandle) -> Vec<CloudModel> {
    let (enable_paid_fallback, overrides) = {
        let state = app.state::<FrugalConfigState>();
        let config = state.config.lock().await;
        (config.enable_paid_fallback, config.manual_model_overrides.clone())
    };

    let gated_set: HashSet<String> = if let Some(health_state) = app.try_state::<ProviderHealthState>() {
        let guard = health_state.gated_models.read().await;
        guard.clone()
    } else {
        HashSet::new()
    };
    
    let mut ranked_chain: Vec<RankedModel> = Vec::new();
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build() {
            Ok(c) => c,
            Err(_) => return Vec::new(),
        };

    // Opportunistically refresh live intelligence benchmarks so newly released models score accurately
    maybe_refresh_model_benchmarks(&client).await;

    // 1. Fetch from Ollama
    if let Ok(resp) = client.get("http://127.0.0.1:11434/api/tags").send().await {
        if let Ok(json) = resp.json::<serde_json::Value>().await {
            ranked_chain.extend(parse_ollama_models(&json));
        }
    }

    // 2. Fetch from Google AI Studio
    if let Ok(key) = crate::get_credential("google") {
        if !key.trim().is_empty() {
            let url = format!("https://generativelanguage.googleapis.com/v1beta/models?key={}", key);
            match client.get(&url).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let models_json = resp.json::<serde_json::Value>().await.ok();
                        let mut google_models = Vec::new();
                        if let Some(ref json) = models_json {
                            google_models = parse_google_models(json);
                        }

                        // Collect candidate names to probe (strictly generateContent verified)
                        let mut candidate_names: Vec<String> = google_models.iter().map(|m| m.model.model.clone()).collect();
                        if candidate_names.is_empty() {
                            if let Some(ref json) = models_json {
                                candidate_names = extract_valid_google_models(json);
                            }
                        }
                        if candidate_names.is_empty() {
                            candidate_names = vec![
                                "gemini-3.8-flash".to_string(),
                                "gemini-3.1-pro-preview".to_string(),
                                "gemini-3.5-flash".to_string(),
                            ];
                        }

                        let (gen_status, is_403) = probe_google_service_health(&client, &key, &candidate_names, app).await;
                        update_provider_status(app, "google", &gen_status).await;

                        if !is_403 {
                            let updated_gated = if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                                health_state.gated_models.read().await.clone()
                            } else {
                                gated_set.clone()
                            };
                            let active_google_models: Vec<RankedModel> = google_models
                                .into_iter()
                                .filter(|m| {
                                    let clean = m.model.model.strip_prefix("models/").unwrap_or(&m.model.model);
                                    !updated_gated.contains(&m.model.model) && !updated_gated.contains(clean)
                                })
                                .collect();
                            ranked_chain.extend(active_google_models);
                        } else {
                            log_event(
                                app,
                                "WARN",
                                "ROUTER",
                                "Google AI Studio API key denied permission (HTTP 403). Models not loaded.",
                            );
                        }
                    } else {
                        let status_code_str = if status.as_u16() == 403 {
                            "403"
                        } else if status.as_u16() == 429 {
                            "429"
                        } else {
                            status.as_str()
                        };
                        update_provider_status(app, "google", status_code_str).await;
                        log_event(
                            app,
                            "WARN",
                            "ROUTER",
                            &format!("Failed to fetch Google models (HTTP {}).", status),
                        );
                    }
                }
                Err(e) => {
                    let err_status = if e.is_timeout() { "timeout" } else { "offline" };
                    update_provider_status(app, "google", err_status).await;
                }
            }
        }
    }

    // 3. Fetch from OpenRouter
    if let Ok(key) = crate::get_credential("openrouter") {
        if !key.trim().is_empty() {
            let mut openrouter_has_credits = false;
            
            // First probe OpenRouter auth with a lightweight GET /auth/key
            let auth_ok = match client.get("https://openrouter.ai/api/v1/auth/key")
                .header("Authorization", format!("Bearer {}", key))
                .header("HTTP-Referer", "https://github.com/chorned/frugaLLM")
                .header("X-Title", "FrugaLLM")
                .send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        true
                    } else {
                        let status_code_str = if status.as_u16() == 401 || status.as_u16() == 403 {
                            "403"
                        } else if status.as_u16() == 429 {
                            "429"
                        } else {
                            status.as_str()
                        };
                        update_provider_status(app, "openrouter", status_code_str).await;
                        false
                    }
                }
                Err(e) => {
                    let err_status = if e.is_timeout() { "timeout" } else { "offline" };
                    update_provider_status(app, "openrouter", err_status).await;
                    false
                }
            };

            if auth_ok {
                let mut or_models_json: Option<serde_json::Value> = None;
                match client.get("https://openrouter.ai/api/v1/models")
                    .header("Authorization", format!("Bearer {}", key))
                    .header("HTTP-Referer", "https://github.com/chorned/frugaLLM")
                    .header("X-Title", "FrugaLLM")
                    .send().await {
                    Ok(resp) => {
                        let status = resp.status();
                        if status.is_success() {
                            update_provider_status(app, "openrouter", "200 OK").await;
                            if let Ok(json) = resp.json::<serde_json::Value>().await {
                                let or_models = parse_openrouter_models(&json, &gated_set);
                                ranked_chain.extend(or_models);
                                or_models_json = Some(json);
                            }
                        } else {
                            let status_code_str = if status.as_u16() == 401 || status.as_u16() == 403 {
                                "403"
                            } else if status.as_u16() == 429 {
                                "429"
                            } else {
                                status.as_str()
                            };
                            update_provider_status(app, "openrouter", status_code_str).await;
                            log_event(
                                app,
                                "WARN",
                                "ROUTER",
                                &format!("Failed to fetch OpenRouter models (HTTP {}).", status),
                            );
                        }
                    }
                    Err(e) => {
                        let err_status = if e.is_timeout() { "timeout" } else { "offline" };
                        update_provider_status(app, "openrouter", err_status).await;
                    }
                }

                // Check OpenRouter credits if paid fallback is enabled
                if enable_paid_fallback {
                    if let Ok(resp) = client.get("https://openrouter.ai/api/v1/credits")
                        .header("Authorization", format!("Bearer {}", key))
                        .header("HTTP-Referer", "https://github.com/chorned/frugaLLM")
                        .header("X-Title", "FrugaLLM")
                        .send().await {
                        if resp.status().is_success() {
                            if let Ok(json) = resp.json::<serde_json::Value>().await {
                                if let Some(data) = json.get("data") {
                                    let total_credits = data.get("total_credits").and_then(|c| c.as_f64()).unwrap_or(0.0);
                                    let total_usage = data.get("total_usage").and_then(|u| u.as_f64()).unwrap_or(0.0);
                                    if total_credits > total_usage {
                                        openrouter_has_credits = true;
                                    }
                                }
                            }
                        }
                    }

                    if openrouter_has_credits {
                        let existing: HashSet<String> = ranked_chain.iter().map(|rm| rm.model.model.clone()).collect();
                        let mut paid_candidates = Vec::new();
                        if let Some(ref json) = or_models_json {
                            paid_candidates = extract_paid_fallback_candidates(json, &gated_set, &existing);
                        }
                        if paid_candidates.is_empty() {
                            ranked_chain.extend(build_static_paid_fallback_candidates(&existing));
                        } else {
                            ranked_chain.extend(paid_candidates);
                        }
                    }
                }
            }
        }
    }

    sort_and_apply_overrides(ranked_chain, &overrides)
}

pub fn sort_and_apply_overrides(
    mut ranked_chain: Vec<RankedModel>,
    overrides: &[String],
) -> Vec<CloudModel> {
    // 4. Sort and apply overrides using exact index mapping
    ranked_chain.sort_by(|a, b| b.priority.total_cmp(&a.priority));

    let mut final_chain = Vec::new();
    
    for override_id in overrides.iter() {
        if override_id.is_empty() {
            // Unpinned slot: pop the highest priority model that isn't explicitly pinned elsewhere
            let mut found_idx = None;
            for (i, rm) in ranked_chain.iter().enumerate() {
                if !overrides.contains(&rm.model.model) {
                    found_idx = Some(i);
                    break;
                }
            }
            if let Some(idx) = found_idx {
                final_chain.push(ranked_chain.remove(idx).model);
            }
        } else {
            // Pinned slot
            if let Some(idx) = ranked_chain.iter().position(|rm| rm.model.model == *override_id) {
                final_chain.push(ranked_chain.remove(idx).model);
            }
        }
    }
    
    // Add all remaining unpinned dynamic models
    for rm in ranked_chain {
        if !overrides.contains(&rm.model.model) {
            final_chain.push(rm.model);
        }
    }

    final_chain.truncate(150);
    final_chain
}

pub async fn check_and_retry_providers(app: &tauri::AppHandle, client: &reqwest::Client) {
    // 1. Google AI Studio
    if let Ok(key) = crate::get_credential("google") {
        if !key.trim().is_empty() {
            let is_currently_error = {
                if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                    let statuses = health_state.live_statuses.read().await;
                    statuses.get("google").map(|s| s != "200 OK").unwrap_or(false)
                } else { false }
            };

            let url = format!("https://generativelanguage.googleapis.com/v1beta/models?key={}", key);
            match client.get(&url).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        // If provider was in an error state, probe generateContent before clearing error
                        let gen_ok = if is_currently_error {
                            let models_json = resp.json::<serde_json::Value>().await.ok();
                            let candidate_names = if let Some(ref json) = models_json {
                                let valid = extract_valid_google_models(json);
                                if !valid.is_empty() {
                                    valid
                                } else {
                                    vec!["gemini-3.8-flash".to_string(), "gemini-3.1-pro-preview".to_string(), "gemini-3.5-flash".to_string()]
                                }
                            } else {
                                vec!["gemini-3.8-flash".to_string(), "gemini-3.1-pro-preview".to_string(), "gemini-3.5-flash".to_string()]
                            };

                            let (gen_status, is_403) = probe_google_service_health(client, &key, &candidate_names, app).await;
                            if is_403 || gen_status != "200 OK" {
                                update_provider_status(app, "google", &gen_status).await;
                                false
                            } else {
                                true
                            }
                        } else {
                            true
                        };

                        if gen_ok {
                            let was_error = {
                                if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                                    let mut p_cooldowns = health_state.provider_cooldowns.write().await;
                                    p_cooldowns.remove("google");
                                    let statuses = health_state.live_statuses.read().await;
                                    statuses.get("google").map(|s| s != "200 OK").unwrap_or(false)
                                } else { false }
                            };
                            update_provider_status(app, "google", "200 OK").await;
                            let is_chain_empty = if let Some(roster) = app.try_state::<DynamicRosterState>() {
                                roster.fallback_chain.read().await.is_empty()
                            } else {
                                false
                            };

                            if was_error || is_chain_empty {
                                if let Some(roster) = app.try_state::<DynamicRosterState>() {
                                    let new_chain = fetch_live_routing_chain(app).await;
                                    let mut guard = roster.fallback_chain.write().await;
                                    *guard = new_chain;
                                }
                            }
                        }
                    } else {
                        let code = if status.as_u16() == 403 {
                            "403"
                        } else if status.as_u16() == 429 {
                            "429"
                        } else {
                            status.as_str()
                        };
                        update_provider_status(app, "google", code).await;
                    }
                }
                Err(e) => {
                    let err_status = if e.is_timeout() { "timeout" } else { "offline" };
                    update_provider_status(app, "google", err_status).await;
                }
            }
        }
    }

    // 2. OpenRouter
    if let Ok(key) = crate::get_credential("openrouter") {
        if !key.trim().is_empty() {
            match client.get("https://openrouter.ai/api/v1/auth/key")
                .header("Authorization", format!("Bearer {}", key))
                .header("HTTP-Referer", "https://github.com/chorned/frugaLLM")
                .header("X-Title", "FrugaLLM")
                .send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let was_error = {
                            if let Some(health_state) = app.try_state::<ProviderHealthState>() {
                                let mut p_cooldowns = health_state.provider_cooldowns.write().await;
                                p_cooldowns.remove("openrouter");
                                let statuses = health_state.live_statuses.read().await;
                                statuses.get("openrouter").map(|s| s != "200 OK").unwrap_or(false)
                            } else { false }
                        };
                        update_provider_status(app, "openrouter", "200 OK").await;
                        let is_chain_empty = if let Some(roster) = app.try_state::<DynamicRosterState>() {
                            roster.fallback_chain.read().await.is_empty()
                        } else {
                            false
                        };

                        if was_error || is_chain_empty {
                            if let Some(roster) = app.try_state::<DynamicRosterState>() {
                                let new_chain = fetch_live_routing_chain(app).await;
                                let mut guard = roster.fallback_chain.write().await;
                                *guard = new_chain;
                            }
                        }
                    } else {
                        let code = if status.as_u16() == 401 || status.as_u16() == 403 {
                            "403"
                        } else if status.as_u16() == 429 {
                            "429"
                        } else {
                            status.as_str()
                        };
                        update_provider_status(app, "openrouter", code).await;
                    }
                }
                Err(e) => {
                    let err_status = if e.is_timeout() { "timeout" } else { "offline" };
                    update_provider_status(app, "openrouter", err_status).await;
                }
            }
        }
    }
}

pub const PROVIDER_HEALTH_DEGRADED_INTERVAL_SECS: u64 = 30;
pub const PROVIDER_HEALTH_HEALTHY_INTERVAL_SECS: u64 = 300;

pub fn compute_provider_health_interval_secs(
    has_degraded_provider: bool,
    has_active_cooldown: bool,
    is_chain_empty: bool,
) -> u64 {
    if has_degraded_provider || has_active_cooldown || is_chain_empty {
        PROVIDER_HEALTH_DEGRADED_INTERVAL_SECS
    } else {
        PROVIDER_HEALTH_HEALTHY_INTERVAL_SECS
    }
}

async fn next_provider_poll_duration(app: &tauri::AppHandle) -> tokio::time::Duration {
    let (has_degraded, has_cooldown) = if let Some(health_state) = app.try_state::<ProviderHealthState>() {
        let now = std::time::Instant::now();
        let statuses = health_state.live_statuses.read().await;
        let degraded = statuses.values().any(|s| s != "200 OK");
        let cooldowns = health_state.provider_cooldowns.read().await;
        let active_cd = cooldowns.values().any(|&exp| exp > now);
        (degraded, active_cd)
    } else {
        (false, false)
    };

    let has_any_cloud_key = crate::get_credential("google")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false)
        || crate::get_credential("openrouter")
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false);

    let is_chain_empty = if has_any_cloud_key {
        if let Some(roster) = app.try_state::<DynamicRosterState>() {
            roster.fallback_chain.read().await.is_empty()
        } else {
            false
        }
    } else {
        false
    };

    let secs = compute_provider_health_interval_secs(has_degraded, has_cooldown, is_chain_empty);
    tokio::time::Duration::from_secs(secs)
}

pub fn start_provider_health_loop(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let client = match reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build() {
                Ok(c) => c,
                Err(_) => return,
            };

        let mut first_tick = true;
        loop {
            let wait = if first_tick {
                first_tick = false;
                tokio::time::Duration::from_secs(PROVIDER_HEALTH_DEGRADED_INTERVAL_SECS)
            } else {
                next_provider_poll_duration(&app).await
            };
            tokio::time::sleep(wait).await;
            check_and_retry_providers(&app, &client).await;
        }
    });
}

lazy_static::lazy_static! {
    pub static ref TAURI_EVENT_CHANNEL: tokio::sync::broadcast::Sender<(String, String)> = {
        let (tx, _rx) = tokio::sync::broadcast::channel(2048);
        tx
    };
}

pub fn broadcast_tauri_event(event_name: &str, payload_json: &str) {
    let _ = TAURI_EVENT_CHANNEL.send((event_name.to_string(), payload_json.to_string()));
}

#[derive(serde::Deserialize)]
pub struct IpcBridgeRequest {
    pub cmd: String,
    #[serde(default)]
    pub args: Option<serde_json::Value>,
}

async fn ipc_options() -> axum::response::Response {
    axum::response::Response::builder()
        .status(200)
        .header("access-control-allow-origin", "*")
        .header("access-control-allow-methods", "GET, POST, OPTIONS")
        .header("access-control-allow-headers", "*")
        .body(axum::body::Body::empty())
        .unwrap()
}

async fn handle_ipc_bridge(
    axum::extract::State(app): axum::extract::State<Arc<tauri::AppHandle>>,
    axum::Json(req): axum::Json<IpcBridgeRequest>,
) -> axum::response::Response {
    let result = dispatch_ipc_command(&app, &req.cmd, req.args).await;
    let (status, body_val) = match result {
        Ok(v) => (200, v),
        Err(e) => (500, serde_json::json!({ "error": e })),
    };
    axum::response::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("access-control-allow-origin", "*")
        .header("access-control-allow-methods", "GET, POST, OPTIONS")
        .header("access-control-allow-headers", "*")
        .body(axum::body::Body::from(serde_json::to_string(&body_val).unwrap_or_default()))
        .unwrap()
}

async fn handle_tauri_events() -> axum::response::Response {
    let rx = TAURI_EVENT_CHANNEL.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        match rx.recv().await {
            Ok((event, payload)) => {
                let payload_val = serde_json::from_str::<serde_json::Value>(&payload)
                    .unwrap_or(serde_json::Value::String(payload));
                let data = serde_json::json!({ "event": event, "payload": payload_val }).to_string();
                let sse_event = axum::response::sse::Event::default().event("tauri_event").data(data);
                Some((Ok::<_, std::convert::Infallible>(sse_event), rx))
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                let sse_event = axum::response::sse::Event::default().event("ping").data("{}");
                Some((Ok(sse_event), rx))
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => None,
        }
    });
    let sse = axum::response::sse::Sse::new(stream).keep_alive(axum::response::sse::KeepAlive::default());
    let mut response = axum::response::IntoResponse::into_response(sse);
    let headers = response.headers_mut();
    headers.insert("access-control-allow-origin", axum::http::HeaderValue::from_static("*"));
    response
}

fn dispatch_ipc_command(
    app: &tauri::AppHandle,
    cmd: &str,
    args: Option<serde_json::Value>,
) -> futures_util::future::BoxFuture<'static, Result<serde_json::Value, String>> {
    let app = app.clone();
    let cmd = cmd.to_string();
    Box::pin(async move {
    match cmd.as_str() {
        "get_frugallm_config" => {
            let state = app.state::<FrugalConfigState>();
            let cfg = get_frugallm_config(state).await?;
            serde_json::to_value(cfg).map_err(|e| e.to_string())
        }
        "set_frugallm_config" => {
            let state = app.state::<FrugalConfigState>();
            let new_config: FrugalConfig = if let Some(a) = &args {
                if let Some(nc) = a.get("newConfig").or_else(|| a.get("new_config")) {
                    serde_json::from_value(nc.clone()).map_err(|e| format!("Invalid newConfig payload: {}", e))?
                } else {
                    serde_json::from_value(a.clone()).map_err(|e| format!("Invalid config payload: {}", e))?
                }
            } else {
                FrugalConfig::default()
            };
            Box::pin(set_frugallm_config(app.clone(), state, new_config)).await?;
            Ok(serde_json::json!(null))
        }
        "get_frugallm_server_status" => {
            let state = app.state::<FrugalConfigState>();
            let status = get_frugallm_server_status(state).await?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "retry_frugallm_server" => {
            let state = app.state::<FrugalConfigState>();
            let status = retry_frugallm_server(app.clone(), state).await?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "check_hermes_status" => {
            let s = check_hermes_status(app.clone()).await;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        "check_opencode_status" => {
            let s = check_opencode_status(app.clone()).await;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        "check_ollama_status" => {
            let s = check_ollama_status(app.clone()).await;
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        "install_ollama" => {
            install_ollama(app.clone()).await?;
            Ok(serde_json::json!(null))
        }
        "install_opencode" => {
            install_opencode(app.clone()).await?;
            Ok(serde_json::json!(null))
        }
        "install_hermes" => {
            install_hermes(app.clone()).await?;
            Ok(serde_json::json!(null))
        }
        "uninstall_ollama" => {
            uninstall_ollama(app.clone()).await?;
            Ok(serde_json::json!(null))
        }
        "uninstall_opencode" => {
            uninstall_opencode(app.clone()).await?;
            Ok(serde_json::json!(null))
        }
        "uninstall_hermes" => {
            uninstall_hermes(app.clone()).await?;
            Ok(serde_json::json!(null))
        }
        "check_tool_gateway_status" => {
            let active = check_tool_gateway_status(app.clone()).await;
            Ok(serde_json::json!(active))
        }
        "set_tool_gateway_installed" => {
            let installed = args.as_ref().and_then(|a| a.get("installed").and_then(|v| v.as_bool())).unwrap_or(false);
            set_tool_gateway_installed(app.clone(), installed)?;
            Ok(serde_json::json!(null))
        }
        "set_global_cli_commands" => {
            let enabled = args.as_ref().and_then(|a| a.get("enabled").and_then(|v| v.as_bool())).unwrap_or(false);
            crate::commands::config::set_global_cli_commands(app.clone(), enabled)?;
            Ok(serde_json::json!(null))
        }
        "get_global_cli_commands_status" => {
            let status = crate::commands::config::get_global_cli_commands_status(app.clone())?;
            Ok(serde_json::json!(status))
        }
        "start_hermes_service" => {
            let service = args.as_ref().and_then(|a| a.get("service").and_then(|v| v.as_str())).unwrap_or("").to_string();
            let pid = start_hermes_service(
                app.clone(),
                app.state::<Arc<crate::proxy::ChildProcessManager>>(),
                app.state::<FrugalConfigState>(),
                service,
            ).await?;
            Ok(serde_json::json!(pid))
        }
        "stop_hermes_service" => {
            let service = args.as_ref().and_then(|a| a.get("service").and_then(|v| v.as_str())).unwrap_or("").to_string();
            stop_hermes_service(
                app.state::<Arc<crate::proxy::ChildProcessManager>>(),
                service,
            )?;
            Ok(serde_json::json!(null))
        }
        "is_wipe_mode" => {
            Ok(serde_json::json!(is_wipe_mode()))
        }
        "get_ollama_chat_model" => {
            let m = get_ollama_chat_model().await;
            Ok(serde_json::json!(m))
        }
        "get_hermes_version" => {
            let v = get_hermes_version(app.clone()).await;
            Ok(serde_json::json!(v))
        }
        "get_opencode_version" => {
            let v = get_opencode_version(app.clone()).await;
            Ok(serde_json::json!(v))
        }
        "detect_vram" => {
            let v = system::detect_vram().await?;
            Ok(serde_json::json!(v))
        }
        "detect_hardware_profile" => {
            let p = system::detect_hardware_profile().await?;
            serde_json::to_value(p).map_err(|e| e.to_string())
        }
        "get_active_services" => {
            let s = get_active_services(app.state::<Arc<crate::proxy::ChildProcessManager>>());
            serde_json::to_value(s).map_err(|e| e.to_string())
        }
        "has_active_services" => {
            let has = has_active_services(app.state::<Arc<crate::proxy::ChildProcessManager>>());
            Ok(serde_json::json!(has))
        }
        "confirm_exit_app" => {
            let _ = confirm_exit_app(
                app.clone(),
                app.state::<Arc<crate::proxy::ChildProcessManager>>(),
                app.state::<FrugalConfigState>(),
                app.state::<Arc<std::sync::atomic::AtomicBool>>(),
            );
            Ok(serde_json::json!(null))
        }
        "set_credential" => {
            let service = args.as_ref().and_then(|a| a.get("service").and_then(|v| v.as_str())).unwrap_or("");
            let secret = args.as_ref().and_then(|a| a.get("secret").and_then(|v| v.as_str())).unwrap_or("");
            crate::db::set_credential(app.clone(), service, secret)?;
            Ok(serde_json::json!(null))
        }
        "get_credential" => {
            let service = args.as_ref().and_then(|a| a.get("service").and_then(|v| v.as_str())).unwrap_or("");
            match crate::db::get_credential(service) {
                Ok(secret) => Ok(serde_json::json!(secret)),
                Err(_) => Ok(serde_json::json!(null)),
            }
        }
        "delete_credential" => {
            let service = args.as_ref().and_then(|a| a.get("service").and_then(|v| v.as_str())).unwrap_or("");
            crate::db::delete_credential(service)?;
            Ok(serde_json::json!(null))
        }
        "wipe_credentials" => {
            crate::db::wipe_credentials()?;
            Ok(serde_json::json!(null))
        }
        "refresh_routing_chain" => {
            let r = refresh_routing_chain(app.state::<DynamicRosterState>(), app.clone()).await?;
            serde_json::to_value(r).map_err(|e| e.to_string())
        }
        "get_routing_chain" => {
            let r = get_routing_chain(app.state::<DynamicRosterState>()).await?;
            serde_json::to_value(r).map_err(|e| e.to_string())
        }
        "set_routing_chain" => {
            let chain = args.and_then(|a| a.get("chain").cloned()).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
            set_routing_chain(app.state::<DynamicRosterState>(), chain).await?;
            Ok(serde_json::json!(null))
        }
        "set_model_override" => {
            let overrides = args.and_then(|a| a.get("overrides").cloned()).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
            set_model_override(app.clone(), app.state::<FrugalConfigState>(), overrides).await?;
            Ok(serde_json::json!(null))
        }
        "spawn_pty" => {
            let session_id = args.as_ref().and_then(|a| a.get("sessionId").or_else(|| a.get("session_id")).and_then(|v| v.as_str())).unwrap_or("").to_string();
            let command = args.as_ref().and_then(|a| a.get("command").and_then(|v| v.as_str())).map(String::from);
            let pty_args = args.as_ref().and_then(|a| a.get("args").and_then(|v| serde_json::from_value(v.clone()).ok()));
            let cols = args.as_ref().and_then(|a| a.get("cols").and_then(|v| v.as_u64())).map(|v| v as u16);
            let rows = args.as_ref().and_then(|a| a.get("rows").and_then(|v| v.as_u64())).map(|v| v as u16);
            spawn_pty(app.clone(), app.state::<PtyState>(), app.state::<Arc<crate::proxy::ChildProcessManager>>(), session_id, command, pty_args, cols, rows)?;
            Ok(serde_json::json!(null))
        }
        "kill_pty" => {
            let session_id = args.as_ref().and_then(|a| a.get("sessionId").or_else(|| a.get("session_id")).and_then(|v| v.as_str())).unwrap_or("");
            kill_pty(app.state::<PtyState>(), app.state::<Arc<crate::proxy::ChildProcessManager>>(), session_id.to_string())?;
            Ok(serde_json::json!(null))
        }
        "write_pty" => {
            let session_id = args.as_ref().and_then(|a| a.get("sessionId").or_else(|| a.get("session_id")).and_then(|v| v.as_str())).unwrap_or("");
            let data = args.as_ref().and_then(|a| a.get("data").and_then(|v| v.as_str())).unwrap_or("");
            write_pty(app.state::<PtyState>(), session_id.to_string(), data.to_string())?;
            Ok(serde_json::json!(null))
        }
        "resize_pty" => {
            let session_id = args.as_ref().and_then(|a| a.get("sessionId").or_else(|| a.get("session_id")).and_then(|v| v.as_str())).unwrap_or("").to_string();
            let cols = args.as_ref().and_then(|a| a.get("cols").and_then(|v| v.as_u64())).unwrap_or(80) as u16;
            let rows = args.as_ref().and_then(|a| a.get("rows").and_then(|v| v.as_u64())).unwrap_or(24) as u16;
            crate::commands::pty::resize_pty(app.state::<PtyState>(), session_id, rows, cols)?;
            Ok(serde_json::json!(null))
        }
        "deploy_local_model" => {
            let app_clone = app.clone();
            let model = args.as_ref().and_then(|a| a.get("model").and_then(|v| v.as_str())).map(String::from);
            tokio::spawn(async move {
                if let Err(e) = deploy_local_model(app_clone, model).await {
                    eprintln!("deploy_local_model background error: {}", e);
                }
            });
            Ok(serde_json::json!(null))
        }
        "delete_local_model" => {
            delete_local_model(app.clone()).await?;
            Ok(serde_json::json!(null))
        }
        "configure_hermes_defaults" => {
            configure_hermes_defaults(app.clone(), app.state::<FrugalConfigState>()).await?;
            Ok(serde_json::json!(null))
        }
        "configure_opencode_defaults" => {
            configure_opencode_defaults(app.clone(), app.state::<FrugalConfigState>()).await?;
            Ok(serde_json::json!(null))
        }
        "get_provider_statuses" => {
            let st = get_provider_statuses(app.state::<ProviderHealthState>()).await?;
            serde_json::to_value(st).map_err(|e| e.to_string())
        }
        "get_diagnostic_data" => {
            let diag = system::get_diagnostic_data(app.clone()).await?;
            serde_json::to_value(diag).map_err(|e| e.to_string())
        }
        "get_local_ips" => {
            let ips = system::get_local_ips();
            serde_json::to_value(ips).map_err(|e| e.to_string())
        }
        "get_model_tag_for_vram" => {
            let vram = args.as_ref().and_then(|a| a.get("detectedVramGb").or_else(|| a.get("vramGb")).and_then(|v| v.as_f64())).unwrap_or(8.0);
            Ok(serde_json::json!(get_model_tag_for_vram(vram)))
        }
        "launch_native_terminal" => {
            let command = args.as_ref().and_then(|a| a.get("command").and_then(|v| v.as_str())).unwrap_or("").to_string();
            let title = args.as_ref().and_then(|a| a.get("title").and_then(|v| v.as_str())).map(String::from);
            let cwd = args.as_ref().and_then(|a| a.get("cwd").and_then(|v| v.as_str())).map(String::from);
            let env_vars: Option<std::collections::HashMap<String, String>> = args.as_ref()
                .and_then(|a| a.get("envVars").or_else(|| a.get("env_vars")))
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            launch_native_terminal(title, cwd, env_vars, command).await?;
            Ok(serde_json::json!(null))
        }
        "launch_native_app_session" => {
            let app_name = args.as_ref().and_then(|a| a.get("appName").or_else(|| a.get("app_name")).and_then(|v| v.as_str())).unwrap_or("").to_string();
            let model = args.as_ref().and_then(|a| a.get("model").and_then(|v| v.as_str())).map(String::from);
            let workspace_override = args.as_ref().and_then(|a| a.get("workspaceOverride").or_else(|| a.get("workspace_override")).and_then(|v| v.as_str())).map(String::from);
            launch_native_app_session(app.clone(), app.state::<FrugalConfigState>(), app_name, model, workspace_override).await?;
            Ok(serde_json::json!(null))
        }
        "launch_companion_terminal" => {
            let companion = args.as_ref().and_then(|a| a.get("companion").and_then(|v| v.as_str())).unwrap_or("").to_string();
            launch_companion_terminal(app.clone(), app.state::<FrugalConfigState>(), companion).await?;
            Ok(serde_json::json!(null))
        }
        "edit_hermes_soul" => {
            edit_hermes_soul(app.clone())?;
            Ok(serde_json::json!(null))
        }
        "open_app_logs" => {
            open_app_logs(app.clone())?;
            Ok(serde_json::json!(null))
        }
        "greet" => {
            Ok(serde_json::json!("Hello from Rust!"))
        }
        _ => Err(format!("Unknown Tauri IPC command: {}", cmd)),
    }
    })
}

pub async fn start_frugallm_server(app: tauri::AppHandle) {
    let app_state = std::sync::Arc::new(app.clone());
    let router = Router::new()
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(chat_completions))
        .route("/__tauri_ipc__", post(handle_ipc_bridge).options(ipc_options))
        .route("/__tauri_events__", get(handle_tauri_events))
        .with_state(app_state);

    use tauri::Listener;
    let event_names = [
        "telemetry_update",
        "provider_status",
        "frugallm_server_status",
        "frugallm_port_error",
        "frugallm_config_updated",
        "pty_output",
        "pty_exit",
        "pull_progress",
        "download_progress",
        "installing_ollama",
        "model_download_progress",
        "model_provisioning_started",
        "model_deployment_complete",
        "frugallm_prevent_exit",
        "service_status_changed",
        "deep_wipe_complete",
        "proxy_activity",
        "models_updated",
        "request_exit_confirmation",
        "service_exit",
        "ollama_uninstalled",
        "opencode_uninstalled",
        "hermes_uninstalled",
        "daemon_error",
        "proxy_model_error",
    ];
    for &evt in &event_names {
        let name = evt.to_string();
        let _ = app.listen_any(evt, move |event: tauri::Event| {
            broadcast_tauri_event(&name, event.payload());
        });
    }

    let (port, bind_all) = {
        let state = app.state::<FrugalConfigState>();
        let config = state.config.lock().await;
        (config.port, config.bind_all_interfaces)
    };
    
    let ip = if bind_all { "0.0.0.0" } else { "127.0.0.1" };
    let addr = format!("{}:{}", ip, port);

    match TcpListener::bind(&addr).await {
        Ok(listener) => {
            let actual_port = match listener.local_addr() {
                Ok(local_addr) => {
                    println!("FrugalLLM core server listening on {}", local_addr);
                    if port == 0 {
                        let state = app.state::<FrugalConfigState>();
                        let mut config = state.config.lock().await;
                        config.port = local_addr.port();
                        if let Ok(path) = get_config_path(&app) {
                            if let Ok(json) = serde_json::to_string_pretty(&*config) {
                                let _ = std::fs::write(path, json);
                            }
                        }
                    }
                    local_addr.port()
                }
                Err(_) => port,
            };

            let running_status = ServerStatus::Running {
                port: actual_port,
                ip: ip.to_string(),
            };
            {
                let state = app.state::<FrugalConfigState>();
                let mut status = state.server_status.write().await;
                *status = running_status.clone();
            }
            let _ = app.emit("frugallm_server_status", running_status);

            let (api_key, tool_gateway_config) = {
                let state = app.state::<FrugalConfigState>();
                let config = state.config.lock().await;
                (
                    config.api_password.clone().unwrap_or_else(|| "frugallm".to_string()),
                    config.tool_enforcing_gateway,
                )
            };
            crate::commands::agents::sync_all_agent_configs(&app, actual_port, &api_key);

            let is_tool_gateway_active = tool_gateway_config && check_tool_gateway_status(app.clone()).await;
            log_event(
                &app,
                "INFO",
                "INIT",
                &format!(
                    "FrugaLLM core server listening on {}:{} | Tool Enforcing Gateway: {}",
                    ip,
                    actual_port,
                    if is_tool_gateway_active { "ACTIVE" } else { "DISABLED" }
                ),
            );

            let _ = axum::serve(listener, router).await;
        }
        Err(e) => {
            eprintln!("Failed to bind FrugalLLM server to {}: {}", addr, e);
            let conflict_msg = format!("Close the service currently using port [{}] and restart the app, or choose a different port.", port);
            let conflict_status = ServerStatus::PortConflict {
                port,
                ip: ip.to_string(),
                message: conflict_msg,
            };
            {
                let state = app.state::<FrugalConfigState>();
                let mut status = state.server_status.write().await;
                *status = conflict_status.clone();
            }
            let _ = app.emit("frugallm_port_error", port);
            let _ = app.emit("frugallm_server_status", conflict_status);

            // Resilient Control Plane: Serve IPC bridge and SSE on fallback listener
            // so control plane commands (e.g. port reconfiguration, retry, wipe) stay operational.
            let fallback_ports = if port != 61721 {
                vec![61721, 8081, 8080, 0]
            } else {
                vec![8081, 8080, 0]
            };
            for fb_port in fallback_ports {
                let fb_addr = format!("{}:{}", ip, fb_port);
                if let Ok(fallback_listener) = TcpListener::bind(&fb_addr).await {
                    if let Ok(local_addr) = fallback_listener.local_addr() {
                        eprintln!("Control plane active on fallback listener {} while port {} is conflicted", local_addr, port);
                    }
                    let _ = axum::serve(fallback_listener, router).await;
                    break;
                }
            }
        }
    }
}

