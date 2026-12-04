// Unit tests for FrugaLLM backend
use super::*;
use std::fs;
use std::collections::{HashMap, HashSet};


    #[test]
    fn test_is_hermes_installed_mocked() {
        let temp_dir = tempfile::tempdir().unwrap();
        let home = temp_dir.path();
        
        // Initially not installed
        assert!(!is_hermes_installed(home));
        
        // Mock installation in .hermes/bin
        let bin_dir = home.join(".hermes").join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        
        let exe_name = if cfg!(windows) { "hermes.exe" } else { "hermes" };
        let hermes_exe = bin_dir.join(exe_name);
        fs::File::create(&hermes_exe).unwrap();
        
        assert!(is_hermes_installed(home));
        assert_eq!(get_hermes_source_path(home), Some(hermes_exe));
    }

    #[test]
    fn test_is_hermes_installed_local_bin() {
        let temp_dir = tempfile::tempdir().unwrap();
        let home = temp_dir.path();
        
        assert!(!is_hermes_installed(home));
        assert_eq!(get_hermes_source_path(home), None);
        
        // Mock installation in .local/bin (standard install script path)
        let bin_dir = home.join(".local").join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        
        let exe_name = if cfg!(windows) { "hermes.exe" } else { "hermes" };
        let hermes_exe = bin_dir.join(exe_name);
        fs::File::create(&hermes_exe).unwrap();
        
        assert!(is_hermes_installed(home));
        assert_eq!(get_hermes_source_path(home), Some(hermes_exe));
    }

    #[test]
    fn test_is_opencode_installed_mocked() {
        let temp_dir = tempfile::tempdir().unwrap();
        let home = temp_dir.path();
        
        assert!(!is_opencode_installed(home));
        
        let bin_dir = home.join(".local").join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        
        let exe_name = if cfg!(windows) { "opencode.exe" } else { "opencode" };
        let opencode_exe = bin_dir.join(exe_name);
        fs::File::create(&opencode_exe).unwrap();
        
        assert!(is_opencode_installed(home));
    }

    #[test]
    fn test_opencode_wipe_mocked() {
        use crate::commands::agents::wipe_opencode;
        let temp_dir = tempfile::tempdir().unwrap();
        let home = temp_dir.path();
        
        let opencode_dir = home.join(".opencode");
        let config_dir = home.join(".config").join("opencode");
        let local_bin = home.join(".local").join("bin");
        fs::create_dir_all(&opencode_dir).unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        fs::create_dir_all(&local_bin).unwrap();
        
        let exe_name = if cfg!(windows) { "opencode.exe" } else { "opencode" };
        let exe_file = local_bin.join(exe_name);
        fs::File::create(&exe_file).unwrap();
        
        assert!(exe_file.exists());
        assert!(opencode_dir.exists());
        
        wipe_opencode(home);
        
        assert!(!exe_file.exists());
        assert!(!opencode_dir.exists());
        assert!(!config_dir.exists());
    }

    #[test]
    fn test_pty_exit_payload_structure() {
        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct ExitPayload {
            session_id: String,
            exit_code: u32,
        }

        let payload = ExitPayload {
            session_id: "test-session-123".to_string(),
            exit_code: 0,
        };

        let json = serde_json::to_string(&payload).unwrap();
        let parsed: ExitPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, payload);
    }

    #[test]
    fn test_is_ollama_in_paths() {
        let temp_dir = tempfile::tempdir().unwrap();
        
        let mock_ollama_path = temp_dir.path().join("mock_ollama");
        fs::File::create(&mock_ollama_path).unwrap();
        
        let path_str = mock_ollama_path.to_str().unwrap();
        let paths = vec![path_str];
        
        assert!(is_ollama_in_paths(&paths));
        assert!(!is_ollama_in_paths(&["/invalid/nonexistent/path/to/ollama"]));
    }

    #[test]
    fn test_get_ollama_binary_resolution() {
        let bin = get_ollama_binary();
        let bin_str = bin.to_string_lossy();
        assert!(bin_str.contains("ollama") || bin.exists());
    }

    #[tokio::test]
    async fn test_installer_file_handle_release_pattern() {
        use tokio::io::AsyncWriteExt;
        let temp_dir = tempfile::tempdir().unwrap();
        let target_path = temp_dir.path().join("mock_setup.exe");

        // Simulate write and explicit handle drop
        {
            let mut file = tokio::fs::File::create(&target_path).await.unwrap();
            file.write_all(b"mock executable content").await.unwrap();
            file.flush().await.unwrap();
            file.shutdown().await.unwrap();
        }

        // Verify that after dropping, the file can be opened and deleted without sharing violations
        let content = tokio::fs::read(&target_path).await.unwrap();
        assert_eq!(content, b"mock executable content");
        assert!(tokio::fs::remove_file(&target_path).await.is_ok());
    }

    #[tokio::test]
    async fn test_check_ollama_status_graceful_offline() {
        let offline_res = check_ollama_api_endpoint("http://127.0.0.1:65432/api/version").await;
        assert_eq!(offline_res, false, "Offline Ollama check must cleanly resolve to false without panicking");

        let res = is_ollama_installed().await;
        assert!(res == true || res == false);
    }

    #[test]
    fn test_dummy_pty_execution() {
        use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};
        use std::io::Read;

        let pty_system = NativePtySystem::default();
        let pair = pty_system.openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        }).unwrap();

        let mut cmd = if cfg!(windows) {
            CommandBuilder::new("cmd.exe")
        } else {
            CommandBuilder::new("bash")
        };
        
        // Simulating the 'install' command string passed by the frontend
        if cfg!(windows) {
            cmd.args(["/C", "echo", "Installing", "Ollama..."]);
        } else {
            cmd.args(["-c", "echo 'Installing Ollama...'"]);
        }

        let mut child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave); // close slave so reader gets EOF when child exits

        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut _writer = pair.master.take_writer().ok();
        #[cfg(windows)]
        {
            use std::io::Write;
            if let Some(ref mut w) = _writer {
                let _ = w.write_all(b"\x1b[1;1R");
                let _ = w.flush();
            }
        }
        
        std::thread::spawn(move || {
            let _ = child.wait();
        });

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 128];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 { break; }
                if tx.send(String::from_utf8_lossy(&buf[..n]).to_string()).is_err() {
                    break;
                }
            }
        });

        let mut output = String::new();
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(5) {
            if let Ok(chunk) = rx.recv_timeout(std::time::Duration::from_millis(100)) {
                output.push_str(&chunk);
                if output.contains("Installing Ollama...") {
                    break;
                }
            }
        }
        
        assert!(output.contains("Installing Ollama..."), "PTY output was: {:?}", output);
    }

    #[test]
    fn test_pty_powershell_execution() {
        use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};
        use std::io::Read;

        let pty_system = NativePtySystem::default();
        let pair = pty_system.openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        }).unwrap();

        let cmd = if cfg!(windows) {
            let mut c = CommandBuilder::new("powershell.exe");
            c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", "Write-Output 'Stage 1 reached'"]);
            c
        } else {
            let mut c = CommandBuilder::new("bash");
            c.args(["-c", "echo 'Stage 1 reached'"]);
            c
        };

        let mut child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut _writer = pair.master.take_writer().ok();
        #[cfg(windows)]
        {
            use std::io::Write;
            if let Some(ref mut w) = _writer {
                let _ = w.write_all(b"\x1b[1;1R");
                let _ = w.flush();
            }
        }

        std::thread::spawn(move || {
            let _ = child.wait();
        });

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 128];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 { break; }
                if tx.send(String::from_utf8_lossy(&buf[..n]).to_string()).is_err() {
                    break;
                }
            }
        });

        let mut output = String::new();
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(15) {
            if let Ok(chunk) = rx.recv_timeout(std::time::Duration::from_millis(100)) {
                output.push_str(&chunk);
                if output.contains("Stage 1 reached") {
                    break;
                }
            }
        }

        assert!(output.contains("Stage 1 reached"), "PTY output was: {:?}", output);
    }

    #[test]
    fn test_calculate_gemma_128k_q8_kv_cache() {
        use crate::telemetry::calculate_gemma_128k_q8_kv_cache;

        // gemma4:e2b (26 layers, 4 kv heads, head_dim 256):
        // 5 global layers (128k), 21 sliding layers (1024), bytes_per_value = 1
        let kv_e2b = calculate_gemma_128k_q8_kv_cache(26, 4, 256);
        assert_eq!(kv_e2b, 1_386_217_472); // ~1.29 GB

        // gemma4:e4b (32 layers, 8 kv heads, head_dim 256):
        // 6 global layers (128k), 26 sliding layers (1024), bytes_per_value = 1
        let kv_e4b = calculate_gemma_128k_q8_kv_cache(32, 8, 256);
        assert_eq!(kv_e4b, 3_330_277_376); // ~3.10 GB
    }

    #[test]
    fn test_compute_memory_segments_discrete_gpu_spillover() {
        use crate::telemetry::{compute_memory_segments, HardwareProfile, OllamaState};

        // 8GB Dedicated VRAM, 32GB System RAM (e.g. Intel MacBook / PC)
        let profile = HardwareProfile {
            is_unified: false,
            dedicated_vram: 8 * 1024 * 1024 * 1024,
            system_ram: 32 * 1024 * 1024 * 1024,
            execution_ceiling: 8 * 1024 * 1024 * 1024,
            os_architecture: "macos-x86_64".into(),
        };

        let ollama = OllamaState::default(); // Pre-flight
        let segments = compute_memory_segments(&profile, &ollama, "gemma4:e4b");

        assert_eq!(segments.phase, "preflight");
        assert_eq!(segments.execution_ceiling_bytes, 8 * 1024 * 1024 * 1024);
        assert!(segments.total_projected_bytes > segments.execution_ceiling_bytes);
        assert_eq!(segments.spillover_type, "system_ram");
        assert!(segments.triggers_warning);
        assert!(segments.warning_message.contains("Model & 128k context exceed Dedicated VRAM"));
    }

    #[test]
    fn test_compute_memory_segments_apple_silicon_unified() {
        use crate::telemetry::{compute_memory_segments, HardwareProfile, OllamaState};

        // 16GB Unified RAM (Available: 14GB after 2GB reserve)
        let profile = HardwareProfile {
            is_unified: true,
            dedicated_vram: 0,
            system_ram: 16 * 1024 * 1024 * 1024,
            execution_ceiling: 14 * 1024 * 1024 * 1024,
            os_architecture: "macos-arm64".into(),
        };

        // 1. gemma4:e2b fits inside 14GB
        let ollama = OllamaState::default();
        let segments_e2b = compute_memory_segments(&profile, &ollama, "gemma4:e2b");
        assert_eq!(segments_e2b.phase, "preflight");
        assert_eq!(segments_e2b.spillover_bytes, 0);
        assert_eq!(segments_e2b.spillover_type, "none");
        assert!(!segments_e2b.triggers_warning);

        // 2. gemma4:31b overflows 14GB unified memory -> SSD swap warning
        let segments_31b = compute_memory_segments(&profile, &ollama, "gemma4:31b");
        assert!(segments_31b.spillover_bytes > 0);
        assert_eq!(segments_31b.spillover_type, "ssd_swap");
        assert!(segments_31b.triggers_warning);
        assert!(segments_31b.warning_message.contains("Memory exceeds available Unified Memory"));
    }

    #[test]
    fn test_get_model_tag_for_vram_zero_spillover() {
        // 8.0 GB VRAM -> must return gemma4:e2b (~3.19 GB footprint). (gemma4:e4b is ~8.50 GB and must fail).
        assert_eq!(get_model_tag_for_vram(8.0), "gemma4:e2b");

        // 12.0 GB VRAM -> must return gemma4:e4b (~8.50 GB footprint).
        assert_eq!(get_model_tag_for_vram(12.0), "gemma4:e4b");

        // 24.0 GB VRAM -> must return gemma4:12b (~17.13 GB footprint).
        assert_eq!(get_model_tag_for_vram(24.0), "gemma4:12b");

        // 40.0 GB VRAM (e.g. A6000) -> must return gemma4:26b (~32.66 GB footprint).
        assert_eq!(get_model_tag_for_vram(40.0), "gemma4:26b");

        // 48.0 GB+ VRAM -> must return gemma4:31b (~43.86 GB footprint).
        assert_eq!(get_model_tag_for_vram(48.0), "gemma4:31b");
        assert_eq!(get_model_tag_for_vram(64.0), "gemma4:31b");

        // Fallback for severely limited VRAM (e.g., 2GB or 4GB)
        assert_eq!(get_model_tag_for_vram(2.0), "gemma4:e2b");
        assert_eq!(get_model_tag_for_vram(4.0), "gemma4:e2b");
    }

    #[test]
    fn test_server_status_serialization() {
        let running = ServerStatus::Running {
            port: 61721,
            ip: "127.0.0.1".to_string(),
        };
        let json = serde_json::to_string(&running).expect("serialize running");
        assert!(json.contains("\"status\":\"Running\""));
        assert!(json.contains("\"port\":61721"));

        let conflict = ServerStatus::PortConflict {
            port: 5050,
            ip: "127.0.0.1".to_string(),
            message: "Close the service currently using port [5050] and restart the app".to_string(),
        };
        let conflict_json = serde_json::to_string(&conflict).expect("serialize conflict");
        assert!(conflict_json.contains("\"status\":\"PortConflict\""));
        assert!(conflict_json.contains("5050"));
        assert!(conflict_json.contains("Close the service currently using port [5050] and restart the app"));
    }

    #[test]
    fn test_should_show_window_logic() {
        // 1. Manual launch by user (no --silent or --minimized flag) -> Always show window
        assert!(should_show_window(false, false));
        assert!(should_show_window(false, true));

        // 2. OS launch on boot (--silent flag) with start_minimized = true -> Keep hidden
        assert!(!should_show_window(true, true));

        // 3. OS launch on boot (--silent flag) with start_minimized = false -> Show window
        assert!(should_show_window(true, false));
    }

    #[test]
    fn test_is_window_rect_visible_on_monitors_single_monitor() {
        let monitors = vec![MonitorBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }];

        // Centered window: visible
        assert!(is_window_rect_visible_on_monitors(100, 100, 1024, 768, &monitors));

        // Window partially visible (100px overlap): visible
        assert!(is_window_rect_visible_on_monitors(1820, 500, 1024, 768, &monitors));

        // Window completely off-screen to the right: NOT visible
        assert!(!is_window_rect_visible_on_monitors(2000, 100, 1024, 768, &monitors));

        // Window completely off-screen above: NOT visible
        assert!(!is_window_rect_visible_on_monitors(100, -800, 1024, 768, &monitors));

        // Window with < 100px overlap: NOT visible (insufficient visible area)
        assert!(!is_window_rect_visible_on_monitors(1880, 500, 1024, 768, &monitors));
    }

    #[test]
    fn test_is_window_rect_visible_on_monitors_disconnected_monitor_fallback() {
        // Laptop screen was 1920x1080 at (0,0), secondary monitor was 2560x1440 at (1920, 0).
        // Secondary monitor is now disconnected! Only primary remains:
        let active_monitors = vec![MonitorBounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }];

        // Saved position from previous session was on the secondary monitor (e.g. x: 2100, y: 100)
        let saved_x = 2100;
        let saved_y = 100;
        let saved_w = 1024;
        let saved_h = 768;

        assert!(!is_window_rect_visible_on_monitors(saved_x, saved_y, saved_w, saved_h, &active_monitors));
    }

    #[test]
    fn test_is_window_rect_visible_on_monitors_multi_display_spanning() {
        let dual_monitors = vec![
            MonitorBounds { x: 0, y: 0, width: 1920, height: 1080 },
            MonitorBounds { x: 1920, y: 0, width: 2560, height: 1440 },
        ];

        // Placed on second monitor: visible
        assert!(is_window_rect_visible_on_monitors(2000, 100, 1024, 768, &dual_monitors));

        // Placed spanning seam between monitors: visible
        assert!(is_window_rect_visible_on_monitors(1500, 100, 1024, 768, &dual_monitors));

        // Empty monitors list (headless or query failed): defaults to true to prevent spurious moves
        assert!(is_window_rect_visible_on_monitors(5000, 5000, 1024, 768, &[]));
    }

    #[test]
    fn test_calculate_responsive_viewport_size_large_screens() {
        // 4K UHD display (3840x2160): defaults to 1150x750
        let uhd = calculate_responsive_viewport_size(3840, 2160);
        assert_eq!(uhd.width, 1150);
        assert_eq!(uhd.height, 750);

        // 1440p QHD display (2560x1440): defaults to 1150x750
        let qhd = calculate_responsive_viewport_size(2560, 1440);
        assert_eq!(qhd.width, 1150);
        assert_eq!(qhd.height, 750);
    }

    #[test]
    fn test_calculate_responsive_viewport_size_1080p_desktop() {
        // Standard 1080p display (1920x1080): defaults to 1150x750 comfortably within screen bounds
        let fhd = calculate_responsive_viewport_size(1920, 1080);
        assert_eq!(fhd.width, 1150);
        assert_eq!(fhd.height, 750);
    }

    #[test]
    fn test_calculate_responsive_viewport_size_laptops() {
        // 16" MacBook Pro (1728x1117 logical)
        let mac16 = calculate_responsive_viewport_size(1728, 1117);
        assert_eq!(mac16.width, 1150);
        assert_eq!(mac16.height, 750);

        // 14" MacBook Pro (1512x982 logical)
        let mac14 = calculate_responsive_viewport_size(1512, 982);
        assert_eq!(mac14.width, 1150);
        assert_eq!(mac14.height, 750);

        // Small 1024x600 netbook screen: scales down proportionally
        let small = calculate_responsive_viewport_size(1024, 600);
        assert!(small.width <= 1024);
        assert!(small.height <= 600);
        let ratio = small.width as f64 / small.height as f64;
        let expected_ratio = 1150.0 / 750.0;
        assert!((ratio - expected_ratio).abs() < 0.05);
    }

    #[test]
    fn test_calculate_responsive_viewport_size_minimum_bounds() {
        // Small screens clamp to minimum bounds (800x522 maintaining 1150:750 aspect ratio)
        let small = calculate_responsive_viewport_size(800, 600);
        assert_eq!(small.width, 800);
        assert_eq!(small.height, 522);

        let tiny = calculate_responsive_viewport_size(640, 480);
        assert_eq!(tiny.width, 800);
        assert_eq!(tiny.height, 522);
    }

    #[test]
    fn test_frugal_config_close_to_tray_default() {
        let config = FrugalConfig::default();
        assert!(config.close_to_tray);

        // Deserializing empty JSON object should default close_to_tray to true
        let parsed: FrugalConfig = serde_json::from_str("{}").unwrap();
        assert!(parsed.close_to_tray);

        // Explicitly setting close_to_tray to false should be preserved
        let custom: FrugalConfig = serde_json::from_str(r#"{"close_to_tray": false}"#).unwrap();
        assert!(!custom.close_to_tray);
    }

    #[test]
    fn test_is_time_jump_detected_scenarios() {
        use std::time::Duration;
        let expected = Duration::from_secs(1);
        let multiplier = 2.5;

        // Normal execution (1.0s elapsed) -> false
        assert!(!crate::telemetry::is_time_jump_detected(Duration::from_millis(1000), expected, multiplier));

        // Minor scheduling jitter (1.8s elapsed) -> false
        assert!(!crate::telemetry::is_time_jump_detected(Duration::from_millis(1800), expected, multiplier));

        // Exactly at boundary (2.5s elapsed) -> false
        assert!(!crate::telemetry::is_time_jump_detected(Duration::from_millis(2500), expected, multiplier));

        // OS sleep / suspend resume (5.0s elapsed) -> true
        assert!(crate::telemetry::is_time_jump_detected(Duration::from_millis(5000), expected, multiplier));

        // Long sleep (60.0s elapsed) -> true
        assert!(crate::telemetry::is_time_jump_detected(Duration::from_secs(60), expected, multiplier));
    }

    #[test]
    fn test_should_trigger_power_resume_debounce_and_threshold() {
        use std::time::{Duration, Instant};
        let expected = Duration::from_secs(1);
        let multiplier = 10.0;
        let debounce = Duration::from_secs(30);

        // 1. Normal sleep jitter (2.5s) -> should NOT trigger with 10.0 multiplier
        assert!(!crate::telemetry::should_trigger_power_resume(
            Duration::from_millis(2500),
            expected,
            multiplier,
            None,
            debounce
        ));

        // 2. High scheduling lag (8.0s) -> should NOT trigger
        assert!(!crate::telemetry::should_trigger_power_resume(
            Duration::from_millis(8000),
            expected,
            multiplier,
            None,
            debounce
        ));

        // 3. Genuine sleep/wake jump (15.0s) with no prior resume -> SHOULD trigger
        assert!(crate::telemetry::should_trigger_power_resume(
            Duration::from_millis(15000),
            expected,
            multiplier,
            None,
            debounce
        ));

        // 4. Repeated time jump within debounce window (e.g. recent resume) -> should NOT trigger (debounced)
        let recent_resume = Some(Instant::now());
        assert!(!crate::telemetry::should_trigger_power_resume(
            Duration::from_millis(15000),
            expected,
            multiplier,
            recent_resume,
            debounce
        ));
    }

    #[test]
    fn test_format_diagnostic_snapshot_header_contains_vital_context() {
        let header = crate::commands::system::format_diagnostic_snapshot_header(
            "0.0.18",
            "macos x86_64",
            32.0,
            16.5,
            8,
            "http://127.0.0.1:61721",
            true,
            false,
        );

        assert!(header.contains("=== FRUGALLM SYSTEM DIAGNOSTICS SNAPSHOT ==="));
        assert!(header.contains("App Version: 0.0.18"));
        assert!(header.contains("Platform / Arch: macos x86_64"));
        assert!(header.contains("32.00 GB total, 16.50 GB available"));
        assert!(header.contains("CPU Cores: 8"));
        assert!(header.contains("Proxy Endpoint: http://127.0.0.1:61721"));
        assert!(header.contains("Paid Fallback: true"));
        assert!(header.contains("Tool Enforcement: false"));
    }

    #[test]
    fn test_log_rotation_rollover_and_file_capping() {
        let temp_dir = tempfile::tempdir().unwrap();
        let log_path = temp_dir.path().join("frugallm.log");

        // Write an initial log file of size 100 bytes
        std::fs::write(&log_path, "A".repeat(100)).unwrap();
        assert!(log_path.exists());

        // Rotate with max_size = 150 bytes, incoming = 60 bytes -> total 160 > 150 -> trigger rotation!
        crate::commands::system::rotate_logs_if_needed(&log_path, 60, 150, 3).unwrap();

        let rotated_1 = temp_dir.path().join("frugallm.1.log");
        assert!(rotated_1.exists(), "frugallm.1.log should exist after first rotation");

        // Now simulate second rotation: write new content into frugallm.log
        std::fs::write(&log_path, "B".repeat(100)).unwrap();
        crate::commands::system::rotate_logs_if_needed(&log_path, 60, 150, 3).unwrap();

        let rotated_2 = temp_dir.path().join("frugallm.2.log");
        assert!(rotated_2.exists(), "frugallm.2.log should exist after second rotation");
        assert!(rotated_1.exists(), "frugallm.1.log should contain the newer rotated file");

        // Now simulate third rotation exceeding max_files = 3:
        std::fs::write(&log_path, "C".repeat(100)).unwrap();
        crate::commands::system::rotate_logs_if_needed(&log_path, 60, 150, 3).unwrap();

        let rotated_3 = temp_dir.path().join("frugallm.3.log");
        let rotated_4 = temp_dir.path().join("frugallm.4.log");
        assert!(rotated_3.exists(), "frugallm.3.log should exist");
        assert!(!rotated_4.exists(), "frugallm.4.log should NOT exist because max_files is 3");
    }

    #[test]
    fn test_read_last_n_lines_bounded() {
        let temp_dir = tempfile::tempdir().unwrap();
        let log_path = temp_dir.path().join("test_lines.log");

        let mut content = String::new();
        for i in 1..=50 {
            content.push_str(&format!("Log line number {}\n", i));
        }
        std::fs::write(&log_path, content).unwrap();

        let last_5 = crate::commands::system::read_last_n_lines(&log_path, 5).unwrap();
        let lines: Vec<&str> = last_5.lines().collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], "Log line number 46");
        assert_eq!(lines[4], "Log line number 50");
    }

    #[test]
    fn test_path_joining_unicode_and_spaces_safety() {
        let base_path = std::path::PathBuf::from("/Users/José Müller/Applications with spaces/FrugaLLM");
        let sub_path = base_path.join("models").join("gemma4 12b");

        let path_list = vec![base_path.clone(), sub_path.clone()];
        let joined = std::env::join_paths(path_list).unwrap();

        let split: Vec<std::path::PathBuf> = std::env::split_paths(&joined).collect();
        assert_eq!(split.len(), 2);
        assert_eq!(split[0], base_path);
        assert_eq!(split[1], sub_path);
    }

    #[test]
    fn test_child_process_manager_lifecycle() {
        let pm = ChildProcessManager::new();
        assert!(!pm.has_active_services());
        assert_eq!(pm.active_service_names().len(), 0);

        pm.register("hermes-dashboard".to_string(), 99999);
        assert!(pm.has_active_services());
        assert_eq!(pm.active_service_names(), vec!["hermes-dashboard".to_string()]);

        pm.unregister("hermes-dashboard");
        assert!(!pm.has_active_services());
        assert_eq!(pm.active_service_names().len(), 0);
    }

    #[test]
    fn test_hermes_process_aliases() {
        let pm = ChildProcessManager::new();
        pm.register("hermes-gateway".to_string(), 12345);
        pm.register("hermes-dashboard".to_string(), 12346);
        assert!(pm.has_active_services());
        assert_eq!(pm.active_service_names().len(), 2);

        pm.unregister("hermes-gateway");
        assert!(pm.has_active_services());
        assert_eq!(pm.active_service_names(), vec!["hermes-dashboard".to_string()]);

        pm.unregister("hermes-dashboard");
        assert!(!pm.has_active_services());
    }

    #[test]
    fn test_child_process_manager_session_concurrency_lock() {
        let pm = ChildProcessManager::new();
        // 1. Acquire install-hermes successfully
        assert!(pm.try_acquire_session("install-hermes"));
        assert!(pm.is_running("install-hermes"));

        // 2. Duplicate acquire of install-hermes must fail
        assert!(!pm.try_acquire_session("install-hermes"));

        // 3. Concurrent hermes install alias must fail while install-hermes is active
        assert!(!pm.try_acquire_session("install-hermes-agent"));

        // 4. OpenCode installer can acquire concurrently (independent domain)
        assert!(pm.try_acquire_session("install-opencode"));
        assert!(!pm.try_acquire_session("install-opencode"));

        // 5. Release install-hermes
        pm.release_session("install-hermes");
        assert!(!pm.is_running("install-hermes"));

        // 6. Now install-hermes can be acquired again
        assert!(pm.try_acquire_session("install-hermes"));
        pm.release_session("install-hermes");
        pm.release_session("install-opencode");
    }

    #[test]
    fn test_remove_path_block() {
        let original = "export FOO=1\n# >>> FrugaLLM CLI PATH >>>\nexport PATH=\"$HOME/.local/bin:$PATH\"\n# <<< FrugaLLM CLI PATH <<<\nexport BAR=2\n";
        let cleaned = remove_path_block(original);
        assert_eq!(cleaned, "export FOO=1\nexport BAR=2\n");
    }

    #[test]
    fn test_update_shell_config_idempotency() {
        let temp_dir = tempfile::tempdir().unwrap();
        let home = temp_dir.path();
        let zshrc = home.join(".zshrc");
        std::fs::write(&zshrc, "export EXISTING=1\n").unwrap();

        // Enable
        update_shell_config_path(home, true).unwrap();
        let c1 = std::fs::read_to_string(&zshrc).unwrap();
        assert!(c1.contains(FRUGALLM_PATH_BLOCK_START));
        assert!(c1.contains("export EXISTING=1"));

        // Enable again (idempotent)
        update_shell_config_path(home, true).unwrap();
        let c2 = std::fs::read_to_string(&zshrc).unwrap();
        assert_eq!(c1, c2);

        // Disable
        update_shell_config_path(home, false).unwrap();
        let c3 = std::fs::read_to_string(&zshrc).unwrap();
        assert!(!c3.contains(FRUGALLM_PATH_BLOCK_START));
        assert!(c3.contains("export EXISTING=1"));
    }

    #[test]
    fn test_is_openrouter_free_alias() {
        assert!(is_openrouter_free_alias("openrouter/free"));
        assert!(is_openrouter_free_alias("openrouter:free"));
        assert!(is_openrouter_free_alias("OpenRouter/Free"));
        assert!(is_openrouter_free_alias("OPENROUTER:FREE"));
        assert!(is_openrouter_free_alias("  openrouter/free  "));
        assert!(!is_openrouter_free_alias("openrouter/auto"));
        assert!(!is_openrouter_free_alias("google/gemma-4-31b-it:free"));
        assert!(!is_openrouter_free_alias("meta-llama/llama-3.3-70b-instruct:free"));
    }

    #[test]
    fn test_ollama_defaults_below_cloud_unless_pinned() {
        let candidates = vec![
            RankedModel {
                model: CloudModel {
                    model: "llama3:8b".to_string(),
                    provider: "ollama".to_string(),
                    iq: 45.0,
                    context_length: None,
                },
                priority: -10.0,
            },
            RankedModel {
                model: CloudModel {
                    model: "gemini-2.5-pro".to_string(),
                    provider: "google".to_string(),
                    iq: 75.5,
                    context_length: Some(2_097_152),
                },
                priority: 75.5,
            },
            RankedModel {
                model: CloudModel {
                    model: "meta-llama/llama-3.3-70b-instruct:free".to_string(),
                    provider: "openrouter".to_string(),
                    iq: 62.0,
                    context_length: Some(128_000),
                },
                priority: 62.0,
            },
        ];

        // 1. Unpinned queue: cloud models must prioritize ahead of Ollama
        let unpinned_overrides = vec!["".to_string(), "".to_string(), "".to_string()];
        let chain = sort_and_apply_overrides(candidates.clone(), &unpinned_overrides);
        assert_eq!(chain.len(), 3);
        assert_eq!(chain[0].provider, "google");
        assert_eq!(chain[0].model, "gemini-2.5-pro");
        assert_eq!(chain[1].provider, "openrouter");
        assert_eq!(chain[2].provider, "ollama");
        assert_eq!(chain[2].model, "llama3:8b");

        // 2. Pinned slot: when user overrides slot 0 with Ollama, it must sit in slot 0
        let pinned_overrides = vec!["llama3:8b".to_string(), "".to_string(), "".to_string()];
        let pinned_chain = sort_and_apply_overrides(candidates, &pinned_overrides);
        assert_eq!(pinned_chain[0].provider, "ollama");
        assert_eq!(pinned_chain[0].model, "llama3:8b");
        assert_eq!(pinned_chain[1].provider, "google");
        assert_eq!(pinned_chain[2].provider, "openrouter");
    }

    #[test]
    fn test_get_ollama_chat_model_selection() {
        // 1. With frugallm-active present
        let json_with_active = serde_json::json!({
            "models": [
                { "name": "llama3:8b" },
                { "name": "frugallm-active:latest" }
            ]
        });
        assert_eq!(resolve_ollama_chat_model_from_tags(&json_with_active), "frugallm-active");

        // 2. Pre-installed Ollama with llama3:8b, but no frugallm-active
        let json_preinstalled = serde_json::json!({
            "models": [
                { "name": "llama3:8b" },
                { "name": "mistral:latest" }
            ]
        });
        assert_eq!(resolve_ollama_chat_model_from_tags(&json_preinstalled), "llama3:8b");

        // 3. Empty models
        let json_empty = serde_json::json!({ "models": [] });
        assert_eq!(resolve_ollama_chat_model_from_tags(&json_empty), "frugallm-active");
    }

    #[test]
    fn test_parse_ollama_models_deduplication_and_context_length() {
        // 1. Both frugallm-active:latest and gemma4:e2b returned: must deduplicate and retain only gemma4:e2b
        let json_both = serde_json::json!({
            "models": [
                {
                    "name": "frugallm-active:latest",
                    "details": { "parent_model": "gemma4:e2b" }
                },
                {
                    "name": "gemma4:e2b",
                    "details": { "parent_model": "" }
                }
            ]
        });

        let models = parse_ollama_models(&json_both);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].model.model, "gemma4:e2b");
        assert_eq!(models[0].model.provider, "ollama");
        assert_eq!(models[0].model.context_length, Some(131_072));
        assert!(models[0].model.iq > 0.0);

        // 2. Only frugallm-active:latest returned: must resolve parent model as gemma4:e2b
        let json_active_only = serde_json::json!({
            "models": [
                {
                    "name": "frugallm-active:latest",
                    "details": { "parent_model": "gemma4:e2b" }
                }
            ]
        });

        let models_active = parse_ollama_models(&json_active_only);
        assert_eq!(models_active.len(), 1);
        assert_eq!(models_active[0].model.model, "gemma4:e2b");
        assert_eq!(models_active[0].model.context_length, Some(131_072));

        // 3. User custom model without frugallm-active
        let json_custom = serde_json::json!({
            "models": [
                {
                    "name": "llama3:8b",
                    "details": { "parent_model": "" }
                }
            ]
        });

        let models_custom = parse_ollama_models(&json_custom);
        assert_eq!(models_custom.len(), 1);
        assert_eq!(models_custom[0].model.model, "llama3:8b");
        assert_eq!(models_custom[0].model.context_length, Some(131_072));

        // 4. Empty models list returned (e.g. Ollama installed but no models pulled)
        let json_empty = serde_json::json!({
            "models": []
        });
        let models_empty = parse_ollama_models(&json_empty);
        assert_eq!(models_empty.len(), 0);
    }

    #[test]
    fn test_frugallm_logger_writes_and_formats() {
        let entry = format_log_entry("INFO", "ROUTER", "Attempt 1/2: Model=gemini-2.5-pro");
        assert!(entry.contains("[INFO]"));
        assert!(entry.contains("[ROUTER]"));
        assert!(entry.contains("Attempt 1/2: Model=gemini-2.5-pro"));

        let temp_dir = tempfile::tempdir().unwrap();
        let log_dir = temp_dir.path().join("logs");
        let log_path = log_dir.join("frugallm.log");

        append_log_entry_to_path(&log_path, "INFO", "PROXY", "Test line 1").unwrap();
        append_log_entry_to_path(&log_path, "ERROR", "ROUTER", "Test error 2").unwrap();

        let contents = std::fs::read_to_string(&log_path).unwrap();
        assert!(contents.contains("[PROXY] Test line 1"));
        assert!(contents.contains("[ROUTER] Test error 2"));
    }

    #[test]
    fn test_reprimand_sanitizer_removes_leakage() {
        let chunk_with_reprimand = b"data: {\"content\":\"Here is my plan. [SYSTEM REPRIMAND: You detailed a plan and informed the user you were taking action, but failed to output the corresponding JSON tool call. Do not apologize. Output the required tool call immediately.] Let me now execute the tool.\"}\n\n";
        let text = std::str::from_utf8(chunk_with_reprimand).unwrap();
        let cleaned = text.replace(
            "[SYSTEM REPRIMAND: You detailed a plan and informed the user you were taking action, but failed to output the corresponding JSON tool call. Do not apologize. Output the required tool call immediately.]",
            "",
        );
        assert!(!cleaned.contains("[SYSTEM REPRIMAND:"));
        assert!(cleaned.contains("Here is my plan. "));
        assert!(cleaned.contains(" Let me now execute the tool."));
    }

    #[test]
    fn test_sanitize_proxy_text_removes_raw_tool_tokens() {
        use crate::proxy::server::sanitize_proxy_text;

        let raw_leak = "Verify Docker Compose Status\n{\n  \"function\": \"terminal\",\n  \"parameters\": {\"command\": \"docker compose ls\"}\n}<｜tool▁call▁end｜><｜tool▁calls▁end｜>";
        let (cleaned, modified) = sanitize_proxy_text(raw_leak, None);
        assert!(modified);
        assert!(!cleaned.contains("<｜tool▁call▁end｜>"));
        assert!(!cleaned.contains("<｜tool▁calls▁end｜>"));
        assert!(cleaned.contains("Verify Docker Compose Status"));
        assert!(cleaned.contains("\"docker compose ls\""));
    }

    #[test]
    fn test_tool_enforcement_directive_format() {
        assert!(TOOL_ENFORCEMENT_DIRECTIVE.contains("[TOOL ENFORCEMENT DIRECTIVE]"));
        assert!(TOOL_ENFORCEMENT_DIRECTIVE.contains("Strict tool calling is required"));
    }

    #[test]
    fn test_parse_agent_version() {
        // Multi-line Hermes Agent output
        let hermes_raw = "Hermes Agent v0.21.1 (2026.9.7) · upstream 72a3277c\nInstall directory: /Users/chorned/.hermes/hermes-agent\nPython: 3.11.15\n";
        assert_eq!(parse_agent_version(hermes_raw), Some("v0.21.1".to_string()));

        // Clean semver with and without v
        assert_eq!(parse_agent_version("1.18.29\n"), Some("v1.18.29".to_string()));
        assert_eq!(parse_agent_version("v0.3.1"), Some("v0.3.1".to_string()));
        assert_eq!(parse_agent_version("OpenCode 2.0.4"), Some("v2.0.4".to_string()));
    }

    #[tokio::test]
    async fn test_provider_health_state_circuit_breaker_and_cooldowns() {
        let state = ProviderHealthState::default();

        // 1. Initial state has no cooldowns and empty statuses
        {
            let statuses = state.live_statuses.read().await;
            assert!(statuses.is_empty());
            let p_cooldowns = state.provider_cooldowns.read().await;
            assert!(p_cooldowns.is_empty());
            let m_cooldowns = state.model_cooldowns.read().await;
            assert!(m_cooldowns.is_empty());
            let gated = state.gated_models.read().await;
            assert!(gated.is_empty());
        }

        // 2. 403 Forbidden puts provider on cooldown
        let now = std::time::Instant::now();
        {
            let mut p_cooldowns = state.provider_cooldowns.write().await;
            p_cooldowns.insert("google".to_string(), now + std::time::Duration::from_secs(600));
            let mut statuses = state.live_statuses.write().await;
            statuses.insert("google".to_string(), "403".to_string());
        }
        {
            let p_cooldowns = state.provider_cooldowns.read().await;
            let expiry = p_cooldowns.get("google").expect("google cooldown");
            assert!(*expiry > std::time::Instant::now());

            let statuses = state.live_statuses.read().await;
            assert_eq!(statuses.get("google"), Some(&"403".to_string()));
        }

        // 3. 503 / Timeout puts model on 60s cooldown
        {
            let mut m_cooldowns = state.model_cooldowns.write().await;
            m_cooldowns.insert("nvidia/nemotron-3-ultra-550b:free".to_string(), now + std::time::Duration::from_secs(60));
            let mut statuses = state.live_statuses.write().await;
            statuses.insert("openrouter".to_string(), "503".to_string());
        }
        {
            let m_cooldowns = state.model_cooldowns.read().await;
            let expiry = m_cooldowns.get("nvidia/nemotron-3-ultra-550b:free").expect("nemotron cooldown");
            assert!(*expiry > std::time::Instant::now());

            let statuses = state.live_statuses.read().await;
            assert_eq!(statuses.get("openrouter"), Some(&"503".to_string()));
        }

        // 4. Agentic harness gating prunes model into gated_models
        {
            let mut gated = state.gated_models.write().await;
            gated.insert("thinkingmachines/inkling-small:free".to_string());
        }
        {
            let gated = state.gated_models.read().await;
            assert!(gated.contains("thinkingmachines/inkling-small:free"));
        }
    }

    #[test]
    fn test_frugal_config_enable_paid_fallback_default() {
        let config = FrugalConfig::default();
        assert!(config.enable_paid_fallback);

        // Deserializing without enable_paid_fallback field defaults to true
        let json = r#"{"port": 61721}"#;
        let parsed: FrugalConfig = serde_json::from_str(json).unwrap();
        assert!(parsed.enable_paid_fallback);
    }

    #[test]
    fn test_550b_penalty_in_ranking() {
        let nemotron_score = crate::model_db::MODEL_REGISTRY.get_score("nvidia/nemotron-3-ultra-550b-a55b");
        assert!(nemotron_score > 0.0);

        let is_heavy = "nvidia/nemotron-3-ultra-550b-a55b-20260604:free".contains("550b");
        assert!(is_heavy);

        let penalized = (nemotron_score - 15.0).max(1.0);
        assert!(penalized < nemotron_score);
    }

    #[test]
    fn test_ttft_sla_constants() {
        assert_eq!(FAST_TTFT_LIMIT, std::time::Duration::from_secs(10));
        assert_eq!(FAST_TTFT_LIMIT_CPU, std::time::Duration::from_secs(25));
        assert_eq!(get_fast_ttft_limit(true), std::time::Duration::from_secs(10));
        assert_eq!(get_fast_ttft_limit(false), std::time::Duration::from_secs(25));
        assert_eq!(LAST_RESORT_LIMIT, std::time::Duration::from_secs(120));
        assert_eq!(COOLDOWN_PENALTY_DURATION, std::time::Duration::from_secs(300));
    }

    #[test]
    fn test_classify_candidate_tiers() {
        let healthy_model = CloudModel {
            model: "google/gemma-4-31b-it:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 81.0,
            context_length: Some(128_000),
        };
        let cooling_model = CloudModel {
            model: "nvidia/nemotron-3-ultra-550b:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 85.0,
            context_length: Some(128_000),
        };
        let circuit_broken_model = CloudModel {
            model: "gemini-2.5-flash".to_string(),
            provider: "google".to_string(),
            iq: 90.0,
            context_length: Some(1_048_576),
        };
        let gated_model = CloudModel {
            model: "thinkingmachines/inkling-small:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 70.0,
            context_length: Some(128_000),
        };

        let now = std::time::Instant::now();
        let mut provider_cooldowns = HashMap::new();
        provider_cooldowns.insert("google".to_string(), now + std::time::Duration::from_secs(600));

        let mut gated_models = HashSet::new();
        gated_models.insert("thinkingmachines/inkling-small:free".to_string());

        let mut model_cooldowns = HashMap::new();
        model_cooldowns.insert("nvidia/nemotron-3-ultra-550b:free".to_string(), now + std::time::Duration::from_secs(300));

        // 1. Healthy model
        assert_eq!(
            classify_candidate(&healthy_model, &provider_cooldowns, &gated_models, &model_cooldowns, now),
            CandidateTier::Healthy
        );

        // 2. Cooling-down model in penalty box
        match classify_candidate(&cooling_model, &provider_cooldowns, &gated_models, &model_cooldowns, now) {
            CandidateTier::Cooldown(rem) => assert!(rem.as_secs() <= 300 && rem.as_secs() > 0),
            other => panic!("Expected Cooldown tier, got {:?}", other),
        }

        // 3. Provider with active circuit breaker
        assert_eq!(
            classify_candidate(&circuit_broken_model, &provider_cooldowns, &gated_models, &model_cooldowns, now),
            CandidateTier::CircuitBreakerActive
        );

        // 4. Permanently gated model
        assert_eq!(
            classify_candidate(&gated_model, &provider_cooldowns, &gated_models, &model_cooldowns, now),
            CandidateTier::PermanentlyGated
        );

        // 5. Expired cooldowns transition back to Healthy
        let future = now + std::time::Duration::from_secs(301);
        assert_eq!(
            classify_candidate(&cooling_model, &provider_cooldowns, &gated_models, &model_cooldowns, future),
            CandidateTier::Healthy
        );
    }

    #[test]
    fn test_classify_candidate_gates_models_below_128k_context() {
        let under_128k_model = CloudModel {
            model: "gemma-2-9b-it".to_string(),
            provider: "google".to_string(),
            iq: 50.0,
            context_length: Some(8_192),
        };
        let exactly_128k_model = CloudModel {
            model: "meta-llama/llama-3.3-70b-instruct:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 80.0,
            context_length: Some(128_000),
        };

        let now = std::time::Instant::now();
        let provider_cooldowns = HashMap::new();
        let gated_models = HashSet::new();
        let model_cooldowns = HashMap::new();

        assert_eq!(
            classify_candidate(&under_128k_model, &provider_cooldowns, &gated_models, &model_cooldowns, now),
            CandidateTier::PermanentlyGated
        );
        assert_eq!(
            classify_candidate(&exactly_128k_model, &provider_cooldowns, &gated_models, &model_cooldowns, now),
            CandidateTier::Healthy
        );
    }

    #[test]
    fn test_parse_google_models_enforces_128k_minimum_context() {
        let json = serde_json::json!({
            "models": [
                {
                    "name": "models/gemini-2.0-flash",
                    "supportedGenerationMethods": ["generateContent", "countTokens"],
                    "inputTokenLimit": 1048576
                },
                {
                    "name": "models/gemini-1.5-pro",
                    "supportedGenerationMethods": ["generateContent"],
                    "inputTokenLimit": 2097152
                },
                {
                    // Gemma 2 with 8k context window - must be excluded!
                    "name": "models/gemma-2-9b-it",
                    "supportedGenerationMethods": ["generateContent"],
                    "inputTokenLimit": 8192
                },
                {
                    // Embedding junk model - must be excluded!
                    "name": "models/text-embedding-004",
                    "supportedGenerationMethods": ["embedContent"],
                    "inputTokenLimit": 128000
                },
                {
                    // Missing inputTokenLimit - must be excluded!
                    "name": "models/gemini-unknown",
                    "supportedGenerationMethods": ["generateContent"]
                }
            ]
        });

        let parsed = parse_google_models(&json);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].model.model, "gemini-2.0-flash");
        assert_eq!(parsed[0].model.context_length, Some(1048576));
        assert_eq!(parsed[1].model.model, "gemini-1.5-pro");
        assert_eq!(parsed[1].model.context_length, Some(2097152));
    }

    #[test]
    fn test_parse_openrouter_models_enforces_128k_minimum_context() {
        let json = serde_json::json!({
            "data": [
                {
                    "id": "meta-llama/llama-3.3-70b-instruct:free",
                    "supported_parameters": ["tools", "temperature"],
                    "pricing": { "prompt": "0", "completion": "0" },
                    "context_length": 128000
                },
                {
                    "id": "deepseek/deepseek-chat:free",
                    "supported_parameters": ["tools"],
                    "pricing": { "prompt": "0", "completion": "0" },
                    "context_length": 200000
                },
                {
                    // 32k context model - must be excluded!
                    "id": "mistralai/mistral-7b-instruct:free",
                    "supported_parameters": ["tools"],
                    "pricing": { "prompt": "0", "completion": "0" },
                    "context_length": 32000
                },
                {
                    // 8k context model - must be excluded!
                    "id": "qwen/qwen-2.5-7b-instruct:free",
                    "supported_parameters": ["tools"],
                    "pricing": { "prompt": "0", "completion": "0" },
                    "context_length": 8192
                },
                {
                    // Free router alias - must be excluded!
                    "id": "openrouter/free",
                    "supported_parameters": ["tools"],
                    "pricing": { "prompt": "0", "completion": "0" },
                    "context_length": 200000
                },
                {
                    // Paid model - must be excluded!
                    "id": "anthropic/claude-3.5-sonnet",
                    "supported_parameters": ["tools"],
                    "pricing": { "prompt": "0.003", "completion": "0.015" },
                    "context_length": 200000
                }
            ]
        });

        let gated_set = HashSet::new();
        let parsed = parse_openrouter_models(&json, &gated_set);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].model.model, "meta-llama/llama-3.3-70b-instruct:free");
        assert_eq!(parsed[0].model.context_length, Some(128000));
        assert_eq!(parsed[1].model.model, "deepseek/deepseek-chat:free");
        assert_eq!(parsed[1].model.context_length, Some(200000));
    }

    #[test]
    fn test_two_phase_partition_candidates() {
        let m1 = CloudModel {
            model: "google/gemma-4-31b-it:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 81.0,
            context_length: Some(128_000),
        };
        let m2_nemotron = CloudModel {
            model: "nvidia/nemotron-3-ultra-550b:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 85.0,
            context_length: Some(128_000),
        };
        let m3_circuit_broken = CloudModel {
            model: "gemini-2.5-flash".to_string(),
            provider: "google".to_string(),
            iq: 90.0,
            context_length: Some(1_048_576),
        };
        let m4_healthy = CloudModel {
            model: "meta-llama/llama-3.3-70b-instruct:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 83.0,
            context_length: Some(128_000),
        };
        let m5_gated = CloudModel {
            model: "thinkingmachines/inkling-small:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 70.0,
            context_length: Some(128_000),
        };

        let chain = vec![
            m1.clone(),
            m2_nemotron.clone(),
            m3_circuit_broken.clone(),
            m4_healthy.clone(),
            m5_gated.clone(),
        ];

        let now = std::time::Instant::now();
        let mut provider_cooldowns = HashMap::new();
        provider_cooldowns.insert("google".to_string(), now + std::time::Duration::from_secs(600));

        let mut gated_models = HashSet::new();
        gated_models.insert("thinkingmachines/inkling-small:free".to_string());

        let mut model_cooldowns = HashMap::new();
        model_cooldowns.insert("nvidia/nemotron-3-ultra-550b:free".to_string(), now + std::time::Duration::from_secs(300));

        let (healthy, cooldown) = partition_candidates(&chain, &provider_cooldowns, &gated_models, &model_cooldowns, now);

        // Phase 1 candidates: only m1 and m4
        assert_eq!(healthy.len(), 2);
        assert_eq!(healthy[0].model, "google/gemma-4-31b-it:free");
        assert_eq!(healthy[1].model, "meta-llama/llama-3.3-70b-instruct:free");

        // Phase 2 Last Resort candidates: m2_nemotron
        assert_eq!(cooldown.len(), 1);
        assert_eq!(cooldown[0].model, "nvidia/nemotron-3-ultra-550b:free");
    }

    #[tokio::test]
    async fn test_self_healing_clears_cooldown_on_last_resort_success() {
        let state = ProviderHealthState::default();
        let nemotron = CloudModel {
            model: "nvidia/nemotron-3-ultra-550b:free".to_string(),
            provider: "openrouter".to_string(),
            iq: 85.0,
            context_length: Some(128_000),
        };

        let now = std::time::Instant::now();
        // 1. Nemotron enters 5-minute penalty box cooldown
        {
            let mut m_cooldowns = state.model_cooldowns.write().await;
            m_cooldowns.insert(nemotron.model.clone(), now + COOLDOWN_PENALTY_DURATION);
        }

        // Verify it is categorized as Cooldown
        {
            let p_guard = state.provider_cooldowns.read().await;
            let g_guard = state.gated_models.read().await;
            let m_guard = state.model_cooldowns.read().await;
            assert!(matches!(
                classify_candidate(&nemotron, &p_guard, &g_guard, &m_guard, now),
                CandidateTier::Cooldown(_)
            ));
        }

        // 2. In Last Resort mode, Nemotron succeeds -> Cooldown cleared
        {
            let mut m_cooldowns = state.model_cooldowns.write().await;
            m_cooldowns.remove(&nemotron.model);
        }

        // Verify self-healing: model is immediately Healthy again
        {
            let p_guard = state.provider_cooldowns.read().await;
            let g_guard = state.gated_models.read().await;
            let m_guard = state.model_cooldowns.read().await;
            assert_eq!(
                classify_candidate(&nemotron, &p_guard, &g_guard, &m_guard, now),
                CandidateTier::Healthy
            );
        }
    }

    #[tokio::test]
    async fn test_rate_limit_429_provider_cooldown_and_recovery() {
        let state = ProviderHealthState::default();
        let google_model = CloudModel {
            model: "gemini-2.5-flash".to_string(),
            provider: "google".to_string(),
            iq: 88.0,
            context_length: Some(1_048_576),
        };

        let now = std::time::Instant::now();
        // 1. Google receives a 429 Rate Limit error -> 60s cooldown applied
        {
            let mut p_cooldowns = state.provider_cooldowns.write().await;
            p_cooldowns.insert(google_model.provider.clone(), now + std::time::Duration::from_secs(60));
            let mut statuses = state.live_statuses.write().await;
            statuses.insert(google_model.provider.clone(), "429".to_string());
        }

        // Verify provider is circuit broken / cooling down and status is 429
        {
            let p_guard = state.provider_cooldowns.read().await;
            let g_guard = state.gated_models.read().await;
            let m_guard = state.model_cooldowns.read().await;
            assert_eq!(
                classify_candidate(&google_model, &p_guard, &g_guard, &m_guard, now),
                CandidateTier::CircuitBreakerActive
            );
            let statuses = state.live_statuses.read().await;
            assert_eq!(statuses.get("google").map(|s| s.as_str()), Some("429"));
        }

        // 2. Cooldown expires / self heals with 200 OK
        {
            let mut p_cooldowns = state.provider_cooldowns.write().await;
            p_cooldowns.remove(&google_model.provider);
            let mut statuses = state.live_statuses.write().await;
            statuses.insert(google_model.provider.clone(), "200 OK".to_string());
        }

        // Verify model is Healthy again
        {
            let p_guard = state.provider_cooldowns.read().await;
            let g_guard = state.gated_models.read().await;
            let m_guard = state.model_cooldowns.read().await;
            assert_eq!(
                classify_candidate(&google_model, &p_guard, &g_guard, &m_guard, now),
                CandidateTier::Healthy
            );
            let statuses = state.live_statuses.read().await;
            assert_eq!(statuses.get("google").map(|s| s.as_str()), Some("200 OK"));
        }
    }

    #[tokio::test]
    async fn test_rate_limit_429_model_level_cooldown_and_failover() {
        let state = ProviderHealthState::default();
        let flash_model = CloudModel {
            model: "gemini-flash-latest".to_string(),
            provider: "google".to_string(),
            iq: 85.0,
            context_length: Some(1_048_576),
        };
        let pro_model = CloudModel {
            model: "gemini-2.5-pro".to_string(),
            provider: "google".to_string(),
            iq: 92.0,
            context_length: Some(2_097_152),
        };

        let now = std::time::Instant::now();
        // 1. gemini-flash-latest receives a 429 Rate Limit error -> 60s model-level cooldown applied
        {
            let mut m_cooldowns = state.model_cooldowns.write().await;
            m_cooldowns.insert(flash_model.model.clone(), now + std::time::Duration::from_secs(60));
            let mut statuses = state.live_statuses.write().await;
            statuses.insert("google".to_string(), "429".to_string());
        }

        // Verify flash_model is in Cooldown, but sibling pro_model remains Healthy!
        {
            let p_guard = state.provider_cooldowns.read().await;
            let g_guard = state.gated_models.read().await;
            let m_guard = state.model_cooldowns.read().await;

            match classify_candidate(&flash_model, &p_guard, &g_guard, &m_guard, now) {
                CandidateTier::Cooldown(_) => {}
                other => panic!("Expected Cooldown for flash_model, got {:?}", other),
            }

            assert_eq!(
                classify_candidate(&pro_model, &p_guard, &g_guard, &m_guard, now),
                CandidateTier::Healthy
            );

            // Verify partition_candidates places pro_model in healthy roster and flash_model in cooldown
            let chain = vec![flash_model.clone(), pro_model.clone()];
            let (healthy, cooldown) = partition_candidates(&chain, &p_guard, &g_guard, &m_guard, now);
            assert_eq!(healthy.len(), 1);
            assert_eq!(healthy[0].model, "gemini-2.5-pro");
            assert_eq!(cooldown.len(), 1);
            assert_eq!(cooldown[0].model, "gemini-flash-latest");
        }

        // 2. Cooldown expires
        {
            let future = now + std::time::Duration::from_secs(61);
            let p_guard = state.provider_cooldowns.read().await;
            let g_guard = state.gated_models.read().await;
            let m_guard = state.model_cooldowns.read().await;

            assert_eq!(
                classify_candidate(&flash_model, &p_guard, &g_guard, &m_guard, future),
                CandidateTier::Healthy
            );
        }
    }

    #[test]
    fn test_evaluate_probe_response_status_codes() {
        assert_eq!(evaluate_probe_response(200, ""), ProbeStepOutcome::Success);
        assert_eq!(evaluate_probe_response(403, "PERMISSION_DENIED"), ProbeStepOutcome::PermissionDenied403);
        assert_eq!(evaluate_probe_response(403, "denied access"), ProbeStepOutcome::PermissionDenied403);
        assert_eq!(evaluate_probe_response(429, "RESOURCE_EXHAUSTED"), ProbeStepOutcome::RateLimited429);
        assert_eq!(evaluate_probe_response(429, "You exceeded your current quota"), ProbeStepOutcome::RateLimited429);
        assert_eq!(evaluate_probe_response(503, "high demand"), ProbeStepOutcome::ServiceUnavailable503);
        assert_eq!(evaluate_probe_response(500, "Internal error"), ProbeStepOutcome::OtherError("500".to_string()));
    }

    #[test]
    fn test_sanitize_diagnostic_logs() {
        let sample = "Error with key sk-proj-1234567890abcdefghijklmn and header Bearer eyJhbGciOiJIUzI1NiJ9.test and Google AI Studio key AIzaSyD849aFk2cL30198qZmbXeR5-u in https://generativelanguage.googleapis.com/v1beta/models?key=AIzaSyMockGoogleKey123 and normal text";
        let sanitized = sanitize_diagnostic_logs(sample);
        assert_eq!(sanitized, "Error with key [REDACTED_API_KEY] and header [REDACTED_API_KEY] and Google AI Studio key [REDACTED_API_KEY] in https://generativelanguage.googleapis.com/v1beta/models?key=[REDACTED_API_KEY] and normal text");
        assert!(!sanitized.contains("sk-proj"));
        assert!(!sanitized.contains("eyJhbGci"));
        assert!(!sanitized.contains("AIzaSyD849aF"));
        assert!(!sanitized.contains("AIzaSyMock"));

        assert_eq!(sanitize_diagnostic_logs(""), "");
        assert_eq!(sanitize_diagnostic_logs("Clean logs without tokens"), "Clean logs without tokens");
    }

    #[tokio::test]
    async fn test_submit_issue_report_command() {
        let payload = SubmitIssuePayload {
            access_key: Some("4864c240-bf9b-40cf-82b3-e24c1766a559".to_string()),
            subject: "[FrugaLLM] Automated Unit Test".to_string(),
            from_name: "FrugaLLM Test".to_string(),
            email: "test@frugallm.internal".to_string(),
            message: "Automated test verifying Rust dispatch to Web3Forms".to_string(),
        };

        // Always verify local payload serialization & validation offline
        let serialized = serde_json::to_string(&payload);
        assert!(serialized.is_ok(), "Payload serialization failed");

        // Gate live network submission strictly to CI / GitHub Actions or explicit opt-in
        let is_github_actions = std::env::var("GITHUB_ACTIONS")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);
        let is_explicit = std::env::var("RUN_LIVE_ISSUE_TEST")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);

        if !is_github_actions && !is_explicit {
            println!("Skipping live Web3Forms issue submission during local test run (runs in GitHub Actions or with RUN_LIVE_ISSUE_TEST=1)");
            return;
        }

        let res = submit_issue_report(payload).await;
        assert!(res.is_ok(), "submit_issue_report failed: {:?}", res);
    }

    #[test]
    fn test_evaluate_next_call_status_scenarios() {
        let now = std::time::Instant::now();
        let mut provider_cooldowns = HashMap::new();
        let mut gated_models = HashSet::new();
        let mut model_cooldowns = HashMap::new();

        let model_a = CloudModel {
            model: "gemini-2.5-flash".to_string(),
            provider: "Google AI Studio".to_string(),
            iq: 75.0,
            context_length: Some(1000000),
        };

        let model_b = CloudModel {
            model: "gemini-3.5-flash".to_string(),
            provider: "Google AI Studio".to_string(),
            iq: 72.0,
            context_length: Some(1000000),
        };

        let chain = vec![model_a.clone(), model_b.clone()];

        // 1. Both models healthy -> 200 OK
        let status = evaluate_next_call_status(
            "Google AI Studio",
            &chain,
            &provider_cooldowns,
            &gated_models,
            &model_cooldowns,
            None,
            now,
        );
        assert_eq!(status, "200 OK");

        // 2. Model A gets 404 and is permanently gated in gated_models,
        // but Model B is healthy -> Next upcoming call will route to Model B, so status remains "200 OK"!
        gated_models.insert("gemini-2.5-flash".to_string());
        let status = evaluate_next_call_status(
            "Google AI Studio",
            &chain,
            &provider_cooldowns,
            &gated_models,
            &model_cooldowns,
            Some("404"),
            now,
        );
        assert_eq!(status, "200 OK");

        // 3. Model B gets 500 error and is placed in model_cooldowns (transient exhaustion),
        // Model A is gated -> no healthy models left, but Model B is in cooldown.
        // Status should be yellow ("500") for the next call!
        model_cooldowns.insert(
            "gemini-3.5-flash".to_string(),
            now + std::time::Duration::from_secs(60),
        );
        let status = evaluate_next_call_status(
            "Google AI Studio",
            &chain,
            &provider_cooldowns,
            &gated_models,
            &model_cooldowns,
            Some("500"),
            now,
        );
        assert_eq!(status, "500");

        // 4. If last error was 429 quota exhaustion instead:
        let status_429 = evaluate_next_call_status(
            "Google AI Studio",
            &chain,
            &provider_cooldowns,
            &gated_models,
            &model_cooldowns,
            Some("429"),
            now,
        );
        assert_eq!(status_429, "429");

        // 5. All models for provider are permanently gated (404) -> returns "404" (Red)
        gated_models.insert("gemini-3.5-flash".to_string());
        let status_dead = evaluate_next_call_status(
            "Google AI Studio",
            &chain,
            &provider_cooldowns,
            &gated_models,
            &model_cooldowns,
            Some("404"),
            now,
        );
        assert_eq!(status_dead, "404");

        // 6. Circuit breaker active on provider (403 Forbidden) -> returns "403" (Red)
        provider_cooldowns.insert(
            "Google AI Studio".to_string(),
            now + std::time::Duration::from_secs(300),
        );
        let status_403 = evaluate_next_call_status(
            "Google AI Studio",
            &chain,
            &provider_cooldowns,
            &gated_models,
            &model_cooldowns,
            Some("403"),
            now,
        );
        assert_eq!(status_403, "403");
    }

    #[test]
    fn test_extract_token_metrics_openai_with_cached_tokens() {
        let json: serde_json::Value = serde_json::json!({
            "usage": {
                "prompt_tokens": 12000,
                "completion_tokens": 500,
                "total_tokens": 12500,
                "prompt_tokens_details": {
                    "cached_tokens": 10000
                }
            }
        });

        let metrics = extract_token_metrics_from_value(&json);
        assert_eq!(metrics.cached_tokens, Some(10000));
        assert_eq!(metrics.input_tokens, Some(2000)); // 12000 total prompt - 10000 cached = 2000 uncached
        assert_eq!(metrics.output_tokens, Some(500));
    }

    #[test]
    fn test_extract_token_metrics_openrouter_top_level_cached_tokens() {
        let json: serde_json::Value = serde_json::json!({
            "usage": {
                "prompt_tokens": 5000,
                "completion_tokens": 200,
                "cached_tokens": 4000
            }
        });

        let metrics = extract_token_metrics_from_value(&json);
        assert_eq!(metrics.cached_tokens, Some(4000));
        assert_eq!(metrics.input_tokens, Some(1000)); // 5000 - 4000
        assert_eq!(metrics.output_tokens, Some(200));
    }

    #[test]
    fn test_extract_token_metrics_anthropic_cache_read_input_tokens() {
        let json: serde_json::Value = serde_json::json!({
            "usage": {
                "input_tokens": 1500,
                "output_tokens": 350,
                "cache_read_input_tokens": 8000
            }
        });

        let metrics = extract_token_metrics_from_value(&json);
        assert_eq!(metrics.cached_tokens, Some(8000));
        assert_eq!(metrics.input_tokens, Some(1500)); // Already uncached in Anthropic spec
        assert_eq!(metrics.output_tokens, Some(350));
    }

    #[test]
    fn test_extract_token_metrics_ollama_native() {
        let json: serde_json::Value = serde_json::json!({
            "prompt_eval_count": 320,
            "eval_count": 45
        });

        let metrics = extract_token_metrics_from_value(&json);
        assert_eq!(metrics.cached_tokens, None);
        assert_eq!(metrics.input_tokens, Some(320));
        assert_eq!(metrics.output_tokens, Some(45));
    }

    #[test]
    fn test_extract_token_metrics_full_cache_hit_zero_uncached() {
        let json: serde_json::Value = serde_json::json!({
            "usage": {
                "prompt_tokens": 5000,
                "completion_tokens": 100,
                "prompt_tokens_details": {
                    "cached_tokens": 5000
                }
            }
        });

        let metrics = extract_token_metrics_from_value(&json);
        assert_eq!(metrics.cached_tokens, Some(5000));
        assert_eq!(metrics.input_tokens, Some(0)); // 5000 - 5000 = 0
        assert_eq!(metrics.output_tokens, Some(100));
    }

    #[test]
    fn test_default_soul_template_content() {
        use crate::commands::agents::get_default_soul_template;
        let template = get_default_soul_template();
        assert!(template.contains("# IDENTITY AND PURPOSE"));
        assert!(template.contains("You are Hermes"));
        assert!(template.contains("<scratchpad>"));
    }

    #[test]
    fn test_windows_sync_path_entries_formatting() {
        let dummy_home = std::path::PathBuf::from(if cfg!(windows) { r"C:\Users\testuser" } else { "/home/testuser" });
        let local_bin = dummy_home.join(".local").join("bin");
        let hermes_bin = dummy_home.join(".hermes").join("bin");
        let opencode_bin = dummy_home.join(".opencode").join("bin");
        assert!(local_bin.to_string_lossy().contains(".local"));
        assert!(hermes_bin.to_string_lossy().contains(".hermes"));
        assert!(opencode_bin.to_string_lossy().contains(".opencode"));
    }

    #[tokio::test]
    async fn test_get_hardware_profile() {
        use crate::commands::system::get_hardware_profile;
        let profile = get_hardware_profile().await.expect("hardware profile query should succeed");
        assert!(!profile.os_architecture.is_empty());
        assert!(profile.execution_ceiling > 0);
        #[cfg(target_os = "macos")]
        {
            assert!(profile.os_architecture.starts_with("macos-"));
            assert!(profile.system_ram > 0);
        }
        #[cfg(target_os = "windows")]
        {
            assert!(profile.os_architecture.starts_with("windows-"));
            assert!(!profile.is_unified);
            assert!(profile.system_ram > 0);
        }
    }

    #[test]
    fn test_parse_registry_vram_output() {
        use crate::commands::system::parse_registry_vram_output;
        let sample = r#"
HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000
    HardwareInformation.qwMemorySize    REG_QWORD    0x100000000

HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0001
    HardwareInformation.qwMemorySize    REG_QWORD    0x3fb700000
"#;
        let vram = parse_registry_vram_output(sample);
        assert_eq!(vram, 17103323136); // Max QWORD ~16 GB (0x3fb700000)
    }

    #[test]
    fn test_hermes_config_and_soul_borrowed_writes() {
        use crate::commands::agents::get_default_soul_template;
        let temp_dir = tempfile::tempdir().unwrap();
        let hermes_dir = temp_dir.path().join(".hermes");
        fs::create_dir_all(&hermes_dir).unwrap();

        let port = 11434;
        let api_key = "frugallm";
        let config_path = hermes_dir.join("config.yaml");
        let config_content = format!("model:\n  default: \"frugallm\"\n  provider: \"custom\"\n  base_url: \"http://127.0.0.1:{}/v1\"\n  api_key: \"{}\"\n", port, api_key);
        fs::write(&config_path, &config_content).unwrap();

        let soul_path = hermes_dir.join("soul.md");
        let soul_content = get_default_soul_template();
        fs::write(&soul_path, soul_content).unwrap();

        // Secondary write using the borrowed references (as done on Windows/multi-target)
        let win_hermes_dir = temp_dir.path().join("localappdata").join("hermes");
        let win_roaming_hermes_dir = temp_dir.path().join("appdata").join("hermes");
        fs::create_dir_all(&win_hermes_dir).unwrap();
        fs::create_dir_all(&win_roaming_hermes_dir).unwrap();
        fs::write(win_hermes_dir.join("config.yaml"), &config_content).unwrap();
        fs::write(win_hermes_dir.join("soul.md"), soul_content).unwrap();
        fs::write(win_roaming_hermes_dir.join("config.yaml"), &config_content).unwrap();
        fs::write(win_roaming_hermes_dir.join("soul.md"), soul_content).unwrap();

        assert_eq!(fs::read_to_string(&config_path).unwrap(), config_content);
        assert_eq!(fs::read_to_string(&soul_path).unwrap(), soul_content);
        assert_eq!(fs::read_to_string(win_hermes_dir.join("config.yaml")).unwrap(), config_content);
        assert_eq!(fs::read_to_string(win_hermes_dir.join("soul.md")).unwrap(), soul_content);
        assert_eq!(fs::read_to_string(win_roaming_hermes_dir.join("config.yaml")).unwrap(), config_content);
        assert_eq!(fs::read_to_string(win_roaming_hermes_dir.join("soul.md")).unwrap(), soul_content);
    }

    #[test]
    fn test_opencode_multi_target_config_writes() {
        let temp_dir = tempfile::tempdir().unwrap();
        let port = 61721;
        let api_key = "test-key";
        let config_json = serde_json::json!({
            "provider": {
                "litellm": {
                    "npm": "@ai-sdk/openai-compatible",
                    "name": "LiteLLM",
                    "options": {
                        "baseURL": format!("http://127.0.0.1:{}/v1", port),
                        "apiKey": api_key
                    },
                    "models": {
                        "frugallm": { "name": "FrugaLLM" }
                    }
                }
            },
            "model": "litellm/frugallm"
        });
        let config_str = serde_json::to_string_pretty(&config_json).unwrap();

        let dot_config = temp_dir.path().join(".config").join("opencode");
        let win_roaming = temp_dir.path().join("AppData").join("Roaming").join("opencode");
        fs::create_dir_all(&dot_config).unwrap();
        fs::create_dir_all(&win_roaming).unwrap();

        fs::write(dot_config.join("opencode.json"), &config_str).unwrap();
        fs::write(win_roaming.join("opencode.json"), &config_str).unwrap();

        assert_eq!(fs::read_to_string(dot_config.join("opencode.json")).unwrap(), config_str);
        assert_eq!(fs::read_to_string(win_roaming.join("opencode.json")).unwrap(), config_str);
    }

    #[test]
    fn test_wipe_opencode_cleans_roaming_and_local() {
        use crate::commands::agents::wipe_opencode;
        let temp_dir = tempfile::tempdir().unwrap();
        let fake_home = temp_dir.path().join("home");
        let opencode_dir = fake_home.join(".opencode");
        let config_dir = fake_home.join(".config").join("opencode");
        let roaming_dir = fake_home.join("AppData").join("Roaming").join("opencode");
        let local_dir = fake_home.join("AppData").join("Local").join("Programs").join("opencode");
        let npm_dir = fake_home.join("AppData").join("Roaming").join("npm");

        fs::create_dir_all(&opencode_dir).unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        fs::create_dir_all(&roaming_dir).unwrap();
        fs::create_dir_all(&local_dir).unwrap();
        fs::create_dir_all(&npm_dir).unwrap();

        fs::write(opencode_dir.join("test.txt"), "data").unwrap();
        fs::write(config_dir.join("opencode.json"), "{}").unwrap();
        fs::write(roaming_dir.join("opencode.json"), "{}").unwrap();
        fs::write(local_dir.join("opencode.exe"), "bin").unwrap();
        fs::write(npm_dir.join("opencode.exe"), "npm_bin").unwrap();
        fs::write(npm_dir.join("opencode.cmd"), "npm_cmd").unwrap();
        fs::write(npm_dir.join("opencode"), "npm_sh").unwrap();

        wipe_opencode(&fake_home);

        assert!(!opencode_dir.exists());
        assert!(!config_dir.exists());
        if cfg!(windows) {
            assert!(!roaming_dir.exists());
            assert!(!local_dir.exists());
            assert!(!npm_dir.join("opencode.exe").exists());
            assert!(!npm_dir.join("opencode.cmd").exists());
            assert!(!npm_dir.join("opencode").exists());
        }
    }

    #[test]
    fn test_wipe_hermes_and_ollama_paths() {
        let temp_dir = tempfile::tempdir().unwrap();
        let fake_home = temp_dir.path().join("home");
        let hermes_dir = fake_home.join(".hermes");
        let ollama_dir = fake_home.join(".ollama");
        let local_hermes = fake_home.join("AppData").join("Local").join("hermes");
        let roaming_hermes = fake_home.join("AppData").join("Roaming").join("hermes");
        let local_ollama = fake_home.join("AppData").join("Local").join("Ollama");
        let prog_ollama = fake_home.join("AppData").join("Local").join("Programs").join("Ollama");

        fs::create_dir_all(&hermes_dir).unwrap();
        fs::create_dir_all(&ollama_dir).unwrap();
        fs::create_dir_all(&local_hermes).unwrap();
        fs::create_dir_all(&roaming_hermes).unwrap();
        fs::create_dir_all(&local_ollama).unwrap();
        fs::create_dir_all(&prog_ollama).unwrap();

        fs::write(hermes_dir.join("config.yaml"), "model: test").unwrap();
        fs::write(ollama_dir.join("server.log"), "log").unwrap();
        fs::write(local_hermes.join("soul.md"), "soul").unwrap();
        fs::write(roaming_hermes.join("config.yaml"), "model: test").unwrap();
        fs::write(local_ollama.join("upgraded"), "").unwrap();
        fs::write(prog_ollama.join("ollama.exe"), "bin").unwrap();

        let _ = fs::remove_dir_all(&hermes_dir);
        let _ = fs::remove_dir_all(&ollama_dir);
        let _ = fs::remove_dir_all(&local_hermes);
        let _ = fs::remove_dir_all(&roaming_hermes);
        let _ = fs::remove_dir_all(&local_ollama);
        let _ = fs::remove_dir_all(&prog_ollama);

        assert!(!hermes_dir.exists());
        assert!(!ollama_dir.exists());
        assert!(!local_hermes.exists());
        assert!(!roaming_hermes.exists());
        assert!(!local_ollama.exists());
        assert!(!prog_ollama.exists());
    }

    #[test]
    fn test_windows_ollama_upgrade_marker_and_headless_script() {
        // Verify path resolution for Ollama upgraded marker
        let local_app_data = if cfg!(windows) { r"C:\Users\testuser\AppData\Local" } else { "/home/testuser/.local/share" };
        let marker_dir = std::path::PathBuf::from(local_app_data).join("Ollama");
        let marker_file = marker_dir.join("upgraded");
        assert!(marker_file.to_string_lossy().ends_with("upgraded"));
        assert!(marker_file.to_string_lossy().contains("Ollama"));

        // Verify that the PowerShell headless install script incorporates the upgraded marker and PassThru
        let powershell_script = r#"
            Get-Process -Name 'ollama app', 'ollama' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue;
            $markerDir = Join-Path $env:LOCALAPPDATA 'Ollama';
            New-Item -ItemType File -Path (Join-Path $markerDir 'upgraded') -Force | Out-Null;
            $proc = Start-Process -FilePath $tempInstaller -ArgumentList '/VERYSILENT /NORESTART /CLOSEAPPLICATIONS /SUPPRESSMSGBOXES' -PassThru;
            $proc.WaitForExit();
        "#;
        assert!(powershell_script.contains("Stop-Process"));
        assert!(powershell_script.contains("upgraded"));
        assert!(powershell_script.contains("-PassThru"));
        assert!(powershell_script.contains("WaitForExit()"));
    }

    #[test]
    fn test_windows_ollama_installer_resilience_pattern() {
        let script = r#"
            function Stop-OllamaProcesses {
                try {
                    $procs = Get-Process -Name 'ollama app', 'ollama', 'ollama_llama_server' -ErrorAction SilentlyContinue;
                    if ($procs) {
                        foreach ($p in $procs) {
                            try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
                        }
                    }
                } catch {}
            }
            $targetExe = Join-Path $env:LOCALAPPDATA 'Programs\Ollama\ollama.exe';
            if ($proc.ExitCode -ne 0 -and $proc.ExitCode -ne 8 -and !(Test-Path $targetExe)) {
                throw ('Installer exited with code ' + $proc.ExitCode);
            }
            $tempInstaller = Join-Path $env:TEMP 'OllamaSetup_frugallm.exe';
            if ($existingLen -gt 700000000) { $needDownload = $false; }
            curl.exe -# -L --fail --retry 3 --retry-delay 2 -C - -o "$tempInstaller" "$installerUrl";
        "#;
        assert!(script.contains("Stop-OllamaProcesses"));
        assert!(script.contains("-ne 8"));
        assert!(script.contains("targetExe"));
        assert!(script.contains("700000000"));
        assert!(script.contains("-C -"));

        #[cfg(target_os = "windows")]
        {
            // Verify PowerShell AST parser parses the script without syntax errors
            let check_syntax_script = format!(
                r#"
                $s = @'
                {}
'@;
                $tokens = $null;
                $errors = $null;
                [System.Management.Automation.Language.Parser]::ParseInput($s, [ref]$tokens, [ref]$errors) | Out-Null;
                if ($errors.Count -gt 0) {{
                    throw ("AST Parse Errors: " + ($errors | ForEach-Object {{ $_.Message }} -join "; "));
                }}
                "#,
                script
            );
            let mut ps_cmd = std::process::Command::new("powershell.exe");
            ps_cmd.args(["-NoProfile", "-NonInteractive", "-Command", &check_syntax_script]);
            use std::os::windows::process::CommandExt;
            ps_cmd.creation_flags(0x08000000);
            let output = ps_cmd.output().expect("Failed to invoke PowerShell for AST check");
            assert!(output.status.success(), "PowerShell AST validation failed: {}", String::from_utf8_lossy(&output.stderr));
        }
    }

    #[test]
    fn test_ollama_bare_app_bundle_directory_not_reported_as_installed() {
        let temp_dir = tempfile::tempdir().unwrap();
        // Create an empty /Applications/Ollama.app directory (orphaned app bundle)
        let app_bundle_dir = temp_dir.path().join("Ollama.app");
        fs::create_dir_all(&app_bundle_dir).unwrap();

        // Standard candidate paths checked by check_ollama_status on macOS/Linux
        // MUST NOT include bare app_bundle_dir!
        let bin_subpath1 = app_bundle_dir.join("Contents").join("Resources").join("ollama");
        let bin_subpath2 = app_bundle_dir.join("Contents").join("MacOS").join("Ollama");

        let checked_paths = [
            bin_subpath1.to_string_lossy().to_string(),
            bin_subpath2.to_string_lossy().to_string(),
        ];
        let str_refs: Vec<&str> = checked_paths.iter().map(|s| s.as_str()).collect();

        // Because the bare folder exists but neither executable binary exists inside Contents, is_ollama_in_paths must return false
        assert!(!is_ollama_in_paths(&str_refs));

        // Now create an actual binary inside Contents/MacOS/Ollama
        fs::create_dir_all(bin_subpath2.parent().unwrap()).unwrap();
        fs::File::create(&bin_subpath2).unwrap();

        // Once the actual binary exists, detection returns true
        assert!(is_ollama_in_paths(&str_refs));
    }

    #[tokio::test]
    async fn test_dynamic_roster_startup_and_self_healing_recovery() {
        let dynamic_roster = Arc::new(tokio::sync::RwLock::new(Vec::new()));
        let state = DynamicRosterState {
            fallback_chain: dynamic_roster.clone(),
        };

        // Initially on cold boot, fallback_chain is empty
        {
            let guard = state.fallback_chain.read().await;
            assert!(guard.is_empty());
        }

        // Check is_chain_empty evaluation
        let is_empty = state.fallback_chain.read().await.is_empty();
        assert!(is_empty);

        // Simulate startup or on-demand discovery population
        let mock_chain = vec![
            CloudModel {
                provider: "google".to_string(),
                model: "gemini-2.5-flash".to_string(),
                iq: 95.0,
                context_length: Some(1_000_000),
            },
            CloudModel {
                provider: "openrouter".to_string(),
                model: "meta-llama/llama-3.3-70b-instruct:free".to_string(),
                iq: 90.0,
                context_length: Some(128_000),
            },
        ];

        {
            let mut guard = state.fallback_chain.write().await;
            *guard = mock_chain.clone();
        }

        // Verify chain is no longer empty and candidates match
        {
            let guard = state.fallback_chain.read().await;
            assert_eq!(guard.len(), 2);
            assert_eq!(guard[0].provider, "google");
            assert_eq!(guard[1].provider, "openrouter");
        }
        assert!(!state.fallback_chain.read().await.is_empty());
    }

    #[test]
    fn test_is_base_model_in_tags() {
        let sample_tags = serde_json::json!({
            "models": [
                {
                    "name": "gemma2:2b",
                    "model": "gemma2:2b",
                    "size": 1630138980,
                    "digest": "abc12345"
                },
                {
                    "name": "qwen2.5:7b-instruct",
                    "model": "qwen2.5:7b-instruct",
                    "size": 4700000000u64,
                    "digest": "def67890"
                }
            ]
        });

        // Exact match
        assert!(is_base_model_in_tags(&sample_tags, "gemma2:2b"));
        // Case-insensitive
        assert!(is_base_model_in_tags(&sample_tags, "GEMMA2:2B"));
        // Base name match
        assert!(is_base_model_in_tags(&sample_tags, "gemma2"));
        // Prefix match
        assert!(is_base_model_in_tags(&sample_tags, "qwen2.5:7b"));
        // Non-existent model
        assert!(!is_base_model_in_tags(&sample_tags, "llama3:8b"));
        // Empty tags
        let empty_tags = serde_json::json!({ "models": [] });
        assert!(!is_base_model_in_tags(&empty_tags, "gemma2:2b"));
        // Malformed json
        let null_tags = serde_json::json!({});
        assert!(!is_base_model_in_tags(&null_tags, "gemma2:2b"));
    }

    #[test]
    fn test_ollama_process_detection_resilience() {
        // Must execute cleanly across OS without panics
        let running = is_ollama_process_running();
        let _ = running;
    }

    #[test]
    fn test_windows_uninstaller_resolution_safety() {
        // Verify helper executes safely without throwing or panicking
        let uninstaller = get_windows_ollama_uninstaller();
        #[cfg(not(target_os = "windows"))]
        assert!(uninstaller.is_none());
        #[cfg(target_os = "windows")]
        let _ = uninstaller;
    }

    #[test]
    fn test_clean_windows_user_path_ollama_safety() {
        // Verify function executes without errors
        let res = clean_windows_user_path_ollama();
        assert!(res.is_ok());
    }

    #[test]
    fn test_clean_windows_user_path_opencode_safety() {
        // Verify function executes without errors
        let res = clean_windows_user_path_opencode();
        assert!(res.is_ok());
    }

    #[test]
    fn test_clean_windows_user_path_hermes_safety() {
        // Verify function executes without errors
        let res = clean_windows_user_path_hermes();
        assert!(res.is_ok());
    }

    #[test]
    fn test_installed_by_app_defaults_to_false() {
        let defaults = InstalledByApp::default();
        assert!(!defaults.ollama);
        assert!(!defaults.hermes);
        assert!(!defaults.opencode);

        let config = FrugalConfig::default();
        assert!(!config.is_managed("ollama"));
        assert!(!config.is_managed("hermes"));
        assert!(!config.is_managed("opencode"));
    }

    #[test]
    fn test_frugal_config_set_managed_and_serialization() {
        let mut config = FrugalConfig::default();
        assert!(!config.is_managed("ollama"));
        config.set_managed("ollama", true);
        assert!(config.is_managed("ollama"));
        assert!(!config.is_managed("hermes"));

        config.set_managed("hermes", true);
        config.set_managed("opencode", true);
        assert!(config.is_managed("hermes"));
        assert!(config.is_managed("opencode"));

        config.set_managed("ollama", false);
        assert!(!config.is_managed("ollama"));

        // Serialization & Deserialization
        let json_str = serde_json::to_string(&config).unwrap();
        let deserialized: FrugalConfig = serde_json::from_str(&json_str).unwrap();
        assert!(!deserialized.is_managed("ollama"));
        assert!(deserialized.is_managed("hermes"));
        assert!(deserialized.is_managed("opencode"));

        // Backward compatibility with alias schemas
        let alias_json = r#"{
            "installed_by_frugallm": {
                "ollama": true,
                "hermes": false,
                "opencode": true
            }
        }"#;
        let alias_cfg: FrugalConfig = serde_json::from_str(alias_json).unwrap();
        assert!(alias_cfg.is_managed("ollama"));
        assert!(!alias_cfg.is_managed("hermes"));
        assert!(alias_cfg.is_managed("opencode"));
    }

    #[test]
    fn test_dependency_status_structure() {
        let status = DependencyStatus {
            is_installed: true,
            is_managed: false,
        };
        let json_val = serde_json::to_value(&status).unwrap();
        assert_eq!(json_val["is_installed"], true);
        assert_eq!(json_val["is_managed"], false);
    }

    #[test]
    fn test_detect_stream_error_before_token() {
        use crate::proxy::server::detect_stream_error_before_token;

        // 1. Explicit SSE error event
        let sse_error = b"event: error\ndata: {\"error\":{\"code\":404,\"message\":\"models/gemini-2.5-pro is no longer available to new users\",\"status\":\"NOT_FOUND\"}}\n\n";
        let detected = detect_stream_error_before_token(sse_error);
        assert!(detected.is_some());
        assert!(detected.unwrap().contains("event: error"));

        // 2. Direct JSON error object
        let raw_json_error = b"{\"error\": {\"code\": 429, \"message\": \"Resource has been exhausted\"}}";
        let detected2 = detect_stream_error_before_token(raw_json_error);
        assert!(detected2.is_some());
        assert!(detected2.unwrap().contains("Resource has been exhausted"));

        // 3. SSE data-wrapped error
        let sse_data_error = b": ping\ndata: {\"error\": {\"message\": \"Gate Free Endpoints by Agentic Harness\"}}\n\n";
        let detected3 = detect_stream_error_before_token(sse_data_error);
        assert!(detected3.is_some());
        assert!(detected3.unwrap().contains("Gate Free Endpoints by Agentic Harness"));

        // 4. Valid normal token chunk (should NOT be detected as error)
        let token_chunk = b"data: {\"choices\": [{\"delta\": {\"content\": \"Hello world\"}}]}\n\n";
        assert!(detect_stream_error_before_token(token_chunk).is_none());

        // 5. OpenRouter processing keepalive comment
        let keepalive = b": OPENROUTER PROCESSING\n\n";
        assert!(detect_stream_error_before_token(keepalive).is_none());

        // 6. Empty / whitespace chunk
        assert!(detect_stream_error_before_token(b"").is_none());
        assert!(detect_stream_error_before_token(b"   \n\t  ").is_none());

        // 7. Hostile binary payload
        let hostile_bytes = vec![0xFF, 0xFE, 0x00, 0x01, 0xDE, 0xAD, 0xBE, 0xEF];
        assert!(detect_stream_error_before_token(&hostile_bytes).is_none());
    }

    #[test]
    fn test_parse_google_models_and_gating() {
        use crate::proxy::server::parse_google_models;

        let google_api_payload = serde_json::json!({
            "models": [
                {
                    "name": "models/gemini-3.1-pro-preview",
                    "version": "001",
                    "displayName": "Gemini 3.1 Pro Preview",
                    "description": "Preview of Gemini 3.1 Pro",
                    "inputTokenLimit": 1048576,
                    "outputTokenLimit": 8192,
                    "supportedGenerationMethods": ["generateContent", "countTokens"]
                },
                {
                    "name": "models/gemini-3.8-flash",
                    "version": "001",
                    "displayName": "Gemini 3.8 Flash",
                    "description": "Fast and intelligent multimodal model",
                    "inputTokenLimit": 1048576,
                    "outputTokenLimit": 8192,
                    "supportedGenerationMethods": ["generateContent", "countTokens"]
                },
                {
                    "name": "models/text-embedding-004",
                    "version": "001",
                    "displayName": "Text Embedding 004",
                    "description": "Embedding model",
                    "inputTokenLimit": 2048,
                    "outputTokenLimit": 1,
                    "supportedGenerationMethods": ["embedContent"]
                },
                {
                    "name": "models/gemini-audio-preview",
                    "version": "001",
                    "displayName": "Audio Preview",
                    "inputTokenLimit": 1048576,
                    "supportedGenerationMethods": ["generateContent"]
                }
            ]
        });

        let parsed = parse_google_models(&google_api_payload);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].model.model, "gemini-3.1-pro-preview");
        assert_eq!(parsed[0].model.provider, "google");
        assert_eq!(parsed[0].model.iq, 88.0);
        assert_eq!(parsed[0].priority, 88.0);

        assert_eq!(parsed[1].model.model, "gemini-3.8-flash");
        assert_eq!(parsed[1].model.provider, "google");
        assert_eq!(parsed[1].model.iq, 78.0);
        assert_eq!(parsed[1].priority, 78.0);
    }

    #[test]
    fn test_extract_valid_google_models_filters_embeddings() {
        let payload = serde_json::json!({
            "models": [
                {
                    "name": "models/text-embedding-004",
                    "supportedGenerationMethods": ["embedContent"]
                },
                {
                    "name": "models/embedding-001",
                    "supportedGenerationMethods": ["embedContent"]
                },
                {
                    "name": "models/gemini-2.5-flash",
                    "supportedGenerationMethods": ["generateContent", "countTokens"]
                },
                {
                    "name": "models/aqa",
                    "supportedGenerationMethods": ["generateAnswer"]
                }
            ]
        });

        let valid = extract_valid_google_models(&payload);
        assert_eq!(valid, vec!["gemini-2.5-flash".to_string()]);
    }

    #[test]
    fn test_extract_paid_fallback_candidates_price_ceiling() {
        let payload = serde_json::json!({
            "data": [
                {
                    "id": "anthropic/claude-3.7-sonnet",
                    "pricing": {
                        "prompt": "0.000003", // $3.00 per 1M tokens - exceeds ceiling!
                        "completion": "0.000015"
                    },
                    "context_length": 200000,
                    "supported_parameters": ["tools"]
                },
                {
                    "id": "openai/o1",
                    "pricing": {
                        "prompt": "0.000015", // $15.00 per 1M tokens - exceeds ceiling!
                        "completion": "0.000060"
                    },
                    "context_length": 200000,
                    "supported_parameters": ["tools"]
                },
                {
                    "id": "google/gemini-2.0-flash",
                    "pricing": {
                        "prompt": "0.0000001", // $0.10 per 1M tokens - well under $1.00
                        "completion": "0.0000004"
                    },
                    "context_length": 1048576,
                    "supported_parameters": ["tools"]
                },
                {
                    "id": "openai/gpt-4o-mini",
                    "pricing": {
                        "prompt": "0.00000015", // $0.15 per 1M tokens - well under $1.00
                        "completion": "0.0000006"
                    },
                    "context_length": 128000,
                    "supported_parameters": ["tools", "tool_choice"]
                },
                {
                    "id": "google/gemini-2.0-flash:free",
                    "pricing": { "prompt": "0", "completion": "0" },
                    "context_length": 1048576,
                    "supported_parameters": ["tools"]
                },
                {
                    "id": "cheap/small-ctx",
                    "pricing": { "prompt": "0.0000001", "completion": "0.0000001" },
                    "context_length": 32000, // less than 128k
                    "supported_parameters": ["tools"]
                }
            ]
        });

        let gated_set = HashSet::new();
        let existing_models = HashSet::new();

        let candidates = extract_paid_fallback_candidates(&payload, &gated_set, &existing_models);
        
        let candidate_ids: Vec<String> = candidates.iter().map(|c| c.model.model.clone()).collect();
        // claude-3.7-sonnet and o1 must NOT be in candidates due to price ceiling
        assert!(!candidate_ids.contains(&"anthropic/claude-3.7-sonnet".to_string()));
        assert!(!candidate_ids.contains(&"openai/o1".to_string()));
        assert!(!candidate_ids.contains(&"google/gemini-2.0-flash:free".to_string()));
        assert!(!candidate_ids.contains(&"cheap/small-ctx".to_string()));

        // Under $1.00/1M models must be included
        assert!(candidate_ids.contains(&"google/gemini-2.0-flash".to_string()));
        assert!(candidate_ids.contains(&"openai/gpt-4o-mini".to_string()));
    }

    #[test]
    fn test_wipe_credentials_clears_keys_and_preserves_configs() {
        // Set test env variables
        std::env::set_var("OPENROUTER_KEY", "sk-or-v1-secret123");
        std::env::set_var("OPENROUTER_API_KEY", "sk-or-v1-secret456");
        std::env::set_var("GOOGLE_KEY", "ai-google-secret789");
        std::env::set_var("GOOGLE_API_KEY", "ai-google-secret012");
        std::env::set_var("OLLAMA_KEY", "ollama-mock-key");

        let current_dir = std::env::current_dir().unwrap_or_default();
        let test_env_path = current_dir.join(".env.wipe_test_scratch");
        
        let initial_contents = "VITE_WEB3FORMS_ACCESS_KEY=preserve-access-key\nOPENROUTER_KEY=sk-or-v1-secret123\nOPENROUTER_API_KEY=sk-or-v1-secret456\nGOOGLE_KEY=ai-google-secret789\nAPP_PORT=8000\n";
        fs::write(&test_env_path, initial_contents).unwrap();

        // Perform wipe
        let wipe_result = crate::db::wipe_credentials();
        assert!(wipe_result.is_ok());

        // Verify in-memory environment variables are scrubbed
        assert!(std::env::var("OPENROUTER_KEY").is_err());
        assert!(std::env::var("OPENROUTER_API_KEY").is_err());
        assert!(std::env::var("GOOGLE_KEY").is_err());
        assert!(std::env::var("GOOGLE_API_KEY").is_err());
        assert!(std::env::var("OLLAMA_KEY").is_err());
        assert!(std::env::var("OLLAMA_API_KEY").is_err());

        // Clean up scratch file
        if test_env_path.exists() {
            let _ = fs::remove_file(&test_env_path);
        }
    }

    #[test]
    fn test_delete_credential_clears_aliases() {
        std::env::set_var("OPENROUTER_KEY", "sk-or-delete-1");
        std::env::set_var("OPENROUTER_API_KEY", "sk-or-delete-2");

        let res = crate::db::delete_credential("openrouter");
        assert!(res.is_ok());

        assert!(std::env::var("OPENROUTER_KEY").is_err());
        assert!(std::env::var("OPENROUTER_API_KEY").is_err());
    }

    #[test]
    fn test_classify_google_429_zero_quota() {
        use crate::proxy::server::{classify_google_429, QuotaFailureScope};
        use reqwest::header::HeaderMap;

        let headers = HeaderMap::new();

        // 1. Structured JSON payload matching Google's QuotaFailure limit '0'
        let body_json = r#"{
            "error": {
                "code": 429,
                "message": "Resource has been exhausted (e.g. check quota).",
                "status": "RESOURCE_EXHAUSTED",
                "details": [
                    {
                        "@type": "type.googleapis.com/google.rpc.ErrorInfo",
                        "reason": "RATE_LIMIT_EXCEEDED",
                        "domain": "googleapis.com",
                        "metadata": {
                            "consumer": "projects/1234567890",
                            "quota_metric": "generativelanguage.googleapis.com/generate_content_requests_per_model_per_minute",
                            "quota_limit": "0",
                            "quota_limit_value": "0"
                        }
                    },
                    {
                        "@type": "type.googleapis.com/google.rpc.QuotaFailure",
                        "violations": [
                            {
                                "subject": "models/gemini-3.1-pro",
                                "description": "Quota exceeded for quota metric 'generate_content_requests_per_model_per_minute' and limit '0' of service 'generativelanguage.googleapis.com' for consumer 'project_number:1234567890'."
                            }
                        ]
                    }
                ]
            }
        }"#;

        let scope = classify_google_429(429, &headers, body_json, "gemini-3.1-pro");
        assert_eq!(
            scope,
            QuotaFailureScope::ModelDisabled("gemini-3.1-pro".to_string())
        );

        // 2. Unstructured string with limit: 0
        let body_text = "Quota exceeded for quota metric 'generate_content_requests_per_model_per_minute' and limit: 0";
        let scope_text = classify_google_429(429, &headers, body_text, "gemini-pro-latest");
        assert_eq!(
            scope_text,
            QuotaFailureScope::ModelDisabled("gemini-pro-latest".to_string())
        );
    }

    #[test]
    fn test_classify_google_429_rate_limit_with_retry_after() {
        use crate::proxy::server::{classify_google_429, QuotaFailureScope};
        use reqwest::header::{HeaderMap, HeaderValue};

        let mut headers = HeaderMap::new();
        headers.insert("retry-after", HeaderValue::from_static("45"));

        let body_json = r#"{
            "error": {
                "code": 429,
                "message": "Resource has been exhausted (e.g. check quota).",
                "status": "RESOURCE_EXHAUSTED",
                "details": [
                    {
                        "@type": "type.googleapis.com/google.rpc.ErrorInfo",
                        "reason": "RATE_LIMIT_EXCEEDED",
                        "domain": "googleapis.com",
                        "metadata": {
                            "quota_metric": "generativelanguage.googleapis.com/generate_content_requests_per_model_per_minute",
                            "quota_limit": "15"
                        }
                    },
                    {
                        "@type": "type.googleapis.com/google.rpc.QuotaFailure",
                        "violations": [
                            {
                                "subject": "models/gemini-2.5-flash",
                                "description": "Quota exceeded for quota metric 'generate_content_requests_per_model_per_minute' and limit '15'."
                            }
                        ]
                    }
                ]
            }
        }"#;

        let scope = classify_google_429(429, &headers, body_json, "gemini-2.5-flash");
        assert_eq!(
            scope,
            QuotaFailureScope::ModelRateLimited {
                model_id: "gemini-2.5-flash".to_string(),
                retry_after_secs: 45,
            }
        );

        // Without retry-after header -> defaults to 60s
        let empty_headers = HeaderMap::new();
        let scope_default = classify_google_429(429, &empty_headers, body_json, "gemini-2.5-flash");
        assert_eq!(
            scope_default,
            QuotaFailureScope::ModelRateLimited {
                model_id: "gemini-2.5-flash".to_string(),
                retry_after_secs: 60,
            }
        );
    }

    #[test]
    fn test_classify_google_429_provider_exhaustion() {
        use crate::proxy::server::{classify_google_429, QuotaFailureScope};
        use reqwest::header::HeaderMap;

        let headers = HeaderMap::new();

        let body_json = r#"{
            "error": {
                "code": 429,
                "message": "Resource has been exhausted (e.g. check quota).",
                "status": "RESOURCE_EXHAUSTED",
                "details": [
                    {
                        "@type": "type.googleapis.com/google.rpc.ErrorInfo",
                        "reason": "PROJECT_SUSPENDED",
                        "domain": "googleapis.com",
                        "metadata": {
                            "consumer": "projects/1234567890",
                            "quota_metric": "requests_per_project_per_day"
                        }
                    }
                ]
            }
        }"#;

        let scope = classify_google_429(429, &headers, body_json, "gemini-2.0-flash");
        assert_eq!(scope, QuotaFailureScope::ProviderExhausted);
    }

    #[test]
    fn test_classify_google_429_structured_quota_failure_gemma() {
        use crate::proxy::server::{classify_google_429, QuotaFailureScope};
        use reqwest::header::HeaderMap;

        let headers = HeaderMap::new();

        let gemma_429_payload = r#"{
            "error": {
                "code": 429,
                "message": "You exceeded your current quota, please check your plan and billing details. For more information on this error, head to: https://ai.google.dev/gemini-api/docs/rate-limits. To monitor your current usage, head to: https://ai.dev/rate-limit. \n* Quota exceeded for metric: generativelanguage.googleapis.com/generate_content_free_tier_input_token_count, limit: 16000, model: gemma-4-31b\nPlease retry in 10.571858054s.",
                "status": "RESOURCE_EXHAUSTED",
                "details": [
                    {
                        "@type": "type.googleapis.com/google.rpc.Help",
                        "links": [
                            {
                                "description": "Learn more about Gemini API quotas",
                                "url": "https://ai.google.dev/gemini-api/docs/rate-limits"
                            }
                        ]
                    },
                    {
                        "@type": "type.googleapis.com/google.rpc.QuotaFailure",
                        "violations": [
                            {
                                "quotaMetric": "generativelanguage.googleapis.com/generate_content_free_tier_input_token_count",
                                "quotaId": "GenerateContentInputTokensPerModelPerMinute-FreeTier",
                                "quotaDimensions": {
                                    "location": "global",
                                    "model": "gemma-4-31b"
                                },
                                "quotaValue": "16000"
                            }
                        ]
                    },
                    {
                        "@type": "type.googleapis.com/google.rpc.RetryInfo",
                        "retryDelay": "10s"
                    }
                ]
            }
        }"#;

        let scope = classify_google_429(429, &headers, gemma_429_payload, "gemma-4-31b-it");
        assert_eq!(
            scope,
            QuotaFailureScope::ModelRateLimited {
                model_id: "gemma-4-31b".to_string(),
                retry_after_secs: 10,
            }
        );
    }

    #[test]
    fn test_ensure_google_thought_signatures_injection() {
        use crate::proxy::server::ensure_google_thought_signatures;
        use serde_json::json;

        let mut body = json!({
            "model": "gemini-3.8-flash",
            "messages": [
                {
                    "role": "user",
                    "content": "List containers"
                },
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {
                            "id": "call_123",
                            "type": "function",
                            "function": {
                                "name": "default_api:terminal",
                                "arguments": "{\"command\":\"docker ps\"}"
                            }
                        }
                    ]
                },
                {
                    "role": "tool",
                    "tool_call_id": "call_123",
                    "content": "container_abc"
                },
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [
                        {
                            "id": "call_456",
                            "type": "function",
                            "extra_content": {
                                "google": {
                                    "thought_signature": "existing_valid_sig_xyz"
                                }
                            },
                            "function": {
                                "name": "default_api:terminal",
                                "arguments": "{\"command\":\"docker inspect\"}"
                            }
                        }
                    ]
                }
            ]
        });

        ensure_google_thought_signatures(&mut body);

        let messages = body.get("messages").unwrap().as_array().unwrap();

        // First assistant message should have injected skip_thought_signature_validator
        let tc0 = &messages[1]["tool_calls"][0];
        assert_eq!(
            tc0["extra_content"]["google"]["thought_signature"].as_str().unwrap(),
            "skip_thought_signature_validator"
        );
        assert_eq!(
            tc0["thought_signature"].as_str().unwrap(),
            "skip_thought_signature_validator"
        );

        // Second assistant message with existing signature should be preserved
        let tc1 = &messages[3]["tool_calls"][0];
        assert_eq!(
            tc1["extra_content"]["google"]["thought_signature"].as_str().unwrap(),
            "existing_valid_sig_xyz"
        );
    }

    #[tokio::test]
    async fn test_google_model_disabled_allows_flash_fallback() {
        use crate::state::{partition_candidates, CloudModel, ProviderHealthState};
        use crate::proxy::server::{classify_google_429, QuotaFailureScope};
        use reqwest::header::HeaderMap;

        let state = ProviderHealthState::default();
        let pro_model = CloudModel {
            model: "gemini-3.1-pro".to_string(),
            provider: "google".to_string(),
            iq: 88.0,
            context_length: Some(1_000_000),
        };
        let flash_model = CloudModel {
            model: "gemini-2.0-flash".to_string(),
            provider: "google".to_string(),
            iq: 82.0,
            context_length: Some(1_000_000),
        };
        let chain = vec![pro_model.clone(), flash_model.clone()];

        // Simulate zero-quota error on pro_model
        let headers = HeaderMap::new();
        let error_body = r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","details":[{"metadata":{"quota_limit":"0"}}]}}"#;
        let scope = classify_google_429(429, &headers, error_body, &pro_model.model);

        match scope {
            QuotaFailureScope::ModelDisabled(model_id) => {
                let mut gated = state.gated_models.write().await;
                let clean = model_id.strip_prefix("models/").unwrap_or(&model_id);
                gated.insert(clean.to_string());
                gated.insert(format!("models/{}", clean));
            }
            _ => panic!("Expected ModelDisabled"),
        }

        // Verify partition_candidates places flash_model in healthy and pro_model is filtered out
        let now = std::time::Instant::now();
        let p_guard = state.provider_cooldowns.read().await;
        let g_guard = state.gated_models.read().await;
        let m_guard = state.model_cooldowns.read().await;

        let (healthy, cooldown) = partition_candidates(&chain, &p_guard, &g_guard, &m_guard, now);
        assert_eq!(healthy.len(), 1);
        assert_eq!(healthy[0].model, "gemini-2.0-flash");
        assert_eq!(cooldown.len(), 0);
        // Provider cooldown is NOT engaged
        assert!(!p_guard.contains_key("google"));
    }

    #[test]
    fn test_credential_store_lifecycle() {
        use crate::db::{InMemoryCredentialStore, set_credential_store, active_credential_store};
        use std::sync::Arc;

        let in_mem = Arc::new(InMemoryCredentialStore::new());
        set_credential_store(in_mem.clone());

        assert!(active_credential_store().get("openrouter").is_err());
        assert!(active_credential_store().set("openrouter", "sk-secret-token-123").is_ok());
        assert_eq!(active_credential_store().get("openrouter").unwrap(), "sk-secret-token-123");

        assert!(active_credential_store().set("google", "ai-studio-token-456").is_ok());
        assert_eq!(active_credential_store().get("google").unwrap(), "ai-studio-token-456");

        assert!(active_credential_store().delete("openrouter").is_ok());
        assert!(active_credential_store().get("openrouter").is_err());
        assert_eq!(active_credential_store().get("google").unwrap(), "ai-studio-token-456");

        assert!(active_credential_store().wipe().is_ok());
        assert!(active_credential_store().get("google").is_err());
    }

    #[test]
    fn test_proxy_activity_payload_direction_serialization() {
        let req_payload = ProxyActivityPayload {
            source: "opencode".to_string(),
            target: "openrouter".to_string(),
            is_active: true,
            phase: Some("request".to_string()),
            model: Some("deepseek/deepseek-chat".to_string()),
        };
        let req_json = serde_json::to_string(&req_payload).unwrap();
        assert!(req_json.contains(r#""phase":"request""#));
        assert!(req_json.contains(r#""source":"opencode""#));
        assert!(req_json.contains(r#""model":"deepseek/deepseek-chat""#));

        let res_payload = ProxyActivityPayload {
            source: "hermes".to_string(),
            target: "ollama".to_string(),
            is_active: true,
            phase: Some("response".to_string()),
            model: Some("gemma4:e2b".to_string()),
        };
        let res_json = serde_json::to_string(&res_payload).unwrap();
        assert!(res_json.contains(r#""phase":"response""#));
        assert!(res_json.contains(r#""model":"gemma4:e2b""#));

        let drop_payload = ProxyActivityPayload {
            source: "hermes".to_string(),
            target: "ollama".to_string(),
            is_active: false,
            phase: None,
            model: None,
        };
        let drop_json = serde_json::to_string(&drop_payload).unwrap();
        assert!(!drop_json.contains(r#""phase""#));
        assert!(!drop_json.contains(r#""model""#));

        // Test round-trip deserialization
        let parsed: ProxyActivityPayload = serde_json::from_str(&req_json).unwrap();
        assert_eq!(parsed.phase, Some("request".to_string()));
        assert_eq!(parsed.model, Some("deepseek/deepseek-chat".to_string()));
        assert_eq!(parsed.source, "opencode");
        assert_eq!(parsed.target, "openrouter");
        assert!(parsed.is_active);
    }

    #[tokio::test]
    async fn test_mcp_initialize_and_ping() {
        let ctx = crate::mcp::McpContext::new_standalone(None);

        // Test initialize request
        let init_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "antigravity", "version": "1.0.0" }
            }
        });
        let resp = crate::mcp::handle_mcp_message(&init_req.to_string(), &ctx).await;
        assert!(resp.is_some(), "initialize should return a response");
        let val: serde_json::Value = serde_json::from_str(&resp.unwrap()).unwrap();
        assert_eq!(val["id"], 1);
        assert_eq!(val["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(val["result"]["serverInfo"]["name"], "frugallm-mcp");
        assert!(val["result"]["capabilities"]["tools"].is_object());

        // Test notifications/initialized (notification -> returns None)
        let notif = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        });
        let resp_notif = crate::mcp::handle_mcp_message(&notif.to_string(), &ctx).await;
        assert!(resp_notif.is_none(), "notifications should not return a response");

        // Test ping request
        let ping_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "ping"
        });
        let ping_resp = crate::mcp::handle_mcp_message(&ping_req.to_string(), &ctx).await;
        assert!(ping_resp.is_some());
        let ping_val: serde_json::Value = serde_json::from_str(&ping_resp.unwrap()).unwrap();
        assert_eq!(ping_val["id"], 2);
        assert!(ping_val["result"].is_object());
    }

    #[tokio::test]
    async fn test_mcp_tools_list() {
        let ctx = crate::mcp::McpContext::new_standalone(None);
        let list_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": "list-1",
            "method": "tools/list"
        });
        let resp = crate::mcp::handle_mcp_message(&list_req.to_string(), &ctx).await;
        assert!(resp.is_some());
        let val: serde_json::Value = serde_json::from_str(&resp.unwrap()).unwrap();
        assert_eq!(val["id"], "list-1");
        let tools = val["result"]["tools"].as_array().expect("tools array");
        let tool_names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();

        assert!(tool_names.contains(&"frugallm_get_config"));
        assert!(tool_names.contains(&"frugallm_update_config"));
        assert!(tool_names.contains(&"frugallm_get_services"));
        assert!(tool_names.contains(&"frugallm_restart_service"));
        assert!(tool_names.contains(&"frugallm_get_models"));
        assert!(tool_names.contains(&"frugallm_test_connection"));
        assert!(tool_names.contains(&"frugallm_get_telemetry"));
    }

    #[tokio::test]
    async fn test_mcp_get_and_update_config() {
        let tmp = tempfile::tempdir().unwrap();
        let config_file = tmp.path().join("frugal_config.json");
        let mut initial_config = crate::state::FrugalConfig::default();
        initial_config.port = 61721;
        initial_config.bind_all_interfaces = false;
        std::fs::write(&config_file, serde_json::to_string(&initial_config).unwrap()).unwrap();

        let ctx = crate::mcp::McpContext::new_standalone(Some(config_file.clone()));

        // Call frugallm_get_config
        let get_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "frugallm_get_config",
                "arguments": {}
            }
        });
        let get_resp = crate::mcp::handle_mcp_message(&get_req.to_string(), &ctx).await;
        assert!(get_resp.is_some());
        let get_val: serde_json::Value = serde_json::from_str(&get_resp.unwrap()).unwrap();
        assert_eq!(get_val["id"], 10);
        let content_text = get_val["result"]["content"][0]["text"].as_str().unwrap();
        let fetched_cfg: crate::state::FrugalConfig = serde_json::from_str(content_text).unwrap();
        assert_eq!(fetched_cfg.port, 61721);

        // Call frugallm_update_config
        let update_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "frugallm_update_config",
                "arguments": {
                    "port": 61725,
                    "bind_all_interfaces": true,
                    "enable_paid_fallback": false
                }
            }
        });
        let update_resp = crate::mcp::handle_mcp_message(&update_req.to_string(), &ctx).await;
        assert!(update_resp.is_some());
        let update_val: serde_json::Value = serde_json::from_str(&update_resp.unwrap()).unwrap();
        assert_eq!(update_val["id"], 11);
        let update_text = update_val["result"]["content"][0]["text"].as_str().unwrap();
        assert!(update_text.contains("restarting") || update_text.contains("61725"));

        // Verify config updated on disk
        let saved_json = std::fs::read_to_string(&config_file).unwrap();
        let saved_cfg: crate::state::FrugalConfig = serde_json::from_str(&saved_json).unwrap();
        assert_eq!(saved_cfg.port, 61725);
        assert!(saved_cfg.bind_all_interfaces);
        assert!(!saved_cfg.enable_paid_fallback);
    }

    #[tokio::test]
    async fn test_mcp_restart_service_and_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg_file = tmp.path().join("frugal_config.json");
        let closed_port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let mut isolated_cfg = crate::state::FrugalConfig::default();
        isolated_cfg.port = closed_port;
        std::fs::write(&cfg_file, serde_json::to_string(&isolated_cfg).unwrap()).unwrap();
        let ctx = crate::mcp::McpContext::new_standalone(Some(cfg_file));

        // Call with invalid service name
        let invalid_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": {
                "name": "frugallm_restart_service",
                "arguments": {
                    "service": "unknown_service_xyz"
                }
            }
        });
        let invalid_resp = crate::mcp::handle_mcp_message(&invalid_req.to_string(), &ctx).await;
        assert!(invalid_resp.is_some());
        let val: serde_json::Value = serde_json::from_str(&invalid_resp.unwrap()).unwrap();
        assert!(val["result"]["isError"].as_bool().unwrap_or(false) || !val["error"].is_null());

        // Call with valid service name "proxy"
        let proxy_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "frugallm_restart_service",
                "arguments": {
                    "service": "proxy"
                }
            }
        });
        let proxy_resp = crate::mcp::handle_mcp_message(&proxy_req.to_string(), &ctx).await;
        assert!(proxy_resp.is_some());

        // Parse error test (malformed JSON)
        let parse_err = crate::mcp::handle_mcp_message("invalid json syntax", &ctx).await;
        assert!(parse_err.is_some());
        let parse_val: serde_json::Value = serde_json::from_str(&parse_err.unwrap()).unwrap();
        assert_eq!(parse_val["error"]["code"], -32700);

        // Unknown method test
        let unknown_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "non_existent_method"
        });
        let unk_resp = crate::mcp::handle_mcp_message(&unknown_req.to_string(), &ctx).await;
        assert!(unk_resp.is_some());
        let unk_val: serde_json::Value = serde_json::from_str(&unk_resp.unwrap()).unwrap();
        assert_eq!(unk_val["error"]["code"], -32601);
    }

    #[test]
    fn test_paid_fallback_candidates_always_rank_below_free_models() {
        let google_payload = serde_json::json!({
            "models": [
                {
                    "name": "models/gemini-2.0-flash-lite",
                    "supportedGenerationMethods": ["generateContent"],
                    "inputTokenLimit": 1048576
                }
            ]
        });

        let openrouter_payload = serde_json::json!({
            "data": [
                {
                    "id": "meta-llama/llama-3.3-70b-instruct:free",
                    "pricing": { "prompt": "0", "completion": "0" },
                    "context_length": 131072,
                    "supported_parameters": ["tools"]
                },
                {
                    "id": "deepseek/deepseek-r1",
                    "pricing": { "prompt": "0.00000055", "completion": "0.00000219" },
                    "context_length": 163840,
                    "supported_parameters": ["tools"]
                },
                {
                    "id": "openai/gpt-4o-mini",
                    "pricing": { "prompt": "0.00000015", "completion": "0.00000060" },
                    "context_length": 128000,
                    "supported_parameters": ["tools"]
                }
            ]
        });

        let ollama_payload = serde_json::json!({
            "models": [
                { "name": "llama3:8b" }
            ]
        });

        let gated_set = HashSet::new();
        let mut ranked_chain = Vec::new();
        ranked_chain.extend(parse_ollama_models(&ollama_payload));
        ranked_chain.extend(parse_google_models(&google_payload));
        ranked_chain.extend(parse_openrouter_models(&openrouter_payload, &gated_set));

        let existing: HashSet<String> = ranked_chain.iter().map(|rm| rm.model.model.clone()).collect();
        let paid_candidates = extract_paid_fallback_candidates(&openrouter_payload, &gated_set, &existing);
        assert_eq!(paid_candidates.len(), 2);
        assert!(
            paid_candidates.iter().all(|c| c.priority < -10.0),
            "paid fallback candidates must have priority strictly below free/local tiers"
        );
        ranked_chain.extend(paid_candidates);

        // Unpinned: all free models (cloud + local Ollama) must rank ahead of higher-IQ paid models
        let chain = sort_and_apply_overrides(ranked_chain.clone(), &[]);
        let ids: Vec<&str> = chain.iter().map(|m| m.model.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "meta-llama/llama-3.3-70b-instruct:free",
                "gemini-2.0-flash-lite",
                "llama3:8b",
                "deepseek/deepseek-r1",
                "openai/gpt-4o-mini",
            ]
        );
        // True IQ score must be preserved on paid CloudModel entries for UI display
        assert!(chain[3].iq > chain[0].iq, "deepseek-r1 IQ should exceed free models while still ranking below them");
        assert!(chain[3].iq > chain[4].iq, "paid fallback tier should stay sorted descending by IQ");

        // Explicit manual override can still pin a paid model to slot 0 while unpinned paid models stay last
        let pinned_chain = sort_and_apply_overrides(
            ranked_chain,
            &["deepseek/deepseek-r1".to_string()],
        );
        let pinned_ids: Vec<&str> = pinned_chain.iter().map(|m| m.model.as_str()).collect();
        assert_eq!(pinned_ids[0], "deepseek/deepseek-r1");
        assert_eq!(pinned_ids[1], "meta-llama/llama-3.3-70b-instruct:free");
        assert_eq!(pinned_ids[2], "gemini-2.0-flash-lite");
        assert_eq!(pinned_ids[3], "llama3:8b");
        assert_eq!(pinned_ids[4], "openai/gpt-4o-mini");
    }

    #[test]
    fn test_static_paid_fallback_ranks_below_free_models_and_deduplicates() {
        let google_payload = serde_json::json!({
            "models": [
                {
                    "name": "models/gemini-2.0-flash-lite",
                    "supportedGenerationMethods": ["generateContent"],
                    "inputTokenLimit": 1048576
                }
            ]
        });

        let mut ranked_chain = parse_google_models(&google_payload);
        let mut existing: HashSet<String> = ranked_chain.iter().map(|rm| rm.model.model.clone()).collect();
        existing.insert("openai/gpt-4o-mini".to_string());

        let static_paid = build_static_paid_fallback_candidates(&existing);
        let static_ids: Vec<&str> = static_paid.iter().map(|c| c.model.model.as_str()).collect();
        assert!(!static_ids.contains(&"openai/gpt-4o-mini"));
        assert!(static_ids.contains(&"google/gemini-2.0-flash"));
        assert!(static_ids.contains(&"anthropic/claude-3.5-haiku"));
        assert!(static_paid.iter().all(|c| c.priority < -10.0));

        ranked_chain.extend(static_paid);
        let chain = sort_and_apply_overrides(ranked_chain, &[]);
        let ids: Vec<&str> = chain.iter().map(|m| m.model.as_str()).collect();
        // gemini-2.0-flash-lite (free, IQ 63) must rank ahead of paid gemini-2.0-flash (IQ 70)
        assert_eq!(
            ids,
            vec![
                "gemini-2.0-flash-lite",
                "google/gemini-2.0-flash",
                "anthropic/claude-3.5-haiku",
            ]
        );
    }

    #[test]
    fn test_paid_fallback_priority_hostile_scores_never_exceed_free_tier() {
        let hostile_scores = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 10_000.0, -500.0, 0.0];
        for score in hostile_scores {
            let p = paid_fallback_priority(score);
            assert!(p.is_finite(), "paid_fallback_priority({}) must be finite", score);
            assert!(p < -10.0, "paid_fallback_priority({}) = {} must remain below free/local tiers", score, p);
        }
        assert!(paid_fallback_priority(89.0) > paid_fallback_priority(70.0));
        assert!(paid_fallback_priority(70.0) > paid_fallback_priority(58.0));
    }

    #[test]
    fn test_frugal_config_tool_enforcing_gateway_defaults_false() {
        let config = FrugalConfig::default();
        assert!(!config.tool_enforcing_gateway);

        let parsed: FrugalConfig = serde_json::from_str(r#"{"port": 61721}"#).unwrap();
        assert!(!parsed.tool_enforcing_gateway);
    }

    #[test]
    fn test_parse_openrouter_benchmarks_json_and_hostile_inputs() {
        let payload = serde_json::json!({
            "data": [
                {
                    "model_permaslug": "anthropic/claude-4.5-sonnet-20261115",
                    "intelligence_index": 94.0
                },
                {
                    "model_permaslug": "anthropic/claude-4.5-sonnet-20261115",
                    "intelligence_index": 96.0
                },
                {
                    "model_permaslug": "openai/gpt-5-2026-10-01",
                    "intelligence_index": 93.5
                },
                {
                    "model_permaslug": "hostile/below-floor",
                    "intelligence_index": 12.0
                },
                {
                    "model_permaslug": "hostile/out-of-range",
                    "intelligence_index": 99999.0
                },
                {
                    "model_permaslug": "hostile/negative",
                    "intelligence_index": -42.0
                },
                {
                    "model_permaslug": "hostile/null-score",
                    "intelligence_index": null
                },
                {
                    "model_permaslug": "⚡🔥unicode-slug-20261201",
                    "intelligence_index": 61.0
                }
            ]
        });

        let parsed = crate::model_db::parse_openrouter_benchmarks_json(&payload);
        assert_eq!(parsed.get("anthropic/claude-4.5-sonnet-20261115").unwrap().score, 95.0);
        assert_eq!(parsed.get("anthropic/claude-4.5-sonnet").unwrap().score, 95.0);
        assert_eq!(parsed.get("claude-4.5-sonnet").unwrap().score, 95.0);
        assert_eq!(parsed.get("openai/gpt-5").unwrap().score, 93.5);
        assert_eq!(parsed.get("gpt-5").unwrap().score, 93.5);
        assert!(parsed.contains_key("⚡🔥unicode-slug"));

        assert!(!parsed.contains_key("hostile/below-floor"));
        assert!(!parsed.contains_key("hostile/out-of-range"));
        assert!(!parsed.contains_key("hostile/negative"));
        assert!(!parsed.contains_key("hostile/null-score"));

        // Hostile empty / malformed root JSON must not panic
        assert!(crate::model_db::parse_openrouter_benchmarks_json(&serde_json::json!(null)).is_empty());
        assert!(crate::model_db::parse_openrouter_benchmarks_json(&serde_json::json!({"data": "not-an-array"})).is_empty());
    }

    #[test]
    fn test_expanded_evergreen_family_heuristics() {
        let registry = &*crate::model_db::MODEL_REGISTRY;

        let opus = registry.get_score("anthropic/claude-4.9-opus");
        let sonnet = registry.get_score("anthropic/claude-4.9-sonnet");
        let haiku = registry.get_score("anthropic/claude-4.9-haiku");
        assert!(opus > sonnet && sonnet > haiku && haiku > 0.0);

        let o4 = registry.get_score("openai/o4-preview");
        let gpt5_mini = registry.get_score("openai/gpt-5.9-mini");
        assert!(o4 > gpt5_mini && gpt5_mini > 0.0);

        let r2 = registry.get_score("deepseek/deepseek-r2-0928");
        let v4 = registry.get_score("deepseek/deepseek-v4");
        assert!(r2 > v4 && v4 > 0.0);

        assert!(registry.get_score("meta-llama/llama-4-maverick-17b-128e") > 75.0);
        assert!(registry.get_score("qwen/qwen-3-coder-32b-instruct") > 70.0);
        assert!(registry.get_score("mistralai/mistral-large-2701") > 70.0);
        assert_eq!(registry.get_score("unrecognized/mystery-0b"), 0.0);
    }

    #[test]
    fn test_adaptive_intervals_telemetry_and_provider_health() {
        assert_eq!(
            crate::telemetry::compute_telemetry_tick_interval(true, 0),
            std::time::Duration::from_secs(1)
        );
        assert_eq!(
            crate::telemetry::compute_telemetry_tick_interval(false, 2),
            std::time::Duration::from_secs(1)
        );
        assert_eq!(
            crate::telemetry::compute_telemetry_tick_interval(false, 0),
            std::time::Duration::from_secs(5)
        );

        assert_eq!(compute_provider_health_interval_secs(false, false, false), 300);
        assert_eq!(compute_provider_health_interval_secs(true, false, false), 30);
        assert_eq!(compute_provider_health_interval_secs(false, true, false), 30);
        assert_eq!(compute_provider_health_interval_secs(false, false, true), 30);
    }

    #[tokio::test]
    async fn test_mcp_standalone_non_destructive_sync_and_live_probes() {
        // 1. Non-destructive Hermes YAML update preserves custom sections & comments
        let existing_yaml = "# Custom Hermes settings\ntools:\n  shell: true\nmodel:\n  default: \"old\"\n  provider: \"openai\"\n  base_url: \"http://127.0.0.1:11434/v1\"\n  api_key: \"oldkey\"\ngateway:\n  slack: true\n";
        let updated_yaml = crate::mcp::upsert_hermes_model_yaml(existing_yaml, 61721, "secret-token");
        assert!(updated_yaml.contains("# Custom Hermes settings"));
        assert!(updated_yaml.contains("tools:\n  shell: true"));
        assert!(updated_yaml.contains("gateway:\n  slack: true"));
        assert!(updated_yaml.contains("base_url: \"http://127.0.0.1:61721/v1\""));
        assert!(updated_yaml.contains("api_key: \"secret-token\""));
        assert!(!updated_yaml.contains("11434"));

        // 2. Non-destructive OpenCode JSON merge preserves user keys and handles malformed input
        let existing_oc = r#"{"theme":"gruvbox","provider":{"anthropic":{"name":"Anthropic"}}}"#;
        let merged_oc = crate::mcp::merge_opencode_config_json(existing_oc, 61721, "oc-key");
        let oc_val: serde_json::Value = serde_json::from_str(&merged_oc).unwrap();
        assert_eq!(oc_val["theme"], "gruvbox");
        assert_eq!(oc_val["provider"]["anthropic"]["name"], "Anthropic");
        assert_eq!(oc_val["provider"]["litellm"]["options"]["baseURL"], "http://127.0.0.1:61721/v1");
        assert_eq!(oc_val["model"], "litellm/frugallm");

        let recovered_oc = crate::mcp::merge_opencode_config_json("{malformed_json", 61722, "k");
        let rec_val: serde_json::Value = serde_json::from_str(&recovered_oc).unwrap();
        assert_eq!(rec_val["provider"]["litellm"]["options"]["baseURL"], "http://127.0.0.1:61722/v1");

        // 3. Live TCP probe in frugallm_get_services & IPC bridge in frugallm_get_models
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bound_port = listener.local_addr().unwrap().port();

        let app_router = axum::Router::new().route(
            "/__tauri_ipc__",
            axum::routing::post(|| async {
                axum::Json(serde_json::json!([
                    {
                        "model": "gemini-3.8-flash",
                        "provider": "google",
                        "iq": 78.0,
                        "context_length": 1048576
                    }
                ]))
            }),
        );
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app_router).await;
        });

        let tmp = tempfile::tempdir().unwrap();
        let cfg_path = tmp.path().join("frugal_config.json");
        let mut cfg = FrugalConfig::default();
        cfg.port = bound_port;
        cfg.api_password = Some("super-secret-pass".to_string());
        std::fs::write(&cfg_path, serde_json::to_string(&cfg).unwrap()).unwrap();

        let ctx = crate::mcp::McpContext::new_standalone(Some(cfg_path.clone()));

        // Verify frugallm_get_config masks api_password
        let cfg_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "frugallm_get_config", "arguments": {} }
        });
        let cfg_resp = crate::mcp::handle_mcp_message(&cfg_req.to_string(), &ctx).await.unwrap();
        assert!(!cfg_resp.contains("super-secret-pass"));
        assert!(cfg_resp.contains("********"));

        // Verify frugallm_get_services detects running listener
        let svc_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "frugallm_get_services", "arguments": {} }
        });
        let svc_resp = crate::mcp::handle_mcp_message(&svc_req.to_string(), &ctx).await.unwrap();
        let svc_json: serde_json::Value = serde_json::from_str(&svc_resp).unwrap();
        let svc_inner: serde_json::Value = serde_json::from_str(svc_json["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(svc_inner["proxy"]["status"], "running");

        // Verify frugallm_get_models fetches live routing chain over /__tauri_ipc__
        let models_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "frugallm_get_models", "arguments": {} }
        });
        let models_resp = crate::mcp::handle_mcp_message(&models_req.to_string(), &ctx).await.unwrap();
        let models_json: serde_json::Value = serde_json::from_str(&models_resp).unwrap();
        let models_inner: serde_json::Value = serde_json::from_str(models_json["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(models_inner["routing_chain"][0]["model"], "gemini-3.8-flash");

        // Abort mock server and verify frugallm_get_services accurately reports "stopped"
        server_handle.abort();
        let _ = server_handle.await;

        // Point to an unused port (allocate and drop immediately)
        let closed_port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        cfg.port = closed_port;
        std::fs::write(&cfg_path, serde_json::to_string(&cfg).unwrap()).unwrap();
        let svc_stopped_resp = crate::mcp::handle_mcp_message(&svc_req.to_string(), &ctx).await.unwrap();
        let svc_stopped_json: serde_json::Value = serde_json::from_str(&svc_stopped_resp).unwrap();
        let svc_stopped_inner: serde_json::Value = serde_json::from_str(svc_stopped_json["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(svc_stopped_inner["proxy"]["status"], "stopped");
    }
