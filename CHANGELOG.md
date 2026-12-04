# Changelog

All notable changes to the **FrugaLLM** project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.3] - 2026-12-04

### Added
- **Standalone MCP Server (`frugallm --mcp`)**: Implemented a JSON-RPC 2.0 stdio Model Context Protocol server (`src-tauri/src/mcp/mod.rs`) exposing config inspection/updates, service health probes & restarts, live routing chain IPC retrieval, provider connection probes, and hardware telemetry tools.
- **Evergreen Runtime Benchmark Refresh & Family Heuristics**: Added 6-hour opportunistic OpenRouter intelligence benchmark updates (preserving curated seed floors) and broadened heuristic scoring for `claude-*`, `gpt-*`/`o*`, `deepseek/*`, `llama-*`, `qwen/*`, `mistralai/*`, and `gemma-*` models.

### Fixed
- **Tool Enforcing Gateway Parity (CHO-963)**: Aligned `tool_enforcing_gateway` proxy request and startup checks in `src-tauri/src/proxy/server.rs` with the UI (`&&` instead of `||`, keeping `false` as default).
- **Paid Fallback Tier Sorting (CHO-965)**: Enforced `PAID_FALLBACK_PRIORITY_OFFSET` (`-1000.0`) in both dynamic and static paid fallback builders so free cloud and local Ollama models always rank strictly ahead of paid fallback candidates while preserving IQ display and manual pins.
- **MCP Standalone Isolation & Safety**: Isolated explicit `config_path` test overrides from live `/__tauri_ipc__` daemons and home-directory config syncs, made Hermes YAML / OpenCode JSON syncing non-destructive, and masked `api_password` in `frugallm_get_config`.

### Changed
- **Proxy Hot Path & Tray Idle Efficiency**: Shared a pooled `OnceLock<reqwest::Client>`, made local Ollama probing lazy on cloud routes, switched to CPU/RAM-scoped `sysinfo::System::new()`, added 5s tray-hidden telemetry backoff and 30s/300s adaptive provider polling, and eliminated redundant React `nodes`/visibility renders in `src/hooks/useAppEvents.ts`.
- **Bundle & Binary Footprint**: Dynamically lazy-loaded `@huggingface/transformers` in `src/services/onnxGateway.ts` and added Cargo `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`), cutting macOS `.app` bundle size roughly in half.
- **Automated Full-Release Workflow**: Added an automated `publish` job to `.github/workflows/release.yml` to publish full GitHub releases with `production_artifacts/release_notes.md` after all platform matrix builds and smoke tests pass.

---

## [0.1.2] - 2026-10-03

### Added
- **Dynamic Routing & Stream Failover Hardening**: Enhanced OpenAI-compatible proxy streaming resilience on port 61721 with structured thought signature handling and model-level quota classification.
- **Bare-Metal UAT Suite & Test Pyramid Expansion**: Validated 100% green test suite across 122 Rust unit/integration tests, 370 frontend unit tests, and 29 automated bare-metal Playwright UAT phases.

### Fixed
- **Windows Agent Installation & Pack File Teardown**: Fixed terminal runner deadlocks during companion installer scripts by detecting functional existing binaries, auto-purging corrupt non-git install directories, and utilizing PowerShell `-LiteralPath` deletion with quote escaping for read-only Git pack files on Windows (#82).
- **Global Routing Candidate Discovery & Proxy Inference**: Eliminated premature model deprovisioning in setup phases to ensure Ollama candidates (`gemma4:e2b`) are preserved for downstream routing and inference (#82).
- **Proxy Server Mock IPC Routing Parity**: Added missing IPC dispatch routes in `src-tauri/src/proxy/server.rs` for `resize_pty`, `set_global_cli_commands`, `get_global_cli_commands_status`, `start_hermes_service`, and `stop_hermes_service` (#82).
- **Gemini 3 Thought Signature & Tool Token Sanitization**: Resolved HTTP 400 errors from unhandled thought signatures during Gemini 3 streaming and sanitized raw internal tool tokens from client responses (#74).
- **Windows Ollama Installer Resilience**: Hardened headless installer execution, process exit timeouts, and elevated directory cleanup routines (#75).

### Changed
- **Tauri Ecosystem & Crate Upgrades**: Bumped `@tauri-apps/api` (~2.12.0), `@tauri-apps/cli` (~2.12.0), and official Tauri plugins (`autostart`, `clipboard-manager`, `http`, `opener`, `shell`, `store`), with synchronized Cargo crate updates (#78, #79).
- **Frontend Dependency Modernization**: Updated `framer-motion` to 13.4.6, `lucide-react` to 1.49.0, `undici` to 6.29.0, and `@vitest/coverage-v8` to 5.0.2 (#76, #77, #79).
- **CI Actions & Security Upgrades**: Updated `dtolnay/rust-toolchain`, `actions/checkout`, and `github/codeql-action` to latest releases (#80, #81).
- **Inventory Synchronization**: Refreshed third-party software license inventory and dependency parity across Cargo and npm lockfiles.

---

## [0.1.1] - 2026-09-25

### Added
- **Modularized Onboarding Launchpad UI**: Refactored Onboarding Step 6 into a dedicated, test-isolated component featuring dynamic agent status badges, companion action CTAs, and streamlined clipboard-based terminal handoff.

### Fixed
- **Cross-Platform Hermes & OpenCode Companion Setup**: Resolved Windows PATH resolution, ConPTY stream non-blocking read handling, and companion CLI detection across Windows, macOS, and Linux (#66).
- **Drawer Lifecycle & Port Routing**: Eliminated UI lockout states during port contention and resolved drawer unmount lifecycle race conditions.

### Changed
- **Vite 8 & Modern Frontend Tooling**: Upgraded to Vite 8.3.0 and `@vitejs/plugin-react` 6.1.1, alongside Vitest 5 test runner synchronization (#54, #68).
- **Comprehensive Dependency Modernization**: Updated core dependencies across backend and frontend stacks (`tauri` 2.11.6, `dirs` 7.0, `windows-sys` 0.61.2, `@huggingface/transformers` 4.3.0, `framer-motion` 13.4.1, `lucide-react` 1.47.0).
- **Hardened GitHub Actions CI**: Upgraded GitHub action runner steps to pinned immutable SHAs and enhanced cross-platform test matrix resilience.

---

## [0.1.0] - 2026-09-24

### Added
- **Zero-Spillover Local Proxy Core**: Local-first OpenAI-compatible proxy running on port `61721` with dynamic schema normalization and streaming SSE dispatch.
- **Global Routing Pool & Model Topology**: Interactive visual canvas with bidirectional edge animation connecting local and cloud providers.
- **Hardware Telemetry Engine**: Live RAM and NVIDIA GPU VRAM monitoring for intelligent model placement.
- **Onboarding Launchpad**: Interactive guided setup with companion launch cards and starter prompts for OpenCode and Hermes Agent.
- **Bare-Metal UAT Suite**: Automated cross-platform acceptance test suite for boot, onboarding, and proxy workflows.

### Fixed
- **Windows ConPTY Buffers & Handles**: Resolved pseudo-terminal buffer management and exit code propagation on Windows.
- **Port Conflict Drawer Handling**: Prevented UI lockups on port conflicts and implemented non-blocking health recovery.
- **Axum IPC Non-Blocking Handlers**: Prevented runtime blocks during SSE streaming and connection resets.
- **PTY Concurrency Mutex**: Stabilized terminal process termination without orphaned child processes.

---

## [0.0.18] - 2026-09-18

### Added
- **Guided Onboarding Experience & Interactive Setup**: Introduced an interactive 7-step guided onboarding tutorial overlay, first-launch decision modal, native terminal runner for agent installation, and live step progress tracking.
- **Quick Provider Key Acquisition**: Replaced static key placeholders with direct "Get Key" provider hyperlinks for streamlined initial credential configuration.
- **Native Terminal Execution Engine**: Added cross-platform pseudo-terminal command execution and streaming in the Tauri backend for tool installations.
- **Comprehensive QA Test Suite**: Added rigorous test coverage across onboarding state transitions, footer trackers, credential validation boundaries, and single-instance deep-wipe handlers.

### Fixed
- **Responsive Window Viewport Sizing**: Defaulted initial viewport dimensions to 1150x750 with safe screen boundary clamping, preventing oversized or stale window restoration across varied display resolutions.
- **Build Credential Protection**: Protected local and CI build credentials via `.env.build` resolution while ensuring reliable debug profile fallbacks and offline build support.

---

## [0.0.17] - 2026-09-15

### Fixed
- **Vulnerability Remediation within SemVer Bounds**: Remediated high-severity security advisories across npm and Cargo ecosystems, eliminating CVEs in `serialize-javascript` (GHSA-5c6j-r48x-rmvq, GHSA-qj8w-gfj5-8c6v), `sharp` (GHSA-f88m-g3jw-g9cj, GHSA-rgj7-g3m4-5g8c), and `adm-zip` (GHSA-xcpc-8h2w-3j85, GHSA-vwc7-r8mq-g2x9) via non-breaking dependency overrides.

### Changed
- **CI Security & Least-Privilege Hardening**: Enforced least-privilege token permissions across GitHub Actions workflows and pinned automation commands to safeguard repository pipelines.
- **Cargo Dependency Synchronization**: Updated transitive crates (`synstructure`, `yoke-derive`, `zerofrom-derive`) in the Cargo lockfile for complete multi-platform stability across macOS, Windows, and Linux.

---

## [0.0.16] - 2026-09-15

### Added
- **OpenSSF Best Practices & Scorecard Remediation**: Integrated OpenSSF Best Practices badge, expanded security criteria compliance, and added automated Scorecard security auditing.
- **Lifecycle Installation Provenance Tracking**: Added guarded installation provenance tracking across supported external agent tools.

### Fixed
- **Windows Handle Pointer Type Mismatch**: Resolved integer/pointer comparison type mismatch for Windows ConPTY process handle management.
- **CI Matrix Offline Fallback**: Added `FRUGAL_OFFLINE_BUILD=1` fallback across the cross-platform release matrix.

---

## [0.0.15] - 2026-09-15

### Added
- **Full Windows Gemma 4 Zero-Spillover Parity**: Complete native Windows integration for local Gemma 4 model deployment with automatic VRAM fitting, discrete GPU telemetry, and 60-minute VRAM memory locking.
- **Deep Clean Agent Uninstallation & Wiping**: Introduced a deep `--wipe` routine for uninstallation and lifecycle management, safely stripping local models, roaming application state, registry entries, and orphaned binaries for Ollama, OpenCode, and Hermes.
- **Real-Time Download Progress & Diagnostics**: Real-time download streaming with instantaneous transfer rate calculation, remaining ETA, and dedicated daemon log redirection (`server.log`) to prevent console bleed.
- **Automated Windows Lifecycle Management**: Comprehensive handling for background daemons, automated process tree termination, and robust PowerShell runner routines across all supported agents.
- **SLSA Build Provenance Attestation**: Integrated cryptographic SLSA build provenance generation into the release pipeline for all multi-platform build artifacts.
- **OpenSSF Scorecard & CodeQL Automated Analysis**: Supply-chain and SAST security analysis workflows configured on push and scheduled triggers.

### Fixed
- **Silent Process Tree Termination**: Silenced `taskkill` stderr output (`Stdio::null()`) during shutdown and wipe routines to prevent noisy process cleanup errors when terminating child processes.
- **ConPTY Non-Blocking Streams**: Hardened pseudo-terminal execution on Windows to prevent EOF read thread blocking, ensuring snappy terminal launch and teardown.
- **Ollama Daemon Startup Stability**: Increased startup timeout to 120 seconds with robust process table polling and suppressed background log noise.
- **Dual OpenAI Base URL Configuration**: Enhanced agent configuration to provide both `OPENAI_BASE_URL` and `OPENAI_API_BASE` environment variables for full compatibility with older and newer agent CLI frameworks.
- **Cross-Platform Compiler Warning Cleanups**: Resolved non-Windows variable warnings and ensured zero compiler warnings across all platforms.
- **API Key Masking & Vault Storage**: Enforced secure OS-level keychain storage via `keyring-rs` and masked API key visualization in configuration dialogs.

### Changed
- **Windows Engineering Skill & Architecture Manifesto**: Added comprehensive documentation enforcing strict isolation of OS-specific logic behind conditional compilation flags (`#[cfg(target_os = "windows")]`).
- **Expanded Test Coverage**: Expanded test suites to 96 passing backend Rust tests and 259 passing Vitest frontend unit tests verifying cross-platform terminal, process lifecycle, and memory allocation edge cases.
- **Automated Multi-Platform Release Pipeline**: Configured GitHub Actions matrix for macOS (Universal Apple Silicon & Intel), Windows (x64 setup installer), Ubuntu (Debian `.deb`), and SteamOS (`.AppImage`).

---

## [0.0.14] - 2026-09-10

### Added
- **Two-Phase TTFT Fast-Pass Routing**: Intelligently route initial model queries based on Time-to-First-Token SLAs with automatic penalty-box cooldowns.
- **Cached Token Metric Tracking**: Integrated upstream cache hit detection across OpenRouter and cloud providers.
- **Granular Provider Error Telemetry**: Added clear error state badges and 429 quota isolation in the central routing hub.

### Fixed
- Fixed API key replacement edge cases in the Node configuration panel.
- Resolved local Ollama launch detection when pre-installed on the host system.

---

## [0.0.1] - 2026-09-01

### Added
- Initial open-source release of FrugaLLM.
- Visual node-based topology canvas for AI provider routing.
- Local-first proxy router written in Rust (Tauri v2 + Tokio + Axum).
- Support for Ollama, OpenRouter, Google AI Studio, Hermes, and OpenCode runtimes.
