#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use f75_device::{
    ConnectionState, DeviceService, DeviceSnapshot, FnLayerSnapshot, FnMappingIntent,
    LightingIntent, PowerPolicy,
};
use f75_profile::{LightingProfile, ProfileDraft, ProfileStore};
use std::time::Instant;
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager, State};

#[cfg(windows)]
use windows_sys::Win32::Foundation::FILETIME;
#[cfg(windows)]
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
#[cfg(windows)]
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_READOBJECTS, OpenInputDesktop,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

struct AppState {
    device: Mutex<DeviceService>,
    metrics: Mutex<RuntimeMetrics>,
}

struct RuntimeMetrics {
    started: Instant,
    snapshot_queries: u64,
    first_connected_ms: Option<u64>,
    last_snapshot_ms: Option<u64>,
    max_snapshot_ms: u64,
    apply_attempts: u64,
    apply_successes: u64,
    last_apply_ms: Option<u64>,
    max_apply_ms: u64,
}

impl RuntimeMetrics {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            snapshot_queries: 0,
            first_connected_ms: None,
            last_snapshot_ms: None,
            max_snapshot_ms: 0,
            apply_attempts: 0,
            apply_successes: 0,
            last_apply_ms: None,
            max_apply_ms: 0,
        }
    }

    fn record_snapshot(&mut self, snapshot: &DeviceSnapshot, elapsed_ms: u64) {
        self.snapshot_queries += 1;
        self.last_snapshot_ms = Some(elapsed_ms);
        self.max_snapshot_ms = self.max_snapshot_ms.max(elapsed_ms);
        if snapshot.state == ConnectionState::Connected && self.first_connected_ms.is_none() {
            self.first_connected_ms = Some(self.started.elapsed().as_millis() as u64);
        }
    }

    fn record_apply(&mut self, succeeded: bool, elapsed_ms: u64) {
        self.apply_attempts += 1;
        self.apply_successes += u64::from(succeeded);
        self.last_apply_ms = Some(elapsed_ms);
        self.max_apply_ms = self.max_apply_ms.max(elapsed_ms);
    }

    fn as_json(&self) -> serde_json::Value {
        serde_json::json!({
            "processUptimeMs": self.started.elapsed().as_millis() as u64,
            "snapshotQueries": self.snapshot_queries,
            "firstConnectedMs": self.first_connected_ms,
            "lastSnapshotMs": self.last_snapshot_ms,
            "maxSnapshotMs": self.max_snapshot_ms,
            "applyAttempts": self.apply_attempts,
            "applySuccesses": self.apply_successes,
            "lastApplyMs": self.last_apply_ms,
            "maxApplyMs": self.max_apply_ms,
            "scope": "local process timings only; no telemetry is sent"
        })
    }
}

fn with_device<T>(
    state: &State<'_, AppState>,
    operation: impl FnOnce(&mut DeviceService) -> T,
) -> Result<T, String> {
    let mut device = state
        .device
        .lock()
        .map_err(|_| "device service lock was poisoned".to_owned())?;
    Ok(operation(&mut device))
}

#[tauri::command]
fn get_device_snapshot(state: State<'_, AppState>) -> Result<DeviceSnapshot, String> {
    let started = Instant::now();
    let snapshot = with_device(&state, DeviceService::snapshot)?;
    let elapsed_ms = started.elapsed().as_millis() as u64;
    state
        .metrics
        .lock()
        .map_err(|_| "runtime metrics lock was poisoned".to_owned())?
        .record_snapshot(&snapshot, elapsed_ms);
    Ok(snapshot)
}

#[tauri::command]
fn apply_lighting(
    intent: LightingIntent,
    state: State<'_, AppState>,
) -> Result<DeviceSnapshot, String> {
    let started = Instant::now();
    let result = with_device(&state, |device| {
        device
            .apply_lighting(intent)
            .map_err(|error| error.to_string())
    })?;
    let elapsed_ms = started.elapsed().as_millis() as u64;
    state
        .metrics
        .lock()
        .map_err(|_| "runtime metrics lock was poisoned".to_owned())?
        .record_apply(result.is_ok(), elapsed_ms);
    result
}

#[tauri::command]
fn apply_onboard_effect(code: u8, state: State<'_, AppState>) -> Result<DeviceSnapshot, String> {
    with_device(&state, |device| {
        device
            .apply_onboard_effect(code)
            .map_err(|error| error.to_string())
    })?
}

#[tauri::command]
fn stop_live_control(state: State<'_, AppState>) -> Result<DeviceSnapshot, String> {
    with_device(&state, DeviceService::stop_live_control)
}

#[tauri::command]
fn suspend_live_control(state: State<'_, AppState>) -> Result<DeviceSnapshot, String> {
    with_device(&state, DeviceService::suspend_live_control)
}

#[tauri::command]
fn get_power_policy(state: State<'_, AppState>) -> Result<PowerPolicy, String> {
    with_device(&state, |device| device.power_policy())
}

#[tauri::command]
fn set_power_policy(
    policy: PowerPolicy,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<PowerPolicy, String> {
    let validated = with_device(&state, |device| {
        device
            .set_power_policy(policy)
            .map_err(|error| error.to_string())
    })??;
    persist_power_policy(&app, validated)?;
    Ok(validated)
}

fn profile_store(app: &AppHandle) -> Result<ProfileStore, String> {
    let directory = app
        .path()
        .app_config_dir()
        .map_err(|error| format!("could not locate the app configuration directory: {error}"))?
        .join("profiles");
    Ok(ProfileStore::at(directory))
}

fn settings_directory(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|directory| directory.join("settings"))
        .map_err(|error| format!("could not locate the app configuration directory: {error}"))
}

fn load_power_policy(app: &AppHandle) -> Option<PowerPolicy> {
    let path = settings_directory(app).ok()?.join("power-policy.json");
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn persist_power_policy(app: &AppHandle, policy: PowerPolicy) -> Result<(), String> {
    let directory = settings_directory(app)?;
    fs::create_dir_all(&directory)
        .map_err(|error| format!("could not create the settings directory: {error}"))?;
    let target = directory.join("power-policy.json");
    let temporary = directory.join("power-policy.next.json");
    let json = serde_json::to_vec_pretty(&policy)
        .map_err(|error| format!("could not serialize the power policy: {error}"))?;
    fs::write(&temporary, json)
        .map_err(|error| format!("could not stage the power policy: {error}"))?;
    fs::rename(&temporary, &target)
        .map_err(|error| format!("could not save the power policy: {error}"))
}

fn fn_backup_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(settings_directory(app)?.join("fn-layer-backup.bin"))
}

fn persist_fn_backup_if_absent(app: &AppHandle, record: &[u8]) -> Result<(), String> {
    let target = fn_backup_path(app)?;
    if target.exists() {
        return Ok(());
    }
    let directory = settings_directory(app)?;
    fs::create_dir_all(&directory)
        .map_err(|error| format!("could not create the settings directory: {error}"))?;
    let temporary = directory.join("fn-layer-backup.next.bin");
    fs::write(&temporary, record)
        .map_err(|error| format!("could not stage the Fn-layer backup: {error}"))?;
    fs::rename(&temporary, &target)
        .map_err(|error| format!("could not save the Fn-layer backup: {error}"))
}

#[tauri::command]
fn get_fn_layer(state: State<'_, AppState>, app: AppHandle) -> Result<FnLayerSnapshot, String> {
    let mut snapshot = with_device(&state, |device| {
        device.read_fn_layer().map_err(|error| error.to_string())
    })??;
    snapshot.restore_available = fn_backup_path(&app)?.exists();
    Ok(snapshot)
}

#[tauri::command]
fn apply_fn_mapping(
    intent: FnMappingIntent,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<FnLayerSnapshot, String> {
    let original = with_device(&state, |device| {
        device
            .read_fn_record_for_backup()
            .map_err(|error| error.to_string())
    })??;
    persist_fn_backup_if_absent(&app, &original)?;
    let mut snapshot = with_device(&state, |device| {
        device
            .apply_fn_mapping(intent, &original)
            .map_err(|error| error.to_string())
    })??;
    snapshot.restore_available = true;
    Ok(snapshot)
}

#[tauri::command]
fn restore_fn_layer(state: State<'_, AppState>, app: AppHandle) -> Result<FnLayerSnapshot, String> {
    let path = fn_backup_path(&app)?;
    let saved = fs::read(&path)
        .map_err(|error| format!("could not read the saved Fn-layer backup: {error}"))?;
    let mut snapshot = with_device(&state, |device| {
        device
            .restore_fn_layer(&saved)
            .map_err(|error| error.to_string())
    })??;
    snapshot.restore_available = true;
    Ok(snapshot)
}

#[tauri::command]
fn list_profiles(app: AppHandle) -> Result<Vec<LightingProfile>, String> {
    profile_store(&app)?
        .list()
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn save_profile(draft: ProfileDraft, app: AppHandle) -> Result<LightingProfile, String> {
    profile_store(&app)?
        .save(draft)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn delete_profile(id: String, app: AppHandle) -> Result<(), String> {
    profile_store(&app)?
        .delete(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn reorder_profiles(ids: Vec<String>, app: AppHandle) -> Result<(), String> {
    profile_store(&app)?
        .reorder(&ids)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn export_profile(id: String, path: String, app: AppHandle) -> Result<(), String> {
    let json = profile_store(&app)?
        .export_json(&id)
        .map_err(|error| error.to_string())?;
    let target = PathBuf::from(path);
    if target.extension().and_then(|extension| extension.to_str()) != Some("json") {
        return Err("profile exports must use a .json extension".to_owned());
    }
    fs::write(&target, json)
        .map_err(|error| format!("could not export profile to {}: {error}", target.display()))
}

#[tauri::command]
fn import_profile(path: String, app: AppHandle) -> Result<LightingProfile, String> {
    let source = PathBuf::from(path);
    let json = fs::read_to_string(&source)
        .map_err(|error| format!("could not read profile from {}: {error}", source.display()))?;
    profile_store(&app)?
        .import_json(&json)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn export_diagnostics(
    path: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let target = PathBuf::from(path);
    let is_json = target
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
    if !is_json {
        return Err("diagnostic exports must use a .json extension".to_owned());
    }

    let snapshot = with_device(&state, DeviceService::snapshot)?;
    let policy = with_device(&state, |device| device.power_policy())?;
    let profiles = profile_store(&app)?
        .list()
        .map_err(|error| error.to_string())?;
    let package = app.package_info();
    let runtime = state
        .metrics
        .lock()
        .map_err(|_| "runtime metrics lock was poisoned".to_owned())?
        .as_json();
    let process = process_metrics();
    let document = serde_json::json!({
        "schemaVersion": 1,
        "generatedAtUtc": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "app": {
            "name": package.name,
            "version": package.version.to_string()
        },
        "system": {
            "operatingSystem": std::env::consts::OS,
            "architecture": std::env::consts::ARCH
        },
        "device": snapshot,
        "powerPolicy": policy,
        "profiles": {
            "count": profiles.len(),
            "contentIncluded": false
        },
        "runtime": runtime,
        "process": process,
        "protocol": {
            "transport": "2.4 GHz HID receiver",
            "vendorId": "0x3554",
            "productId": "0xFA09",
            "usagePage": "0xFF02",
            "usage": "0x0002",
            "reportId": "0x13",
            "verifiedWrites": [
                "non-persistent live solid lighting",
                "non-persistent live per-key lighting",
                "persistent onboard effect selection with exact acknowledgement and readback",
                "persistent Fn-layer standard key and media mapping with exact acknowledgement, readback, and local backup"
            ]
        },
        "privacy": {
            "rawHidPacketsIncluded": false,
            "profileNamesIncluded": false,
            "profileContentIncluded": false,
            "note": "Review this file before sharing it. F75 Studio diagnostics exclude key input and macro data."
        }
    });
    let json = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("could not serialize diagnostics: {error}"))?;
    fs::write(&target, json).map_err(|error| {
        format!(
            "could not export diagnostics to {}: {error}",
            target.display()
        )
    })
}

#[cfg(windows)]
fn filetime_ticks(value: FILETIME) -> u64 {
    (u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime)
}

#[cfg(windows)]
fn process_metrics() -> serde_json::Value {
    let process = unsafe { GetCurrentProcess() };
    let mut memory = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    let memory_available = unsafe {
        GetProcessMemoryInfo(
            process,
            &mut memory,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ) != 0
    };

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let cpu_available =
        unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) != 0 };
    let cpu_ms = cpu_available.then(|| (filetime_ticks(kernel) + filetime_ticks(user)) / 10_000);

    serde_json::json!({
        "workingSetBytes": memory_available.then_some(memory.WorkingSetSize as u64),
        "peakWorkingSetBytes": memory_available.then_some(memory.PeakWorkingSetSize as u64),
        "pagefileBytes": memory_available.then_some(memory.PagefileUsage as u64),
        "cpuTimeMs": cpu_ms,
        "scope": "current F75 Studio process only"
    })
}

#[cfg(not(windows))]
fn process_metrics() -> serde_json::Value {
    serde_json::json!({
        "available": false,
        "scope": "process metrics are currently implemented for Windows"
    })
}

#[cfg(windows)]
fn windows_session_locked() -> Option<bool> {
    let desktop = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if !desktop.is_null() {
        unsafe {
            CloseDesktop(desktop);
        }
        return Some(false);
    }

    // A locked interactive session exposes the secure Winlogon desktop, which
    // this normal user process cannot open. Ignore every other failure instead
    // of treating an API problem as a lock event.
    (std::io::Error::last_os_error().raw_os_error() == Some(5)).then_some(true)
}

#[cfg(windows)]
fn monitor_windows_session_lock(app: AppHandle) {
    std::thread::spawn(move || {
        let mut was_locked = windows_session_locked();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let locked = windows_session_locked();
            if locked == Some(true) && was_locked == Some(false) {
                let state = app.state::<AppState>();
                if let Ok(mut device) = state.device.lock() {
                    let _ = device.lock_live_control();
                }
            }
            if locked.is_some() {
                was_locked = locked;
            }
        }
    });
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            device: Mutex::new(DeviceService::new()),
            metrics: Mutex::new(RuntimeMetrics::new()),
        })
        .setup(|app| {
            if let Some(policy) = load_power_policy(app.handle()) {
                let state = app.state::<AppState>();
                if let Ok(mut device) = state.device.lock() {
                    let _ = device.set_power_policy(policy);
                }
            }
            #[cfg(windows)]
            monitor_windows_session_lock(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_device_snapshot,
            apply_lighting,
            apply_onboard_effect,
            get_fn_layer,
            apply_fn_mapping,
            restore_fn_layer,
            stop_live_control,
            suspend_live_control,
            get_power_policy,
            set_power_policy,
            list_profiles,
            save_profile,
            delete_profile,
            reorder_profiles,
            export_profile,
            import_profile,
            export_diagnostics
        ])
        .build(tauri::generate_context!())
        .expect("error while building F75 Studio");

    app.run(|app, event| {
        if matches!(
            event,
            tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
        ) {
            let state = app.state::<AppState>();
            if let Ok(mut device) = state.device.lock() {
                let _ = device.stop_live_control();
            }
        }
    });
}
