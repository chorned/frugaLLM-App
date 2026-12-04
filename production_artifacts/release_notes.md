# FrugaLLM v0.1.3 Release Notes

### 🚀 Features
- **Standalone MCP Server (`frugallm --mcp`)**: Added a JSON-RPC 2.0 stdio Model Context Protocol server exposing tools to inspect/update FrugaLLM configuration, probe live service health and restart daemons, retrieve the live routing chain over IPC, test upstream provider credentials, and read hardware telemetry.
- **Opportunistic Runtime Intelligence Refresh & Evergreen Heuristics**: Added 6-hour opportunistic OpenRouter benchmark refreshing (while preserving curated seed score floors) and expanded family-tier heuristics (`claude-*`, `gpt-*`/`o*`, `deepseek/*`, `llama-*`, `qwen/*`, `mistralai/*`, `gemma-*`) so future model releases route sensibly without requiring app updates.

### 🐛 Fixes
- **Tool Enforcing Gateway Parity (`CHO-963`)**: Aligned `tool_enforcing_gateway` proxy request and startup checks with the UI (`&&` instead of `||`, keeping `false` as the default).
- **Strict Paid Fallback Tier Sorting (`CHO-965`)**: Enforced `PAID_FALLBACK_PRIORITY_OFFSET` (`-1000.0`) across dynamic and static paid fallback candidates so free cloud and local Ollama models always rank strictly ahead of paid models while preserving true IQ display and explicit manual pinning.
- **Hermetic MCP Config Isolation**: Isolated explicit `config_path` overrides in `McpContext::write_config` from live `/__tauri_ipc__` daemons and home-directory agent configuration syncs, and masked `api_password` in `frugallm_get_config`.

### 🔧 Under the Hood
- **Proxy Hot-Path Latency**: Reused a shared `OnceLock<reqwest::Client>` with HTTP/2 connection pooling and deferred local Ollama `/api/tags` + `/api/ps` probes until an Ollama candidate or cold-start fallback is evaluated.
- **24/7 Tray Idle Efficiency**: Replaced full-OS `sysinfo::System::new_all()` enumerations with scoped CPU/RAM tracking, added 5s tray-hidden telemetry backoff, added adaptive 30s/300s provider health polling, and eliminated redundant React `nodes` array clones and hidden-window telemetry re-renders in `useAppEvents`.
- **Bundle & Binary Footprint**: Split `@huggingface/transformers` (~574 kB JS + 26.8 MB WASM) into a lazy dynamic import and added `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`), trimming macOS bundle size roughly in half (`~24 MiB`).
- **Automated Full-Release Publishing**: Added a downstream `publish` job in `.github/workflows/release.yml` so releases automatically publish with synchronized release notes once all macOS, Linux, and Windows builds and smoke tests pass.

### 📦 Downloads & Installation

| Platform | Variant / Architecture | Direct Download |
| :--- | :--- | :--- |
| **macOS** | Universal (Apple Silicon & Intel) | [frugallm-app_0.1.3_universal.dmg](https://github.com/chorned/frugaLLM-App/releases/download/v0.1.3/frugallm-app_0.1.3_universal.dmg) |
| **Windows** | Standard Installer (`.exe`) | [frugallm-app_0.1.3_x64-setup.exe](https://github.com/chorned/frugaLLM-App/releases/download/v0.1.3/frugallm-app_0.1.3_x64-setup.exe) |
| **Ubuntu** | Debian Installer (`.deb`) | [frugallm-app_0.1.3_amd64.deb](https://github.com/chorned/frugaLLM-App/releases/download/v0.1.3/frugallm-app_0.1.3_amd64.deb) |
| **SteamOS** | Universal Portable (`.AppImage`) | [frugallm-app_0.1.3_amd64.AppImage](https://github.com/chorned/frugaLLM-App/releases/download/v0.1.3/frugallm-app_0.1.3_amd64.AppImage) |
