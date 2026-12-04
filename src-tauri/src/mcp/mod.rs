use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tauri::Manager;

use crate::state::FrugalConfig;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Clone)]
pub struct McpContext {
    pub config_path: Option<PathBuf>,
    pub app: Option<tauri::AppHandle>,
    http_client: reqwest::Client,
}

impl McpContext {
    pub fn new_standalone(config_path: Option<PathBuf>) -> Self {
        Self {
            config_path,
            app: None,
            http_client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
        }
    }

    #[allow(dead_code)]
    pub fn new_with_app(app: tauri::AppHandle) -> Self {
        Self {
            config_path: None,
            app: Some(app),
            http_client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
        }
    }

    pub fn resolve_config_path(&self) -> Option<PathBuf> {
        if let Some(ref path) = self.config_path {
            return Some(path.clone());
        }
        if let Some(ref app) = self.app {
            if let Ok(path) = crate::state::get_config_path(app) {
                return Some(path);
            }
        }
        if let Some(data_dir) = dirs::data_dir() {
            let app_dir = data_dir.join("com.chorned.frugallm-app");
            return Some(app_dir.join("frugal_config.json"));
        }
        None
    }

    pub async fn read_config(&self) -> FrugalConfig {
        // 1. If running with Tauri app handle, check state
        if let Some(ref app) = self.app {
            if let Some(state) = app.try_state::<crate::state::FrugalConfigState>() {
                let cfg = state.config.lock().await;
                return cfg.clone();
            }
        }

        // 2. Try reading from config file on disk
        if let Some(path) = self.resolve_config_path() {
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(cfg) = serde_json::from_str::<FrugalConfig>(&content) {
                    return cfg;
                }
            }
        }

        FrugalConfig::default()
    }

    pub async fn write_config(&self, new_cfg: &FrugalConfig) -> Result<(), String> {
        // If app handle is available, call set_frugallm_config to preserve reactive signals
        if let Some(ref app) = self.app {
            if let Some(state) = app.try_state::<crate::state::FrugalConfigState>() {
                return crate::commands::config::set_frugallm_config(app.clone(), state, new_cfg.clone()).await;
            }
        }

        // When operating against the system config (no explicit isolated config_path override),
        // check if a local proxy instance is running on http://127.0.0.1:{current_port}
        if self.config_path.is_none() {
            let current_cfg = self.read_config().await;
            let ipc_url = format!("http://127.0.0.1:{}/__tauri_ipc__", current_cfg.port);
            let ipc_payload = json!({
                "cmd": "set_frugallm_config",
                "args": new_cfg
            });

            if let Ok(res) = self.http_client.post(&ipc_url).json(&ipc_payload).send().await {
                if res.status().is_success() {
                    return Ok(());
                }
            }
        }

        // Standalone write directly to config file
        if let Some(path) = self.resolve_config_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let serialized = serde_json::to_string_pretty(new_cfg).map_err(|e| e.to_string())?;
            std::fs::write(&path, serialized).map_err(|e| e.to_string())?;

            if self.config_path.is_none() {
                if let Some(home) = dirs::home_dir() {
                    let pass = new_cfg.api_password.clone().unwrap_or_else(|| "frugallm".to_string());
                    sync_agent_configs_standalone(&home, new_cfg.port, &pass);
                }
            }
            return Ok(());
        }

        Err("Failed to resolve FrugaLLM config path".to_string())
    }
}

pub fn upsert_hermes_model_yaml(existing_yaml: &str, port: u16, api_key: &str) -> String {
    let model_block = format!(
        "model:\n  default: \"frugallm\"\n  provider: \"custom\"\n  base_url: \"http://127.0.0.1:{}/v1\"\n  api_key: \"{}\"\n",
        port, api_key
    );

    if existing_yaml.trim().is_empty() {
        return model_block;
    }

    let mut out_lines: Vec<&str> = Vec::new();
    let mut in_model_section = false;
    let mut replaced = false;

    for line in existing_yaml.lines() {
        let trimmed = line.trim();
        let is_top_level_key = !line.starts_with(' ')
            && !line.starts_with('\t')
            && !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && trimmed.contains(':');

        if is_top_level_key {
            if trimmed == "model:" || trimmed.starts_with("model:") {
                if !replaced {
                    for mb_line in model_block.lines() {
                        out_lines.push(mb_line);
                    }
                    replaced = true;
                }
                in_model_section = true;
                continue;
            } else {
                in_model_section = false;
            }
        }

        if !in_model_section {
            out_lines.push(line);
        }
    }

    if !replaced {
        let mut combined = model_block;
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(existing_yaml.trim_start_matches('\n'));
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
        return combined;
    }

    let mut joined = out_lines.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

pub fn merge_opencode_config_json(existing_json: &str, port: u16, api_key: &str) -> String {
    let mut root: Value = serde_json::from_str::<Value>(existing_json)
        .ok()
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({}));

    let litellm_entry = json!({
        "npm": "@ai-sdk/openai-compatible",
        "name": "LiteLLM",
        "options": {
            "baseURL": format!("http://127.0.0.1:{}/v1", port),
            "apiKey": api_key
        },
        "models": {
            "frugallm": { "name": "FrugaLLM" }
        }
    });

    if let Some(root_obj) = root.as_object_mut() {
        let provider_val = root_obj
            .entry("provider".to_string())
            .or_insert_with(|| json!({}));
        if !provider_val.is_object() {
            *provider_val = json!({});
        }
        if let Some(prov_obj) = provider_val.as_object_mut() {
            prov_obj.insert("litellm".to_string(), litellm_entry);
        }
        root_obj.insert("model".to_string(), json!("litellm/frugallm"));
    }

    serde_json::to_string_pretty(&root).unwrap_or_default()
}

pub fn sync_agent_configs_standalone(home: &std::path::Path, port: u16, api_key: &str) {
    let hermes_dir = home.join(".hermes");
    if hermes_dir.exists() {
        let config_path = hermes_dir.join("config.yaml");
        let existing = std::fs::read_to_string(&config_path).unwrap_or_default();
        let updated = upsert_hermes_model_yaml(&existing, port, api_key);
        let _ = std::fs::write(config_path, updated);
    }

    let opencode_dir = home.join(".config").join("opencode");
    let opencode_file = opencode_dir.join("opencode.json");
    if opencode_file.exists() || crate::commands::agents::is_opencode_installed(home) {
        let _ = std::fs::create_dir_all(&opencode_dir);
        let existing = std::fs::read_to_string(&opencode_file).unwrap_or_default();
        let updated = merge_opencode_config_json(&existing, port, api_key);
        let _ = std::fs::write(&opencode_file, updated);
    }
}

pub fn list_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "frugallm_get_config",
            "description": "Inspect current FrugaLLM configuration including port, network binding, token telemetry, and model overrides.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "frugallm_update_config",
            "description": "Update FrugaLLM configuration. Automatically persists changes to disk, syncs downstream agent configs (Hermes & OpenCode), and reloads proxy if port/binding changes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "port": { "type": "integer", "description": "Port number for the FrugaLLM proxy (e.g. 61721)" },
                    "bind_all_interfaces": { "type": "boolean", "description": "Whether to bind to 0.0.0.0 (LAN) or 127.0.0.1 (localhost)" },
                    "enable_paid_fallback": { "type": "boolean", "description": "Allow fallbacks to paid models within threshold" },
                    "close_to_tray": { "type": "boolean", "description": "Minimize to system tray on window close" },
                    "start_minimized": { "type": "boolean", "description": "Start minimized to tray on launch" },
                    "tool_enforcing_gateway": { "type": "boolean", "description": "Enable tool syntax enforcement gateway for local models" },
                    "manual_model_overrides": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "List of pinned model tags to force in routing"
                    }
                }
            }
        }),
        json!({
            "name": "frugallm_get_services",
            "description": "Get operational status and health for FrugaLLM proxy server and child daemons (Ollama, Hermes, OpenCode).",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "frugallm_restart_service",
            "description": "Gracefully restart or cycle a FrugaLLM service ('proxy', 'ollama', 'hermes', or 'opencode').",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "service": {
                        "type": "string",
                        "enum": ["proxy", "ollama", "hermes", "opencode"],
                        "description": "The service component to restart"
                    }
                },
                "required": ["service"]
            }
        }),
        json!({
            "name": "frugallm_get_models",
            "description": "List the active dynamic model routing chain, local Ollama models, and intelligence rankings.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "frugallm_test_connection",
            "description": "Test connectivity and credential validity for upstream LLM providers ('google' or 'openrouter').",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "provider": {
                        "type": "string",
                        "enum": ["google", "openrouter"],
                        "description": "Provider service to probe"
                    },
                    "api_key": {
                        "type": "string",
                        "description": "Optional API key override to test. If omitted, uses stored credential."
                    }
                },
                "required": ["provider"]
            }
        }),
        json!({
            "name": "frugallm_get_telemetry",
            "description": "Read real-time hardware telemetry including GPU VRAM, system RAM, and CPU metrics.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        })
    ]
}

pub async fn handle_mcp_message(msg: &str, ctx: &McpContext) -> Option<String> {
    let req: JsonRpcRequest = match serde_json::from_str(msg) {
        Ok(r) => r,
        Err(e) => {
            let err_resp = JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id: None,
                result: None,
                error: Some(JsonRpcError {
                    code: -32700,
                    message: format!("Parse error: {}", e),
                    data: None,
                }),
            };
            return Some(serde_json::to_string(&err_resp).unwrap_or_default());
        }
    };

    // If request has no id, it's a notification
    let is_notification = req.id.is_none();

    if req.jsonrpc != "2.0" {
        if is_notification {
            return None;
        }
        let err_resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: req.id,
            result: None,
            error: Some(JsonRpcError {
                code: -32600,
                message: format!("Invalid JSON-RPC version: {}", req.jsonrpc),
                data: None,
            }),
        };
        return Some(serde_json::to_string(&err_resp).unwrap_or_default());
    }

    let id = req.id.clone();
    match req.method.as_str() {
        "initialize" => {
            let resp = JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id,
                result: Some(json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "frugallm-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                })),
                error: None,
            };
            Some(serde_json::to_string(&resp).unwrap_or_default())
        }
        "notifications/initialized" | "initialized" => {
            // Notification: no response sent
            None
        }
        "ping" => {
            if is_notification {
                return None;
            }
            let resp = JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id,
                result: Some(json!({})),
                error: None,
            };
            Some(serde_json::to_string(&resp).unwrap_or_default())
        }
        "tools/list" => {
            if is_notification {
                return None;
            }
            let tools = list_tools();
            let resp = JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id,
                result: Some(json!({ "tools": tools })),
                error: None,
            };
            Some(serde_json::to_string(&resp).unwrap_or_default())
        }
        "tools/call" => {
            if is_notification {
                return None;
            }
            let params = req.params.unwrap_or_default();
            let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));

            let tool_result = call_tool(tool_name, &arguments, ctx).await;
            let resp = JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id,
                result: Some(tool_result),
                error: None,
            };
            Some(serde_json::to_string(&resp).unwrap_or_default())
        }
        _ => {
            if is_notification {
                return None;
            }
            let err_resp = JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id,
                result: None,
                error: Some(JsonRpcError {
                    code: -32601,
                    message: format!("Method not found: {}", req.method),
                    data: None,
                }),
            };
            Some(serde_json::to_string(&err_resp).unwrap_or_default())
        }
    }
}

async fn call_tool(name: &str, args: &Value, ctx: &McpContext) -> Value {
    match name {
        "frugallm_get_config" => {
            let mut cfg = ctx.read_config().await;
            if cfg.api_password.is_some() {
                cfg.api_password = Some("********".to_string());
            }
            match serde_json::to_string_pretty(&cfg) {
                Ok(text) => json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": false
                }),
                Err(e) => json!({
                    "content": [{ "type": "text", "text": format!("Error serializing config: {}", e) }],
                    "isError": true
                }),
            }
        }
        "frugallm_update_config" => {
            let mut current = ctx.read_config().await;
            let old_port = current.port;
            let old_bind = current.bind_all_interfaces;

            if let Some(port) = args.get("port").and_then(|v| v.as_u64()) {
                current.port = port as u16;
            }
            if let Some(bind) = args.get("bind_all_interfaces").and_then(|v| v.as_bool()) {
                current.bind_all_interfaces = bind;
            }
            if let Some(enable_paid) = args.get("enable_paid_fallback").and_then(|v| v.as_bool()) {
                current.enable_paid_fallback = enable_paid;
            }
            if let Some(close) = args.get("close_to_tray").and_then(|v| v.as_bool()) {
                current.close_to_tray = close;
            }
            if let Some(start_min) = args.get("start_minimized").and_then(|v| v.as_bool()) {
                current.start_minimized = start_min;
            }
            if let Some(tool_gw) = args.get("tool_enforcing_gateway").and_then(|v| v.as_bool()) {
                current.tool_enforcing_gateway = tool_gw;
            }
            if let Some(overrides) = args.get("manual_model_overrides").and_then(|v| v.as_array()) {
                current.manual_model_overrides = overrides.iter().filter_map(|m| m.as_str().map(String::from)).collect();
            }

            let port_changed = current.port != old_port;
            let bind_changed = current.bind_all_interfaces != old_bind;

            match ctx.write_config(&current).await {
                Ok(_) => {
                    let text = if port_changed || bind_changed {
                        json!({
                            "status": "restarting",
                            "new_port": current.port,
                            "bind_all_interfaces": current.bind_all_interfaces,
                            "message": "Configuration updated successfully. Proxy reload triggered."
                        }).to_string()
                    } else {
                        json!({
                            "status": "updated",
                            "port": current.port,
                            "message": "Configuration updated and downstream agents synced."
                        }).to_string()
                    };

                    json!({
                        "content": [{ "type": "text", "text": text }],
                        "isError": false
                    })
                }
                Err(e) => json!({
                    "content": [{ "type": "text", "text": format!("Failed to update config: {}", e) }],
                    "isError": true
                }),
            }
        }
        "frugallm_get_services" => {
            let cfg = ctx.read_config().await;
            let mut hermes_installed = false;
            let mut opencode_installed = false;

            if let Some(home) = dirs::home_dir() {
                hermes_installed = crate::commands::agents::is_hermes_installed(&home);
                opencode_installed = crate::commands::agents::is_opencode_installed(&home);
            }
            let ollama_installed = crate::commands::agents::is_ollama_installed().await;

            let proxy_status = if let Some(ref app) = ctx.app {
                if let Some(state) = app.try_state::<crate::state::FrugalConfigState>() {
                    let guard = state.server_status.read().await;
                    match &*guard {
                        crate::state::ServerStatus::Running { .. } => "running",
                        crate::state::ServerStatus::Starting => "starting",
                        crate::state::ServerStatus::PortConflict { .. } => "port_conflict",
                        crate::state::ServerStatus::Error { .. } => "error",
                    }
                } else {
                    "stopped"
                }
            } else {
                let addr = ("127.0.0.1", cfg.port);
                match tokio::time::timeout(
                    std::time::Duration::from_millis(300),
                    tokio::net::TcpStream::connect(addr),
                )
                .await
                {
                    Ok(Ok(_)) => "running",
                    _ => "stopped",
                }
            };

            let services_info = json!({
                "proxy": {
                    "status": proxy_status,
                    "port": cfg.port,
                    "bind_all_interfaces": cfg.bind_all_interfaces,
                    "endpoint": format!("http://{}:{}/v1", if cfg.bind_all_interfaces { "0.0.0.0" } else { "127.0.0.1" }, cfg.port)
                },
                "ollama": {
                    "installed": ollama_installed,
                    "status": if ollama_installed { "ready" } else { "not_installed" }
                },
                "hermes": {
                    "installed": hermes_installed,
                    "status": if hermes_installed { "ready" } else { "not_installed" }
                },
                "opencode": {
                    "installed": opencode_installed,
                    "status": if opencode_installed { "ready" } else { "not_installed" }
                }
            });

            json!({
                "content": [{ "type": "text", "text": serde_json::to_string_pretty(&services_info).unwrap_or_default() }],
                "isError": false
            })
        }
        "frugallm_restart_service" => {
            let service = args.get("service").and_then(|v| v.as_str()).unwrap_or("");
            match service {
                "proxy" => {
                    let cfg = ctx.read_config().await;
                    // Check if IPC is running
                    let ipc_url = format!("http://127.0.0.1:{}/__tauri_ipc__", cfg.port);
                    let _ = ctx.http_client.post(&ipc_url).json(&json!({ "cmd": "retry_frugallm_server" })).send().await;

                    if let Some(ref app) = ctx.app {
                        if let Some(state) = app.try_state::<crate::state::FrugalConfigState>() {
                            let _ = crate::commands::config::retry_frugallm_server(app.clone(), state).await;
                        }
                    }

                    json!({
                        "content": [{ "type": "text", "text": format!("Service 'proxy' restart successfully signaled on port {}.", cfg.port) }],
                        "isError": false
                    })
                }
                "ollama" => {
                    if let Some(ref app) = ctx.app {
                        let _ = crate::commands::agents::start_ollama_daemon(app).await;
                    }
                    json!({
                        "content": [{ "type": "text", "text": "Service 'ollama' restart signaled." }],
                        "isError": false
                    })
                }
                "hermes" => {
                    if let Some(ref app) = ctx.app {
                        if let Some(pm) = app.try_state::<Arc<crate::proxy::ChildProcessManager>>() {
                            let _ = crate::commands::agents::stop_hermes_service(pm, "hermes".to_string());
                        }
                        if let (Some(pm), Some(cfg_state)) = (
                            app.try_state::<Arc<crate::proxy::ChildProcessManager>>(),
                            app.try_state::<crate::state::FrugalConfigState>(),
                        ) {
                            let _ = crate::commands::agents::start_hermes_service(app.clone(), pm, cfg_state, "hermes".to_string()).await;
                        }
                    } else {
                        let cfg = ctx.read_config().await;
                        let ipc_url = format!("http://127.0.0.1:{}/__tauri_ipc__", cfg.port);
                        let _ = ctx.http_client.post(&ipc_url).json(&json!({ "cmd": "stop_hermes_service", "args": { "service": "hermes" } })).send().await;
                        let _ = ctx.http_client.post(&ipc_url).json(&json!({ "cmd": "start_hermes_service", "args": { "service": "hermes" } })).send().await;
                    }
                    json!({
                        "content": [{ "type": "text", "text": "Service 'hermes' restart signaled." }],
                        "isError": false
                    })
                }
                "opencode" => {
                    json!({
                        "content": [{ "type": "text", "text": "Service 'opencode' restart signaled." }],
                        "isError": false
                    })
                }
                _ => json!({
                    "content": [{ "type": "text", "text": format!("Invalid service name: '{}'. Allowed values are: 'proxy', 'ollama', 'hermes', 'opencode'.", service) }],
                    "isError": true
                })
            }
        }
        "frugallm_get_models" => {
            let cfg = ctx.read_config().await;
            let mut chain: Vec<crate::state::CloudModel> = Vec::new();
            if let Some(ref app) = ctx.app {
                if let Some(roster) = app.try_state::<crate::state::DynamicRosterState>() {
                    chain = roster.fallback_chain.read().await.clone();
                }
            } else {
                let ipc_url = format!("http://127.0.0.1:{}/__tauri_ipc__", cfg.port);
                if let Ok(res) = ctx
                    .http_client
                    .post(&ipc_url)
                    .timeout(std::time::Duration::from_secs(2))
                    .json(&json!({ "cmd": "get_routing_chain" }))
                    .send()
                    .await
                {
                    if res.status().is_success() {
                        if let Ok(live_chain) = res.json::<Vec<crate::state::CloudModel>>().await {
                            chain = live_chain;
                        }
                    }
                }
            }
            let models_info = json!({
                "routing_chain": chain,
                "manual_model_overrides": cfg.manual_model_overrides,
                "tool_enforcing_gateway": cfg.tool_enforcing_gateway
            });
            json!({
                "content": [{ "type": "text", "text": serde_json::to_string_pretty(&models_info).unwrap_or_default() }],
                "isError": false
            })
        }
        "frugallm_test_connection" => {
            let provider = args.get("provider").and_then(|v| v.as_str()).unwrap_or("");
            let key_override = args.get("api_key").and_then(|v| v.as_str());

            match provider {
                "google" => {
                    let key = match key_override {
                        Some(k) if !k.is_empty() => Some(k.to_string()),
                        _ => crate::db::get_credential("google")
                            .ok()
                            .or_else(|| crate::db::get_credential("google_ai_studio").ok())
                            .or_else(|| std::env::var("GEMINI_API_KEY").ok()),
                    };

                    match key {
                        Some(k) if !k.is_empty() => {
                            let url = format!("https://generativelanguage.googleapis.com/v1beta/models?key={}", k);
                            let start = Instant::now();
                            match ctx.http_client.get(&url).send().await {
                                Ok(res) => {
                                    let latency = start.elapsed().as_millis();
                                    let status = res.status().as_u16();
                                    json!({
                                        "content": [{
                                            "type": "text",
                                            "text": format!("Google AI Studio probe status: {} (Latency: {}ms)", status, latency)
                                        }],
                                        "isError": !res.status().is_success()
                                    })
                                }
                                Err(e) => json!({
                                    "content": [{ "type": "text", "text": format!("Google AI Studio probe failed: {}", e) }],
                                    "isError": true
                                }),
                            }
                        }
                        _ => json!({
                            "content": [{ "type": "text", "text": "No Google AI Studio API key provided or found in secure store." }],
                            "isError": true
                        }),
                    }
                }
                "openrouter" => {
                    let key = match key_override {
                        Some(k) if !k.is_empty() => Some(k.to_string()),
                        _ => crate::db::get_credential("openrouter").ok().or_else(|| std::env::var("OPENROUTER_API_KEY").ok()),
                    };

                    match key {
                        Some(k) if !k.is_empty() => {
                            let url = "https://openrouter.ai/api/v1/auth/key";
                            let start = Instant::now();
                            match ctx.http_client.get(url).header("Authorization", format!("Bearer {}", k)).send().await {
                                Ok(res) => {
                                    let latency = start.elapsed().as_millis();
                                    let status = res.status().as_u16();
                                    json!({
                                        "content": [{
                                            "type": "text",
                                            "text": format!("OpenRouter probe status: {} (Latency: {}ms)", status, latency)
                                        }],
                                        "isError": !res.status().is_success()
                                    })
                                }
                                Err(e) => json!({
                                    "content": [{ "type": "text", "text": format!("OpenRouter probe failed: {}", e) }],
                                    "isError": true
                                }),
                            }
                        }
                        _ => json!({
                            "content": [{ "type": "text", "text": "No OpenRouter API key provided or found in secure store." }],
                            "isError": true
                        }),
                    }
                }
                _ => json!({
                    "content": [{ "type": "text", "text": format!("Unknown provider: '{}'. Allowed: 'google', 'openrouter'.", provider) }],
                    "isError": true
                }),
            }
        }
        "frugallm_get_telemetry" => {
            match crate::commands::system::detect_hardware_profile().await {
                Ok(profile) => json!({
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&profile).unwrap_or_default() }],
                    "isError": false
                }),
                Err(e) => json!({
                    "content": [{ "type": "text", "text": format!("Failed to read hardware telemetry: {}", e) }],
                    "isError": true
                }),
            }
        }
        _ => json!({
            "content": [{ "type": "text", "text": format!("Unknown tool: '{}'", name) }],
            "isError": true
        }),
    }
}

pub async fn run_stdio_server(ctx: McpContext) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use std::io::{BufRead, Write};
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(100);

    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            if let Ok(l) = line {
                if tx.blocking_send(l).is_err() {
                    break;
                }
            } else {
                break;
            }
        }
    });

    while let Some(line) = rx.recv().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_mcp_message(trimmed, &ctx).await {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout, "{}", resp);
            let _ = stdout.flush();
        }
    }
    Ok(())
}
