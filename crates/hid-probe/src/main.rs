use f75_capture::{CaptureContext, CaptureDirection, CaptureWriter, ReplayCapture, decode_hex};
use f75_protocol::{
    ModelIdentity, ProtocolError, Rgb, direct_per_key, direct_solid_color, model_query,
    parse_model_response,
    research::{
        LIGHTING_EFFECT_CODE_OFFSET, MATRIX_ACTION_LEN, MATRIX_RECORD_LEN, StaticRead,
        encode_lighting_record_candidate, encode_matrix_record_candidate,
        parse_lighting_record_candidate, parse_matrix_record_candidate,
        parse_onboard_snapshot_candidate, parse_static_read_chunk,
        parse_static_write_ack_candidate, reassemble_read_chunks, static_read_query,
    },
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_REPORT_TYPE, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS,
    HidD_FreePreparsedData, HidD_GetPreparsedData, HidP_Feature, HidP_GetButtonCaps, HidP_GetCaps,
    HidP_GetValueCaps, HidP_Input, HidP_Output, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

const KNOWN_IDS: &[(u16, u16, &str)] = &[
    (0x258a, 0x010c, "AULA F75 wired (standard Sinowealth batch)"),
    (0x3554, 0xfa09, "2.4 GHz wireless receiver"),
    (0x1a2c, 0x9407, "AULA F75 wired (alternate Semico batch)"),
];

fn label_for(vendor_id: u16, product_id: u16) -> &'static str {
    KNOWN_IDS
        .iter()
        .find_map(|(vid, pid, label)| (*vid == vendor_id && *pid == product_id).then_some(*label))
        .unwrap_or("unclassified HID device")
}

fn optional(value: Option<&str>) -> &str {
    value.unwrap_or("<not reported>")
}

struct CapabilityDetails {
    caps: HIDP_CAPS,
    report_fields: Vec<String>,
}

fn add_report_fields(
    preparsed: PHIDP_PREPARSED_DATA,
    report_type: HIDP_REPORT_TYPE,
    label: &str,
    button_count: u16,
    value_count: u16,
    fields: &mut Vec<String>,
) -> Result<(), String> {
    if button_count > 0 {
        let mut caps = vec![HIDP_BUTTON_CAPS::default(); usize::from(button_count)];
        let mut length = button_count;
        let status =
            unsafe { HidP_GetButtonCaps(report_type, caps.as_mut_ptr(), &mut length, preparsed) };
        if status != HIDP_STATUS_SUCCESS {
            return Err(format!(
                "HidP_GetButtonCaps({label}) failed with NTSTATUS 0x{status:08x}"
            ));
        }
        for cap in caps.into_iter().take(usize::from(length)) {
            fields.push(format!(
                "{label} button: report_id=0x{:02x} usage_page=0x{:04x} bit_field=0x{:04x} count={}",
                cap.ReportID, cap.UsagePage, cap.BitField, cap.ReportCount
            ));
        }
    }

    if value_count > 0 {
        let mut caps = vec![HIDP_VALUE_CAPS::default(); usize::from(value_count)];
        let mut length = value_count;
        let status =
            unsafe { HidP_GetValueCaps(report_type, caps.as_mut_ptr(), &mut length, preparsed) };
        if status != HIDP_STATUS_SUCCESS {
            return Err(format!(
                "HidP_GetValueCaps({label}) failed with NTSTATUS 0x{status:08x}"
            ));
        }
        for cap in caps.into_iter().take(usize::from(length)) {
            fields.push(format!(
                "{label} value: report_id=0x{:02x} usage_page=0x{:04x} bit_field=0x{:04x} bit_size={} count={}",
                cap.ReportID, cap.UsagePage, cap.BitField, cap.BitSize, cap.ReportCount
            ));
        }
    }

    Ok(())
}

fn read_caps(path: &CStr) -> Result<CapabilityDetails, String> {
    let mut wide_path: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    wide_path.push(0);

    // A zero desired-access handle is enough for HidD_GetPreparsedData and
    // avoids reading input reports or claiming the configuration endpoint.
    let handle = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        return Err(format!(
            "CreateFileW failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let result = (|| {
        let mut preparsed: PHIDP_PREPARSED_DATA = 0;
        if !unsafe { HidD_GetPreparsedData(handle, &mut preparsed) } {
            return Err(format!(
                "HidD_GetPreparsedData failed: {}",
                std::io::Error::last_os_error()
            ));
        }

        let mut caps = HIDP_CAPS::default();
        let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };

        if status != HIDP_STATUS_SUCCESS {
            unsafe {
                HidD_FreePreparsedData(preparsed);
            }
            return Err(format!("HidP_GetCaps failed with NTSTATUS 0x{status:08x}"));
        }

        let details = (|| {
            let mut report_fields = Vec::new();
            add_report_fields(
                preparsed,
                HidP_Input,
                "input",
                caps.NumberInputButtonCaps,
                caps.NumberInputValueCaps,
                &mut report_fields,
            )?;
            add_report_fields(
                preparsed,
                HidP_Output,
                "output",
                caps.NumberOutputButtonCaps,
                caps.NumberOutputValueCaps,
                &mut report_fields,
            )?;
            add_report_fields(
                preparsed,
                HidP_Feature,
                "feature",
                caps.NumberFeatureButtonCaps,
                caps.NumberFeatureValueCaps,
                &mut report_fields,
            )?;

            Ok(CapabilityDetails {
                caps,
                report_fields,
            })
        })();

        unsafe {
            HidD_FreePreparsedData(preparsed);
        }

        details
    })();

    unsafe {
        CloseHandle(handle);
    }

    result
}

fn print_device(device: &DeviceInfo) {
    println!("device");
    println!(
        "  id: {:04x}:{:04x}",
        device.vendor_id(),
        device.product_id()
    );
    println!(
        "  classification: {}",
        label_for(device.vendor_id(), device.product_id())
    );
    println!("  path: {}", device.path().to_string_lossy());
    println!("  interface: {}", device.interface_number());
    println!("  usage_page: 0x{:04x}", device.usage_page());
    println!("  usage: 0x{:04x}", device.usage());
    println!("  release: 0x{:04x}", device.release_number());
    println!("  manufacturer: {}", optional(device.manufacturer_string()));
    println!("  product: {}", optional(device.product_string()));
    println!("  serial: {}", optional(device.serial_number()));
    println!("  bus: {:?}", device.bus_type());

    match read_caps(device.path()) {
        Ok(details) => {
            let caps = details.caps;
            println!("  input_report_bytes: {}", caps.InputReportByteLength);
            println!("  output_report_bytes: {}", caps.OutputReportByteLength);
            println!("  feature_report_bytes: {}", caps.FeatureReportByteLength);
            println!(
                "  value_caps: input={} output={} feature={}",
                caps.NumberInputValueCaps, caps.NumberOutputValueCaps, caps.NumberFeatureValueCaps
            );
            println!(
                "  data_indices: input={} output={} feature={}",
                caps.NumberInputDataIndices,
                caps.NumberOutputDataIndices,
                caps.NumberFeatureDataIndices
            );
            for field in details.report_fields {
                println!("  report_field: {field}");
            }
        }
        Err(error) => println!("  caps_error: {error}"),
    }
}

fn read_receiver_status(api: &HidApi, device: &DeviceInfo) {
    if device.vendor_id() != 0x3554
        || device.product_id() != 0xfa09
        || device.usage_page() != 0xff04
        || device.usage() != 0x0002
    {
        return;
    }

    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("receiver_status_error: failed to open FF04 endpoint: {error}");
            return;
        }
    };

    // The descriptor declares report ID 0x06 with a seven-byte feature
    // payload. get_feature_report issues a USB/HID GET_REPORT request only.
    let mut report = [0_u8; 8];
    report[0] = 0x06;

    match hid.get_feature_report(&mut report) {
        Ok(length) => {
            let bytes = report[..length]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<Vec<_>>()
                .join(" ");
            println!("receiver_status_report: {bytes}");
        }
        Err(error) => println!("receiver_status_error: GET_REPORT failed: {error}"),
    }
}

fn record_capture(
    capture: &mut Option<&mut CaptureWriter>,
    direction: CaptureDirection,
    operation: &str,
    bytes: &[u8],
    result: impl Into<String>,
    elapsed: Option<Duration>,
) -> Result<(), String> {
    if let Some(writer) = capture.as_deref_mut() {
        writer
            .record(direction, operation, bytes, result, elapsed)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn query_model(
    hid: &HidDevice,
    attempts: usize,
    mut capture: Option<&mut CaptureWriter>,
) -> Result<ModelIdentity, String> {
    // Allow-listed, non-persistent Sinowealth wireless identity query.
    // Bytes 3..18 are intentionally zero. Byte 19 is the additive checksum
    // over bytes 0..18: 0x13 + 0x05 + 0x01 = 0x19.
    let request = model_query();

    let mut response = [0_u8; 20];
    for attempt in 1..=attempts {
        let started = Instant::now();
        match hid.write(&request) {
            Ok(20) => record_capture(
                &mut capture,
                CaptureDirection::Request,
                "model-query",
                &request,
                format!("attempt {attempt}: written"),
                Some(started.elapsed()),
            )?,
            Ok(length) => {
                record_capture(
                    &mut capture,
                    CaptureDirection::Request,
                    "model-query",
                    &request,
                    format!("attempt {attempt}: short write {length}/20"),
                    Some(started.elapsed()),
                )?;
                return Err(format!("short write ({length}/20 bytes)"));
            }
            Err(error) => {
                record_capture(
                    &mut capture,
                    CaptureDirection::Request,
                    "model-query",
                    &request,
                    format!("attempt {attempt}: write failed: {error}"),
                    Some(started.elapsed()),
                )?;
                return Err(format!("write failed: {error}"));
            }
        }

        match hid.read_timeout(&mut response, 250) {
            Ok(0) => {
                record_capture(
                    &mut capture,
                    CaptureDirection::Event,
                    "model-query",
                    &[],
                    format!("attempt {attempt}: timeout"),
                    Some(started.elapsed()),
                )?;
                if attempt == 1 || attempt == attempts || attempt % 10 == 0 {
                    println!("model_query_attempt_{attempt}: timed out");
                }
                thread::sleep(Duration::from_millis(50));
            }
            Ok(length) => {
                record_capture(
                    &mut capture,
                    CaptureDirection::Response,
                    "model-query",
                    &response[..length],
                    format!("attempt {attempt}: read {length} bytes"),
                    Some(started.elapsed()),
                )?;
                let bytes = response[..length]
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                println!("model_response: {bytes}");

                if length != 20 {
                    return Err(format!("unexpected response length {length}"));
                }

                return parse_model_response(&response).map_err(|error| error.to_string());
            }
            Err(error) => {
                record_capture(
                    &mut capture,
                    CaptureDirection::Event,
                    "model-query",
                    &[],
                    format!("attempt {attempt}: read failed: {error}"),
                    Some(started.elapsed()),
                )?;
                return Err(format!("read failed: {error}"));
            }
        }
    }

    Err(format!(
        "no response after {attempts} attempts; wake the keyboard with one keypress and retry"
    ))
}

fn is_wireless_config_endpoint(device: &DeviceInfo) -> bool {
    device.vendor_id() == 0x3554
        && device.product_id() == 0xfa09
        && device.usage_page() == 0xff02
        && device.usage() == 0x0002
}

fn is_known_wired_device(device: &DeviceInfo) -> bool {
    matches!(
        (device.vendor_id(), device.product_id()),
        (0x258a, 0x010c) | (0x1a2c, 0x9407)
    )
}

fn capture_endpoint_inventory(
    device: &DeviceInfo,
    capture: &mut Option<&mut CaptureWriter>,
) -> Result<(), String> {
    let report_sizes = match read_caps(device.path()) {
        Ok(details) => format!(
            "reports input={} output={} feature={}",
            details.caps.InputReportByteLength,
            details.caps.OutputReportByteLength,
            details.caps.FeatureReportByteLength
        ),
        Err(error) => format!("report caps unavailable: {error}"),
    };
    record_capture(
        capture,
        CaptureDirection::Event,
        "endpoint-inventory",
        &[],
        format!(
            "{:04x}:{:04x} interface={} usage={:04x}:{:04x} release={:04x}; {}",
            device.vendor_id(),
            device.product_id(),
            device.interface_number(),
            device.usage_page(),
            device.usage(),
            device.release_number(),
            report_sizes
        ),
        None,
    )
}

fn detect_model(api: &HidApi, device: &DeviceInfo, capture: Option<&mut CaptureWriter>) {
    if !is_wireless_config_endpoint(device) {
        return;
    }

    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("model_query_error: failed to open FF02 endpoint: {error}");
            return;
        }
    };

    match query_model(&hid, 3, capture) {
        Ok(identity) => {
            println!("model_id: 0x{:02x}", identity.model.id());
            println!("model_name: {}", identity.model);
            println!("model_variant: {}", identity.variant);
            println!(
                "model_signature: {}",
                identity
                    .signature
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            println!("profile_revision: 0x{:02x}", identity.profile_revision);
            println!("model_checksum: valid");
        }
        Err(error) => println!("model_query_error: {error}"),
    }
}

fn run_rgb_smoke(api: &HidApi, device: &DeviceInfo, mut capture: Option<&mut CaptureWriter>) {
    if !is_wireless_config_endpoint(device) {
        return;
    }

    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("rgb_smoke_error: failed to open FF02 endpoint: {error}");
            return;
        }
    };

    let identity = match query_model(&hid, 3, capture.as_deref_mut()) {
        Ok(identity) => identity,
        Err(error) => {
            println!("rgb_smoke_error: model verification failed: {error}");
            return;
        }
    };

    if !identity.supports_verified_wireless_writes() {
        println!(
            "rgb_smoke_error: refusing RGB writes to unexpected model {}",
            identity.model
        );
        return;
    }

    let steps = [
        ("bright red", Rgb::new(255, 0, 0)),
        ("bright green", Rgb::new(0, 255, 0)),
        ("bright blue", Rgb::new(0, 0, 255)),
        ("dim blue", Rgb::new(0, 0, 24)),
        ("bright blue", Rgb::new(0, 0, 255)),
    ];

    println!("rgb_smoke_model: {}", identity.model);
    for (label, color) in steps {
        println!("rgb_smoke_step: {label}");
        let report = direct_solid_color(color);

        for _ in 0..16 {
            let started = Instant::now();
            match hid.write(&report) {
                Ok(20) => {
                    if let Err(error) = record_capture(
                        &mut capture,
                        CaptureDirection::Request,
                        "direct-solid",
                        &report,
                        format!("written: {label}"),
                        Some(started.elapsed()),
                    ) {
                        println!("rgb_smoke_error: {error}");
                        return;
                    }
                }
                Ok(length) => {
                    println!("rgb_smoke_error: short write ({length}/20 bytes)");
                    return;
                }
                Err(error) => {
                    println!("rgb_smoke_error: write failed: {error}");
                    return;
                }
            }
            thread::sleep(Duration::from_millis(80));
        }
    }

    println!("rgb_smoke_step: stopped direct-mode keepalive; waiting for onboard effect");
    thread::sleep(Duration::from_millis(1500));
    println!("rgb_smoke_complete: true");
}

fn send_direct_frame(
    hid: &HidDevice,
    reports: &[[u8; 20]],
    refreshes: usize,
    mut capture: Option<&mut CaptureWriter>,
    operation: &str,
) -> Result<(), String> {
    for _ in 0..refreshes {
        for report in reports {
            let started = Instant::now();
            match hid.write(report) {
                Ok(20) => record_capture(
                    &mut capture,
                    CaptureDirection::Request,
                    operation,
                    report,
                    "written",
                    Some(started.elapsed()),
                )?,
                Ok(length) => return Err(format!("short write ({length}/20 bytes)")),
                Err(error) => return Err(format!("write failed: {error}")),
            }
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(75));
    }
    Ok(())
}

fn run_per_key_smoke(api: &HidApi, device: &DeviceInfo, mut capture: Option<&mut CaptureWriter>) {
    if !is_wireless_config_endpoint(device) {
        return;
    }

    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("per_key_smoke_error: failed to open FF02 endpoint: {error}");
            return;
        }
    };

    let identity = match query_model(&hid, 50, capture.as_deref_mut()) {
        Ok(identity) => identity,
        Err(error) => {
            println!("per_key_smoke_error: model verification failed: {error}");
            return;
        }
    };
    if !identity.supports_verified_wireless_writes() {
        println!(
            "per_key_smoke_error: refusing RGB writes to unexpected model {}",
            identity.model
        );
        return;
    }

    let esc = [0_u8];
    let space = [35_u8];
    let two_key_frame = match direct_per_key(&[
        (Rgb::new(255, 0, 0), esc.as_slice()),
        (Rgb::new(0, 0, 255), space.as_slice()),
    ]) {
        Ok(frame) => frame,
        Err(error) => {
            println!("per_key_smoke_error: {error}");
            return;
        }
    };

    println!("per_key_smoke_step: Esc red, Space blue, other keys off");
    if let Err(error) = send_direct_frame(
        &hid,
        &two_key_frame,
        25,
        capture.as_deref_mut(),
        "direct-per-key-two-key",
    ) {
        println!("per_key_smoke_error: {error}");
        return;
    }

    // The F75 matrix is column-major. There is no physical key at index 6:
    // the gap between Esc and F1 occupies that matrix position.
    let top_row = [0_u8, 12, 18, 24, 30, 36, 42, 48, 54, 60, 66, 72, 78];
    println!("per_key_smoke_step: white chase across Esc and F1-F12");
    for _ in 0..2 {
        for led_index in top_row {
            let selected = [led_index];
            let frame = match direct_per_key(&[(Rgb::new(255, 255, 255), selected.as_slice())]) {
                Ok(frame) => frame,
                Err(error) => {
                    println!("per_key_smoke_error: {error}");
                    return;
                }
            };
            if let Err(error) = send_direct_frame(
                &hid,
                &frame,
                2,
                capture.as_deref_mut(),
                "direct-per-key-chase",
            ) {
                println!("per_key_smoke_error: {error}");
                return;
            }
        }
    }

    println!("per_key_smoke_step: stopped direct mode; waiting for onboard effect");
    thread::sleep(Duration::from_millis(1500));
    println!("per_key_smoke_complete: true");
}

fn run_report_rate_benchmark(
    api: &HidApi,
    device: &DeviceInfo,
    mut capture: Option<&mut CaptureWriter>,
) {
    if !is_wireless_config_endpoint(device) {
        return;
    }

    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("report_rate_error: failed to open FF02 endpoint: {error}");
            return;
        }
    };
    let identity = match query_model(&hid, 50, capture.as_deref_mut()) {
        Ok(identity) => identity,
        Err(error) => {
            println!("report_rate_error: model verification failed: {error}");
            return;
        }
    };
    if !identity.supports_verified_wireless_writes() {
        println!(
            "report_rate_error: refusing live writes to unverified variant {}",
            identity.variant
        );
        return;
    }

    let report = direct_solid_color(Rgb::new(255, 80, 20));
    let rates = [10_u32, 20, 40, 60, 80];
    const STAGE_SECONDS: u32 = 2;

    println!("report_rate_model: {}", identity.model);
    println!("report_rate_effect: verified non-persistent solid orange");
    println!("report_rate_stage_seconds: {STAGE_SECONDS}");
    for rate in rates {
        let attempts = rate * STAGE_SECONDS;
        let stage_started = Instant::now();
        let mut write_times = Vec::with_capacity(attempts as usize);

        for index in 0..attempts {
            let target =
                stage_started + Duration::from_secs_f64(f64::from(index) / f64::from(rate));
            if let Some(remaining) = target.checked_duration_since(Instant::now()) {
                thread::sleep(remaining);
            }

            let write_started = Instant::now();
            match hid.write(&report) {
                Ok(20) => {
                    let elapsed = write_started.elapsed();
                    write_times.push(elapsed);
                    if let Err(error) = record_capture(
                        &mut capture,
                        CaptureDirection::Request,
                        "report-rate-benchmark",
                        &report,
                        format!("target {rate} reports/s"),
                        Some(elapsed),
                    ) {
                        println!("report_rate_error: {error}");
                        return;
                    }
                }
                Ok(length) => {
                    println!(
                        "report_rate_error: target={rate} short write ({length}/20 bytes); benchmark stopped"
                    );
                    return;
                }
                Err(error) => {
                    println!(
                        "report_rate_error: target={rate} write failed: {error}; benchmark stopped"
                    );
                    return;
                }
            }
        }

        write_times.sort_unstable();
        let average_ms = write_times.iter().map(Duration::as_secs_f64).sum::<f64>() * 1000.0
            / write_times.len() as f64;
        let p95_index = (write_times.len() * 95).div_ceil(100).saturating_sub(1);
        let p95_ms = write_times[p95_index].as_secs_f64() * 1000.0;
        let elapsed = stage_started.elapsed().as_secs_f64();
        let achieved = write_times.len() as f64 / elapsed;
        println!(
            "report_rate_stage: target={rate} attempted={} succeeded={} achieved={achieved:.2} average_write_ms={average_ms:.3} p95_write_ms={p95_ms:.3}",
            attempts,
            write_times.len()
        );
    }

    println!("report_rate_step: stopped direct-mode keepalive; waiting for onboard effect");
    thread::sleep(Duration::from_millis(1500));
    println!("report_rate_complete: true");
}

fn run_static_read(
    api: &HidApi,
    device: &DeviceInfo,
    kind: StaticRead,
    mut capture: Option<&mut CaptureWriter>,
) {
    if !is_wireless_config_endpoint(device) {
        return;
    }
    let operation = kind.operation();
    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("{operation}_error: failed to open FF02 endpoint: {error}");
            return;
        }
    };
    let identity = match query_model(&hid, 50, capture.as_deref_mut()) {
        Ok(identity) => identity,
        Err(error) => {
            println!("{operation}_error: model verification failed: {error}");
            return;
        }
    };
    if !identity.supports_verified_wireless_writes() {
        println!(
            "{operation}_error: refusing research query for unverified variant {}",
            identity.variant
        );
        return;
    }

    let drain_started = Instant::now();
    for _ in 0..64 {
        let mut pending = [0_u8; 20];
        match hid.read_timeout(&mut pending, 10) {
            Ok(0) => break,
            Ok(20) => {
                let captured_bytes: &[u8] = if kind == StaticRead::Macro {
                    &[]
                } else {
                    &pending
                };
                let _ = record_capture(
                    &mut capture,
                    CaptureDirection::Event,
                    operation,
                    captured_bytes,
                    if kind == StaticRead::Macro {
                        "drained pending packet; bytes redacted for macro privacy"
                    } else {
                        "drained pending packet before query"
                    },
                    Some(drain_started.elapsed()),
                );
            }
            Ok(length) => {
                println!("{operation}_error: unexpected pending response length {length}");
                return;
            }
            Err(error) => {
                println!("{operation}_error: failed while draining pending responses: {error}");
                return;
            }
        }
    }

    let request = match static_read_query(kind) {
        Ok(request) => request,
        Err(error) => {
            println!("{operation}_error: {error}");
            return;
        }
    };
    let started = Instant::now();
    match hid.write(&request) {
        Ok(20) => {
            if let Err(error) = record_capture(
                &mut capture,
                CaptureDirection::Request,
                operation,
                &request,
                "static-analysis candidate written",
                Some(started.elapsed()),
            ) {
                println!("{operation}_error: {error}");
                return;
            }
        }
        Ok(length) => {
            println!("{operation}_error: short write ({length}/20 bytes)");
            return;
        }
        Err(error) => {
            println!("{operation}_error: write failed: {error}");
            return;
        }
    }

    let mut chunks = BTreeMap::<u8, Vec<u8>>::new();
    let mut expected_count = None;
    let mut timeouts = 0;
    let mut unexpected_commands = 0;
    while chunks.len() < usize::from(expected_count.unwrap_or(1))
        && timeouts < 5
        && unexpected_commands < 8
    {
        let mut response = [0_u8; 20];
        match hid.read_timeout(&mut response, 500) {
            Ok(0) => {
                timeouts += 1;
                let _ = record_capture(
                    &mut capture,
                    CaptureDirection::Event,
                    operation,
                    &[],
                    format!("timeout {timeouts}/5"),
                    Some(started.elapsed()),
                );
            }
            Ok(20) => {
                let captured_bytes: &[u8] = if kind == StaticRead::Macro {
                    &[]
                } else {
                    &response
                };
                if let Err(error) = record_capture(
                    &mut capture,
                    CaptureDirection::Response,
                    operation,
                    captured_bytes,
                    if kind == StaticRead::Macro {
                        "macro response bytes redacted; validation follows"
                    } else {
                        "received; validation follows"
                    },
                    Some(started.elapsed()),
                ) {
                    println!("{operation}_error: {error}");
                    return;
                }
                let chunk = match parse_static_read_chunk(&response, kind) {
                    Ok(chunk) => chunk,
                    Err(ProtocolError::WrongCommand(command)) => {
                        unexpected_commands += 1;
                        let _ = record_capture(
                            &mut capture,
                            CaptureDirection::Event,
                            operation,
                            &[],
                            format!(
                                "ignored mismatched response command 0x{command:02x}; expected 0x{:02x}",
                                kind.response_command()
                            ),
                            Some(started.elapsed()),
                        );
                        continue;
                    }
                    Err(error) => {
                        println!("{operation}_error: invalid response: {error}");
                        return;
                    }
                };
                if expected_count.is_some_and(|count| count != chunk.packet_count) {
                    println!("{operation}_error: packet count changed during response");
                    return;
                }
                expected_count = Some(chunk.packet_count);
                let packet_index = chunk.packet_index;
                chunks.insert(packet_index, chunk.payload);
                if let Err(error) = record_capture(
                    &mut capture,
                    CaptureDirection::Event,
                    operation,
                    &[],
                    format!(
                        "validated packet {}/{}",
                        packet_index + 1,
                        expected_count.unwrap_or(0)
                    ),
                    Some(started.elapsed()),
                ) {
                    println!("{operation}_error: {error}");
                    return;
                }
            }
            Ok(length) => {
                println!("{operation}_error: unexpected response length {length}");
                return;
            }
            Err(error) => {
                println!("{operation}_error: read failed: {error}");
                return;
            }
        }
    }

    let Some(packet_count) = expected_count else {
        println!(
            "{operation}_error: no matching response after {timeouts} timeouts and {unexpected_commands} mismatched command(s)"
        );
        return;
    };
    if chunks.len() != usize::from(packet_count) {
        println!(
            "{operation}_error: incomplete response ({}/{} packets)",
            chunks.len(),
            packet_count
        );
        return;
    }
    let payload = chunks.into_values().flatten().collect::<Vec<_>>();
    println!("{operation}_packets: {packet_count}");
    println!("{operation}_bytes: {}", payload.len());
    if kind != StaticRead::Macro {
        println!(
            "{operation}_payload: {}",
            payload
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    } else {
        println!("{operation}_payload: hidden because macro data may contain personal input");
    }
}

fn read_lighting_payload_candidate(
    hid: &HidDevice,
    capture: &mut Option<&mut CaptureWriter>,
    operation: &str,
) -> Result<Vec<u8>, String> {
    let drain_started = Instant::now();
    for _ in 0..64 {
        let mut pending = [0_u8; 20];
        match hid.read_timeout(&mut pending, 10) {
            Ok(0) => break,
            Ok(20) => record_capture(
                capture,
                CaptureDirection::Event,
                operation,
                &pending,
                "drained pending packet before query",
                Some(drain_started.elapsed()),
            )?,
            Ok(length) => {
                return Err(format!("unexpected pending response length {length}"));
            }
            Err(error) => return Err(format!("failed while draining responses: {error}")),
        }
    }

    let request = static_read_query(StaticRead::Lighting).map_err(|error| error.to_string())?;
    let started = Instant::now();
    match hid.write(&request) {
        Ok(20) => record_capture(
            capture,
            CaptureDirection::Request,
            operation,
            &request,
            "lighting record query written",
            Some(started.elapsed()),
        )?,
        Ok(length) => return Err(format!("short query write ({length}/20 bytes)")),
        Err(error) => return Err(format!("query write failed: {error}")),
    }

    let mut chunks = Vec::new();
    let mut expected_count = None;
    let mut timeouts = 0;
    let mut ignored = 0;
    while chunks.len() < usize::from(expected_count.unwrap_or(1)) && timeouts < 5 && ignored < 20 {
        let mut response = [0_u8; 20];
        match hid.read_timeout(&mut response, 500) {
            Ok(0) => {
                timeouts += 1;
                record_capture(
                    capture,
                    CaptureDirection::Event,
                    operation,
                    &[],
                    format!("timeout {timeouts}/5"),
                    Some(started.elapsed()),
                )?;
            }
            Ok(20) => {
                record_capture(
                    capture,
                    CaptureDirection::Response,
                    operation,
                    &response,
                    "received; validation follows",
                    Some(started.elapsed()),
                )?;
                match parse_static_read_chunk(&response, StaticRead::Lighting) {
                    Ok(chunk) => {
                        if expected_count.is_some_and(|count| count != chunk.packet_count) {
                            return Err("packet count changed during response".to_owned());
                        }
                        expected_count = Some(chunk.packet_count);
                        chunks.push(chunk);
                    }
                    Err(ProtocolError::WrongCommand(command)) => {
                        ignored += 1;
                        record_capture(
                            capture,
                            CaptureDirection::Event,
                            operation,
                            &[],
                            format!("ignored command 0x{command:02x}"),
                            Some(started.elapsed()),
                        )?;
                    }
                    Err(error) => return Err(format!("invalid response: {error}")),
                }
            }
            Ok(length) => return Err(format!("unexpected response length {length}")),
            Err(error) => return Err(format!("read failed: {error}")),
        }
    }

    let payload = reassemble_read_chunks(chunks).map_err(|error| error.to_string())?;
    if payload.len() != f75_protocol::research::LIGHTING_RECORD_LEN {
        return Err(format!(
            "lighting record length changed: expected {}, got {}",
            f75_protocol::research::LIGHTING_RECORD_LEN,
            payload.len()
        ));
    }
    Ok(payload)
}

fn write_lighting_identity_candidate(
    hid: &HidDevice,
    payload: &[u8],
    capture: &mut Option<&mut CaptureWriter>,
    operation: &str,
) -> Result<(), String> {
    let reports = encode_lighting_record_candidate(payload).map_err(|error| error.to_string())?;
    for (packet_index, report) in reports.iter().enumerate() {
        let started = Instant::now();
        match hid.write(report) {
            Ok(20) => record_capture(
                capture,
                CaptureDirection::Request,
                operation,
                report,
                format!("exact record packet {}/{}", packet_index + 1, reports.len()),
                Some(started.elapsed()),
            )?,
            Ok(length) => {
                return Err(format!(
                    "packet {packet_index} short write ({length}/20 bytes)"
                ));
            }
            Err(error) => return Err(format!("packet {packet_index} write failed: {error}")),
        }

        let mut acknowledged = false;
        for attempt in 1..=20 {
            let mut response = [0_u8; 20];
            match hid.read_timeout(&mut response, 1000) {
                Ok(0) => {
                    record_capture(
                        capture,
                        CaptureDirection::Event,
                        operation,
                        &[],
                        format!("packet {packet_index} acknowledgement timeout {attempt}/20"),
                        Some(started.elapsed()),
                    )?;
                }
                Ok(20) => {
                    record_capture(
                        capture,
                        CaptureDirection::Response,
                        operation,
                        &response,
                        format!("packet {packet_index} acknowledgement candidate"),
                        Some(started.elapsed()),
                    )?;
                    match parse_static_write_ack_candidate(&response, 0x04, packet_index as u8) {
                        Ok(()) => {
                            if response != *report {
                                return Err(format!(
                                    "packet {packet_index} acknowledgement was not an exact report echo"
                                ));
                            }
                            acknowledged = true;
                            break;
                        }
                        Err(ProtocolError::WrongCommand(_)) => continue,
                        Err(error) => {
                            return Err(format!(
                                "packet {packet_index} acknowledgement rejected: {error}"
                            ));
                        }
                    }
                }
                Ok(length) => {
                    return Err(format!(
                        "packet {packet_index} acknowledgement length {length}"
                    ));
                }
                Err(error) => {
                    return Err(format!(
                        "packet {packet_index} acknowledgement read failed: {error}"
                    ));
                }
            }
        }
        if !acknowledged {
            return Err(format!(
                "packet {packet_index} was not acknowledged after 20 attempts"
            ));
        }
    }
    Ok(())
}

fn read_matrix_payload_candidate(
    hid: &HidDevice,
    layer: u8,
    capture: &mut Option<&mut CaptureWriter>,
    operation: &str,
) -> Result<Vec<u8>, String> {
    for _ in 0..64 {
        let mut pending = [0_u8; 20];
        match hid.read_timeout(&mut pending, 10) {
            Ok(0) => break,
            Ok(20) => record_capture(
                capture,
                CaptureDirection::Event,
                operation,
                &pending,
                "drained pending packet before query",
                None,
            )?,
            Ok(length) => return Err(format!("unexpected pending response length {length}")),
            Err(error) => return Err(format!("failed while draining responses: {error}")),
        }
    }

    let kind = StaticRead::Matrix { layer };
    let request = static_read_query(kind).map_err(|error| error.to_string())?;
    let started = Instant::now();
    match hid.write(&request) {
        Ok(20) => record_capture(
            capture,
            CaptureDirection::Request,
            operation,
            &request,
            "matrix record query written",
            Some(started.elapsed()),
        )?,
        Ok(length) => return Err(format!("short query write ({length}/20 bytes)")),
        Err(error) => return Err(format!("query write failed: {error}")),
    }

    let mut chunks = Vec::new();
    let mut expected_count = None;
    let mut timeouts = 0;
    let mut ignored = 0;
    while chunks.len() < usize::from(expected_count.unwrap_or(1)) && timeouts < 5 && ignored < 20 {
        let mut response = [0_u8; 20];
        match hid.read_timeout(&mut response, 500) {
            Ok(0) => timeouts += 1,
            Ok(20) => {
                record_capture(
                    capture,
                    CaptureDirection::Response,
                    operation,
                    &response,
                    "received; validation follows",
                    Some(started.elapsed()),
                )?;
                match parse_static_read_chunk(&response, kind) {
                    Ok(chunk) => {
                        if expected_count.is_some_and(|count| count != chunk.packet_count) {
                            return Err("packet count changed during matrix response".to_owned());
                        }
                        expected_count = Some(chunk.packet_count);
                        chunks.push(chunk);
                    }
                    Err(ProtocolError::WrongCommand(_)) => ignored += 1,
                    Err(error) => return Err(format!("invalid matrix response: {error}")),
                }
            }
            Ok(length) => return Err(format!("unexpected response length {length}")),
            Err(error) => return Err(format!("matrix read failed: {error}")),
        }
    }

    let payload = reassemble_read_chunks(chunks).map_err(|error| error.to_string())?;
    parse_matrix_record_candidate(&payload).map_err(|error| error.to_string())?;
    Ok(payload)
}

fn read_matrix_payload_with_retries(
    hid: &HidDevice,
    layer: u8,
    capture: &mut Option<&mut CaptureWriter>,
    operation: &str,
) -> Result<Vec<u8>, String> {
    let mut errors = Vec::new();
    for attempt in 1..=3 {
        let attempt_operation = format!("{operation}-attempt-{attempt}");
        match read_matrix_payload_candidate(hid, layer, capture, &attempt_operation) {
            Ok(payload) => return Ok(payload),
            Err(error) => errors.push(format!("attempt {attempt}: {error}")),
        }
    }
    Err(errors.join("; "))
}

fn write_matrix_record_candidate(
    hid: &HidDevice,
    layer: u8,
    payload: &[u8],
    capture: &mut Option<&mut CaptureWriter>,
    operation: &str,
) -> Result<(), String> {
    let reports =
        encode_matrix_record_candidate(layer, payload).map_err(|error| error.to_string())?;
    for (packet_index, report) in reports.iter().enumerate() {
        let started = Instant::now();
        match hid.write(report) {
            Ok(20) => record_capture(
                capture,
                CaptureDirection::Request,
                operation,
                report,
                format!("exact matrix packet {}/{}", packet_index + 1, reports.len()),
                Some(started.elapsed()),
            )?,
            Ok(length) => {
                return Err(format!(
                    "matrix packet {packet_index} short write ({length}/20 bytes)"
                ));
            }
            Err(error) => {
                return Err(format!(
                    "matrix packet {packet_index} write failed: {error}"
                ));
            }
        }

        let mut acknowledged = false;
        for _ in 0..20 {
            let mut response = [0_u8; 20];
            match hid.read_timeout(&mut response, 1000) {
                Ok(0) => continue,
                Ok(20) => {
                    record_capture(
                        capture,
                        CaptureDirection::Response,
                        operation,
                        &response,
                        format!("matrix packet {packet_index} acknowledgement candidate"),
                        Some(started.elapsed()),
                    )?;
                    match parse_static_write_ack_candidate(&response, 0x01, packet_index as u8) {
                        Ok(()) if response == *report => {
                            acknowledged = true;
                            break;
                        }
                        Ok(()) => {
                            return Err(format!(
                                "matrix packet {packet_index} acknowledgement was not an exact report echo"
                            ));
                        }
                        Err(ProtocolError::WrongCommand(_)) => continue,
                        Err(error) => {
                            return Err(format!(
                                "matrix packet {packet_index} acknowledgement rejected: {error}"
                            ));
                        }
                    }
                }
                Ok(length) => {
                    return Err(format!(
                        "matrix packet {packet_index} acknowledgement length {length}"
                    ));
                }
                Err(error) => {
                    return Err(format!(
                        "matrix packet {packet_index} acknowledgement read failed: {error}"
                    ));
                }
            }
        }
        if !acknowledged {
            return Err(format!(
                "matrix packet {packet_index} was not acknowledged after 20 attempts"
            ));
        }
    }
    Ok(())
}

fn run_lighting_identity_rewrite(
    api: &HidApi,
    device: &DeviceInfo,
    mut capture: Option<&mut CaptureWriter>,
) {
    if !is_wireless_config_endpoint(device) {
        return;
    }
    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("research_identity_rewrite_error: failed to open endpoint: {error}");
            return;
        }
    };
    let identity = match query_model(&hid, 50, capture.as_deref_mut()) {
        Ok(identity) => identity,
        Err(error) => {
            println!("research_identity_rewrite_error: model verification failed: {error}");
            return;
        }
    };
    if !identity.supports_verified_wireless_writes() {
        println!(
            "research_identity_rewrite_error: refusing unverified variant {}",
            identity.variant
        );
        return;
    }

    let original = match read_lighting_payload_candidate(
        &hid,
        &mut capture,
        "research-lighting-identity-read-before",
    ) {
        Ok(payload) => payload,
        Err(error) => {
            println!("research_identity_rewrite_error: initial read failed: {error}");
            return;
        }
    };
    println!("research_identity_rewrite_bytes: {}", original.len());
    if let Err(error) = write_lighting_identity_candidate(
        &hid,
        &original,
        &mut capture,
        "research-lighting-identity-write",
    ) {
        println!("research_identity_rewrite_error: exact rewrite failed: {error}");
        return;
    }
    let readback = match read_lighting_payload_candidate(
        &hid,
        &mut capture,
        "research-lighting-identity-readback",
    ) {
        Ok(payload) => payload,
        Err(error) => {
            println!("research_identity_rewrite_error: readback failed: {error}");
            return;
        }
    };
    if readback != original {
        let differences = original
            .iter()
            .zip(&readback)
            .enumerate()
            .filter_map(|(offset, (before, after))| {
                (before != after).then_some(format!("{offset}:{before:02x}->{after:02x}"))
            })
            .collect::<Vec<_>>();
        println!(
            "research_identity_rewrite_error: readback mismatch at {}",
            differences.join(",")
        );
        return;
    }
    println!("research_identity_rewrite_acknowledged_packets: 10");
    println!("research_identity_rewrite_readback_exact: true");
    println!("research_identity_rewrite_complete: true");
}

fn run_lighting_stability_series(
    api: &HidApi,
    device: &DeviceInfo,
    mut capture: Option<&mut CaptureWriter>,
) {
    if !is_wireless_config_endpoint(device) {
        return;
    }
    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("research_stability_error: failed to open endpoint: {error}");
            return;
        }
    };
    let identity = match query_model(&hid, 50, capture.as_deref_mut()) {
        Ok(identity) => identity,
        Err(error) => {
            println!("research_stability_error: model verification failed: {error}");
            return;
        }
    };
    if !identity.supports_verified_wireless_writes() {
        println!(
            "research_stability_error: refusing unverified variant {}",
            identity.variant
        );
        return;
    }

    const SAMPLE_COUNT: usize = 12;
    let mut samples = Vec::with_capacity(SAMPLE_COUNT);
    for sample_index in 0..SAMPLE_COUNT {
        let operation = format!("research-lighting-stability-sample-{sample_index:02}");
        match read_lighting_payload_candidate(&hid, &mut capture, &operation) {
            Ok(payload) => samples.push(payload),
            Err(error) => {
                println!("research_stability_error: sample {sample_index} failed: {error}");
                return;
            }
        }
        if sample_index + 1 < SAMPLE_COUNT {
            thread::sleep(Duration::from_millis(500));
        }
    }

    let mut dynamic_offsets = Vec::new();
    for offset in 0..f75_protocol::research::LIGHTING_RECORD_LEN {
        let first = samples[0][offset];
        let values = samples
            .iter()
            .map(|sample| sample[offset])
            .collect::<std::collections::BTreeSet<_>>();
        if values.len() > 1 {
            dynamic_offsets.push(format!(
                "{offset}:{}",
                values
                    .iter()
                    .map(|value| format!("{value:02x}"))
                    .collect::<Vec<_>>()
                    .join("/")
            ));
        } else {
            debug_assert_eq!(values.first().copied(), Some(first));
        }
    }
    println!("research_stability_samples: {SAMPLE_COUNT}");
    println!(
        "research_stability_stable_offsets: {}",
        f75_protocol::research::LIGHTING_RECORD_LEN - dynamic_offsets.len()
    );
    println!(
        "research_stability_dynamic_offsets: {}",
        if dynamic_offsets.is_empty() {
            "none".to_owned()
        } else {
            dynamic_offsets.join(",")
        }
    );
    println!("research_stability_complete: true");
}

fn best_effort_restore_effect(
    hid: &HidDevice,
    original: &[u8],
    capture: &mut Option<&mut CaptureWriter>,
) {
    match write_lighting_identity_candidate(
        hid,
        original,
        capture,
        "research-effect-emergency-restore",
    ) {
        Ok(()) => println!("research_effect_emergency_restore_sent: true"),
        Err(error) => println!("research_effect_emergency_restore_error: {error}"),
    }
}

fn run_reversible_effect_smoke(
    api: &HidApi,
    device: &DeviceInfo,
    mut capture: Option<&mut CaptureWriter>,
) {
    if !is_wireless_config_endpoint(device) {
        return;
    }
    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("research_effect_error: failed to open endpoint: {error}");
            return;
        }
    };
    let identity = match query_model(&hid, 50, capture.as_deref_mut()) {
        Ok(identity) => identity,
        Err(error) => {
            println!("research_effect_error: model verification failed: {error}");
            return;
        }
    };
    if !identity.supports_verified_wireless_writes() {
        println!(
            "research_effect_error: refusing unverified variant {}",
            identity.variant
        );
        return;
    }

    let original =
        match read_lighting_payload_candidate(&hid, &mut capture, "research-effect-read-before") {
            Ok(payload) => payload,
            Err(error) => {
                println!("research_effect_error: initial read failed: {error}");
                return;
            }
        };
    let original_record = match parse_lighting_record_candidate(&original) {
        Ok(record) => record,
        Err(error) => {
            println!("research_effect_error: initial record invalid: {error}");
            return;
        }
    };
    if original_record.effect_code != 0x0a {
        println!(
            "research_effect_error: expected current verified effect 0x0a, found 0x{:02x}; refusing mutation",
            original_record.effect_code
        );
        return;
    }

    let mut previous_effect = original.clone();
    previous_effect[LIGHTING_EFFECT_CODE_OFFSET] = 0x07;
    if let Err(error) = write_lighting_identity_candidate(
        &hid,
        &previous_effect,
        &mut capture,
        "research-effect-write-previous",
    ) {
        println!("research_effect_error: effect write failed: {error}");
        best_effort_restore_effect(&hid, &original, &mut capture);
        return;
    }
    let changed = match read_lighting_payload_candidate(
        &hid,
        &mut capture,
        "research-effect-readback-previous",
    ) {
        Ok(payload) => payload,
        Err(error) => {
            println!("research_effect_error: changed readback failed: {error}");
            best_effort_restore_effect(&hid, &original, &mut capture);
            return;
        }
    };
    if changed != previous_effect {
        println!("research_effect_error: changed readback was not exact");
        best_effort_restore_effect(&hid, &original, &mut capture);
        return;
    }
    println!("research_effect_previous_readback_exact: true");
    println!("research_effect_visible_hold_seconds: 8");
    thread::sleep(Duration::from_secs(8));

    if let Err(error) = write_lighting_identity_candidate(
        &hid,
        &original,
        &mut capture,
        "research-effect-write-restore",
    ) {
        println!("research_effect_error: restore write failed: {error}");
        best_effort_restore_effect(&hid, &original, &mut capture);
        return;
    }
    let restored = match read_lighting_payload_candidate(
        &hid,
        &mut capture,
        "research-effect-readback-restore",
    ) {
        Ok(payload) => payload,
        Err(error) => {
            println!("research_effect_error: restore readback failed: {error}");
            best_effort_restore_effect(&hid, &original, &mut capture);
            return;
        }
    };
    if restored != original {
        println!("research_effect_error: restore readback was not exact");
        best_effort_restore_effect(&hid, &original, &mut capture);
        return;
    }
    println!("research_effect_restore_readback_exact: true");
    println!("research_effect_complete: true");
}

fn best_effort_restore_fn_matrix(
    hid: &HidDevice,
    original: &[u8],
    capture: &mut Option<&mut CaptureWriter>,
) {
    match write_matrix_record_candidate(
        hid,
        1,
        original,
        capture,
        "research-fn-f3-emergency-restore",
    ) {
        Ok(()) => println!("research_fn_f3_emergency_restore_sent: true"),
        Err(error) => println!("research_fn_f3_emergency_restore_error: {error}"),
    }
}

fn run_reversible_fn_f3_smoke(
    api: &HidApi,
    device: &DeviceInfo,
    mut capture: Option<&mut CaptureWriter>,
) {
    if !is_wireless_config_endpoint(device) {
        return;
    }
    let hid = match api.open_path(device.path()) {
        Ok(hid) => hid,
        Err(error) => {
            println!("research_fn_f3_error: failed to open endpoint: {error}");
            return;
        }
    };
    let identity = match query_model(&hid, 50, capture.as_deref_mut()) {
        Ok(identity) => identity,
        Err(error) => {
            println!("research_fn_f3_error: model verification failed: {error}");
            return;
        }
    };
    if !identity.supports_verified_wireless_writes() {
        println!(
            "research_fn_f3_error: refusing unverified variant {}",
            identity.variant
        );
        return;
    }

    let original =
        match read_matrix_payload_with_retries(&hid, 1, &mut capture, "research-fn-f3-read-before")
        {
            Ok(payload) => payload,
            Err(error) => {
                println!("research_fn_f3_error: initial read failed: {error}");
                return;
            }
        };
    if original.len() != MATRIX_RECORD_LEN {
        println!(
            "research_fn_f3_error: expected {MATRIX_RECORD_LEN} bytes, found {}",
            original.len()
        );
        return;
    }

    const F3_SLOT: usize = 24;
    const EXPECTED_ALT_TAB: [u8; MATRIX_ACTION_LEN] = [0x00, 0x04, 0x00, 0x2b];
    const TEMPORARY_A: [u8; MATRIX_ACTION_LEN] = [0x00, 0x00, 0x00, 0x04];
    let action_offset = F3_SLOT * MATRIX_ACTION_LEN;
    if original[action_offset..action_offset + MATRIX_ACTION_LEN] != EXPECTED_ALT_TAB {
        println!(
            "research_fn_f3_error: expected captured Fn+F3 Alt+Tab record 00 04 00 2b, found {:02x?}; refusing mutation",
            &original[action_offset..action_offset + MATRIX_ACTION_LEN]
        );
        return;
    }

    let mut changed_record = original.clone();
    changed_record[action_offset..action_offset + MATRIX_ACTION_LEN].copy_from_slice(&TEMPORARY_A);
    if let Err(error) = write_matrix_record_candidate(
        &hid,
        1,
        &changed_record,
        &mut capture,
        "research-fn-f3-write-temporary-a",
    ) {
        println!("research_fn_f3_error: temporary write failed: {error}");
        best_effort_restore_fn_matrix(&hid, &original, &mut capture);
        return;
    }
    let changed = match read_matrix_payload_with_retries(
        &hid,
        1,
        &mut capture,
        "research-fn-f3-readback-temporary-a",
    ) {
        Ok(payload) => payload,
        Err(error) => {
            println!("research_fn_f3_error: temporary readback failed: {error}");
            best_effort_restore_fn_matrix(&hid, &original, &mut capture);
            return;
        }
    };
    if changed != changed_record {
        println!("research_fn_f3_error: temporary readback was not exact");
        best_effort_restore_fn_matrix(&hid, &original, &mut capture);
        return;
    }

    println!("research_fn_f3_temporary_readback_exact: true");
    println!("research_fn_f3_instruction: press Fn+F3 now; it should type A");
    println!("research_fn_f3_visible_hold_seconds: 30");
    thread::sleep(Duration::from_secs(30));

    if let Err(error) = write_matrix_record_candidate(
        &hid,
        1,
        &original,
        &mut capture,
        "research-fn-f3-write-restore",
    ) {
        println!("research_fn_f3_error: restore write failed: {error}");
        best_effort_restore_fn_matrix(&hid, &original, &mut capture);
        return;
    }
    let restored = match read_matrix_payload_with_retries(
        &hid,
        1,
        &mut capture,
        "research-fn-f3-readback-restore",
    ) {
        Ok(payload) => payload,
        Err(error) => {
            println!("research_fn_f3_error: restore readback failed: {error}");
            best_effort_restore_fn_matrix(&hid, &original, &mut capture);
            return;
        }
    };
    if restored != original {
        println!("research_fn_f3_error: restore readback was not exact");
        best_effort_restore_fn_matrix(&hid, &original, &mut capture);
        return;
    }
    println!("research_fn_f3_restore_readback_exact: true");
    println!("research_fn_f3_complete: true");
}

fn argument_value(flag: &str) -> Option<PathBuf> {
    let arguments = std::env::args().collect::<Vec<_>>();
    arguments
        .windows(2)
        .find_map(|pair| (pair[0] == flag).then(|| PathBuf::from(&pair[1])))
}

fn parse_static_read(value: &str) -> Option<StaticRead> {
    match value {
        "matrix-default" => Some(StaticRead::Matrix { layer: 0 }),
        "matrix-fn" => Some(StaticRead::Matrix { layer: 1 }),
        "macro" => Some(StaticRead::Macro),
        "lighting" => Some(StaticRead::Lighting),
        "onboard" => Some(StaticRead::Onboard),
        "game" => Some(StaticRead::Game),
        "rgb-table" => Some(StaticRead::LedRgbTable),
        _ => None,
    }
}

fn static_read_from_operation(operation: &str) -> Option<StaticRead> {
    [
        StaticRead::Matrix { layer: 0 },
        StaticRead::Matrix { layer: 1 },
        StaticRead::Macro,
        StaticRead::Lighting,
        StaticRead::Onboard,
        StaticRead::Game,
        StaticRead::LedRgbTable,
    ]
    .into_iter()
    .find(|kind| kind.operation() == operation)
}

fn replay_capture(path: PathBuf) -> Result<(), String> {
    let replay = ReplayCapture::load(&path).map_err(|error| error.to_string())?;
    println!("capture: {}", path.display());
    println!("records: {}", replay.records().len());
    println!("exchanges: {}", replay.exchanges().len());

    let mut valid_models = 0;
    let mut research_reads =
        BTreeMap::<(String, String), (StaticRead, Vec<f75_protocol::research::ReadChunk>)>::new();
    for record in replay.records() {
        if record.direction == CaptureDirection::Response && record.operation == "model-query" {
            let bytes = decode_hex(&record.bytes_hex).map_err(|error| error.to_string())?;
            if let Ok(identity) = parse_model_response(&bytes) {
                valid_models += 1;
                println!(
                    "model_response: sequence={} model={} variant={} signature={} revision=0x{:02x}",
                    record.sequence,
                    identity.model,
                    identity.variant,
                    identity
                        .signature
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<Vec<_>>()
                        .join(":"),
                    identity.profile_revision
                );
            }
        }
        if record.direction == CaptureDirection::Response
            && let Some(kind) = static_read_from_operation(&record.operation)
        {
            let bytes = decode_hex(&record.bytes_hex).map_err(|error| error.to_string())?;
            let chunk = match parse_static_read_chunk(&bytes, kind) {
                Ok(chunk) => chunk,
                Err(ProtocolError::WrongCommand(command)) => {
                    println!(
                        "ignored_response: sequence={} operation={} command=0x{command:02x} expected=0x{:02x}",
                        record.sequence,
                        record.operation,
                        kind.response_command()
                    );
                    continue;
                }
                Err(error) => {
                    return Err(format!(
                        "sequence {} {} response is invalid: {error}",
                        record.sequence, record.operation
                    ));
                }
            };
            research_reads
                .entry((record.session_id.clone(), record.operation.clone()))
                .or_insert_with(|| (kind, Vec::new()))
                .1
                .push(chunk);
        }
    }
    println!("valid_model_responses: {valid_models}");
    for ((session_id, operation), (kind, chunks)) in research_reads {
        let packet_count = chunks.len();
        let payload = reassemble_read_chunks(chunks)
            .map_err(|error| format!("{operation} session {session_id} is incomplete: {error}"))?;
        println!(
            "research_response: session={} operation={} packets={} bytes={}",
            session_id,
            operation,
            packet_count,
            payload.len()
        );
        if kind == StaticRead::Macro {
            println!("research_payload: hidden because macro data may contain personal input");
        } else {
            println!(
                "research_payload: {}",
                payload
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            if kind == StaticRead::Onboard {
                let snapshot = parse_onboard_snapshot_candidate(&payload).map_err(|error| {
                    format!("{operation} snapshot candidate is invalid: {error}")
                })?;
                println!(
                    "onboard_snapshot_candidate: {:02x} {:02x} (field meanings unverified)",
                    snapshot[0], snapshot[1]
                );
            }
        }
    }
    Ok(())
}

fn print_help() {
    println!(
        "\
F75 HID evidence probe

Read-only:
  --wired-inventory                 Inventory known wired VID/PID endpoints
  --all                             Inventory every HID endpoint
  --read-status                     Issue descriptor-declared status GET_REPORT
  --detect-model                    Run the allow-listed wireless identity query
  --replay-capture <path>           Validate and analyze JSONL fully offline

Verified non-persistent lighting:
  --rgb-smoke                       Run the bounded solid colour smoke test
  --per-key-smoke                   Run two-key and function-row smoke tests
  --report-rate-benchmark           Pace solid writes from 10 to 80 reports/s
  --acknowledge-live-rate-benchmark Required with the report-rate benchmark

Quarantined research reads:
  --research-read <target>          matrix-default, matrix-fn, lighting, onboard,
                                    game, rgb-table, macro
  --research-lighting-stability-series
  --acknowledge-static-read-candidate
  --acknowledge-macro-may-contain-personal-input

Quarantined exact-record write:
  --research-lighting-identity-rewrite
  --research-effect-reversible-smoke
  --research-fn-f3-reversible-smoke
  --acknowledge-static-write-candidate
  --acknowledge-exact-record-rewrite
  --acknowledge-visible-effect-change
  --acknowledge-temporary-fn-remap
  Requires --capture, validates exact acknowledgements and readback, and
  restores the complete saved record.

Evidence:
  --capture <path>                  Append exact UTC JSONL records

No command in this tool accesses firmware, bootloader, or flash storage."
    );
}

fn main() {
    if std::env::args().any(|argument| matches!(argument.as_str(), "--help" | "-h")) {
        print_help();
        return;
    }
    if let Some(path) = argument_value("--replay-capture") {
        if let Err(error) = replay_capture(path) {
            eprintln!("capture_replay_error: {error}");
            std::process::exit(2);
        }
        return;
    }

    let show_all = std::env::args().any(|argument| argument == "--all");
    let wired_inventory_requested =
        std::env::args().any(|argument| argument == "--wired-inventory");
    let read_status = std::env::args().any(|argument| argument == "--read-status");
    let detect_model_requested = std::env::args().any(|argument| argument == "--detect-model");
    let rgb_smoke_requested = std::env::args().any(|argument| argument == "--rgb-smoke");
    let per_key_smoke_requested = std::env::args().any(|argument| argument == "--per-key-smoke");
    let report_rate_requested =
        std::env::args().any(|argument| argument == "--report-rate-benchmark");
    let report_rate_acknowledged =
        std::env::args().any(|argument| argument == "--acknowledge-live-rate-benchmark");
    if report_rate_requested && !report_rate_acknowledged {
        eprintln!(
            "report_rate_error: this sends bounded verified live-lighting writes from 10 to 80 reports/s; add --acknowledge-live-rate-benchmark to run it"
        );
        std::process::exit(2);
    }
    let identity_rewrite_requested =
        std::env::args().any(|argument| argument == "--research-lighting-identity-rewrite");
    let effect_smoke_requested =
        std::env::args().any(|argument| argument == "--research-effect-reversible-smoke");
    let fn_f3_smoke_requested =
        std::env::args().any(|argument| argument == "--research-fn-f3-reversible-smoke");
    let static_write_acknowledged =
        std::env::args().any(|argument| argument == "--acknowledge-static-write-candidate");
    let exact_rewrite_acknowledged =
        std::env::args().any(|argument| argument == "--acknowledge-exact-record-rewrite");
    if identity_rewrite_requested && (!static_write_acknowledged || !exact_rewrite_acknowledged) {
        eprintln!(
            "research_identity_rewrite_error: add both --acknowledge-static-write-candidate and --acknowledge-exact-record-rewrite"
        );
        std::process::exit(2);
    }
    let visible_effect_acknowledged =
        std::env::args().any(|argument| argument == "--acknowledge-visible-effect-change");
    if effect_smoke_requested && (!static_write_acknowledged || !visible_effect_acknowledged) {
        eprintln!(
            "research_effect_error: add both --acknowledge-static-write-candidate and --acknowledge-visible-effect-change"
        );
        std::process::exit(2);
    }
    let temporary_fn_remap_acknowledged =
        std::env::args().any(|argument| argument == "--acknowledge-temporary-fn-remap");
    if fn_f3_smoke_requested
        && (!static_write_acknowledged
            || !exact_rewrite_acknowledged
            || !temporary_fn_remap_acknowledged)
    {
        eprintln!(
            "research_fn_f3_error: add --acknowledge-static-write-candidate, --acknowledge-exact-record-rewrite, and --acknowledge-temporary-fn-remap"
        );
        std::process::exit(2);
    }
    if identity_rewrite_requested && argument_value("--capture").is_none() {
        eprintln!("research_identity_rewrite_error: --capture is mandatory");
        std::process::exit(2);
    }
    if effect_smoke_requested && argument_value("--capture").is_none() {
        eprintln!("research_effect_error: --capture is mandatory");
        std::process::exit(2);
    }
    if fn_f3_smoke_requested && argument_value("--capture").is_none() {
        eprintln!("research_fn_f3_error: --capture is mandatory");
        std::process::exit(2);
    }
    let research_value =
        argument_value("--research-read").map(|value| value.to_string_lossy().to_string());
    let research_read = research_value.as_deref().and_then(parse_static_read);
    let stability_series_requested =
        std::env::args().any(|argument| argument == "--research-lighting-stability-series");
    if let Some(value) = research_value.as_deref()
        && research_read.is_none()
    {
        eprintln!(
            "research_read_error: unknown target {value:?}; use matrix-default, matrix-fn, lighting, onboard, game, rgb-table, or macro"
        );
        std::process::exit(2);
    }
    let research_acknowledged =
        std::env::args().any(|argument| argument == "--acknowledge-static-read-candidate");
    if (research_read.is_some() || stability_series_requested) && !research_acknowledged {
        eprintln!(
            "research_read_error: this query is derived from static analysis but not locally captured; add --acknowledge-static-read-candidate to run it"
        );
        std::process::exit(2);
    }
    let macro_acknowledged = std::env::args()
        .any(|argument| argument == "--acknowledge-macro-may-contain-personal-input");
    if research_read == Some(StaticRead::Macro) && !macro_acknowledged {
        eprintln!(
            "research_read_error: macro storage may contain personal input; add --acknowledge-macro-may-contain-personal-input"
        );
        std::process::exit(2);
    }
    let capture_context = if wired_inventory_requested {
        CaptureContext {
            transport: "wired USB inventory".to_owned(),
            endpoint: "known F75 wired VID/PID candidates".to_owned(),
        }
    } else if show_all {
        CaptureContext {
            transport: "mixed HID inventory".to_owned(),
            endpoint: "all enumerated HID endpoints".to_owned(),
        }
    } else {
        CaptureContext {
            transport: "2.4 GHz receiver".to_owned(),
            endpoint: "3554:fa09 usage ff02:0002".to_owned(),
        }
    };
    let mut capture = argument_value("--capture")
        .map(|path| CaptureWriter::open(path, capture_context))
        .transpose()
        .unwrap_or_else(|error| {
            eprintln!("capture_error: {error}");
            std::process::exit(2);
        });
    let api = HidApi::new().expect("failed to initialize Windows HID enumeration");

    let mut matches: Vec<&DeviceInfo> = api
        .device_list()
        .filter(|device| {
            if wired_inventory_requested {
                is_known_wired_device(device)
            } else {
                show_all
                    || KNOWN_IDS.iter().any(|(vid, pid, _)| {
                        device.vendor_id() == *vid && device.product_id() == *pid
                    })
            }
        })
        .collect();

    matches.sort_by_key(|device| {
        (
            device.vendor_id(),
            device.product_id(),
            device.interface_number(),
            device.usage_page(),
            device.usage(),
            device.path().to_bytes().to_vec(),
        )
    });

    println!("f75-hid-probe 0.1.0");
    let mode = if research_read.is_some() {
        "explicit quarantined research read"
    } else if stability_series_requested {
        "explicit read-only lighting stability series"
    } else if identity_rewrite_requested {
        "explicit quarantined exact-record identity rewrite"
    } else if effect_smoke_requested {
        "explicit reversible onboard effect smoke"
    } else if fn_f3_smoke_requested {
        "explicit reversible Fn+F3 mapping smoke"
    } else if report_rate_requested {
        "explicit bounded live report-rate benchmark"
    } else if wired_inventory_requested {
        "read-only wired endpoint inventory"
    } else if rgb_smoke_requested || per_key_smoke_requested {
        "explicit verified live-lighting smoke test"
    } else if detect_model_requested {
        "allow-listed model identity query"
    } else {
        "read-only enumeration"
    };
    println!("mode: {mode}");
    println!("matched_devices: {}", matches.len());
    if let Some(writer) = capture.as_mut() {
        println!("capture_path: {}", writer.path().display());
        println!("capture_session: {}", writer.session_id());
        let _ = writer.record(
            CaptureDirection::Event,
            "inventory",
            &[],
            format!("matched {} HID endpoints", matches.len()),
            None,
        );
    }

    for device in matches {
        print_device(device);
        if let Err(error) = capture_endpoint_inventory(device, &mut capture.as_mut()) {
            eprintln!("capture_error: {error}");
            std::process::exit(2);
        }
        if read_status {
            read_receiver_status(&api, device);
        }
        if detect_model_requested {
            detect_model(&api, device, capture.as_mut());
        }
        if rgb_smoke_requested {
            run_rgb_smoke(&api, device, capture.as_mut());
        }
        if per_key_smoke_requested {
            run_per_key_smoke(&api, device, capture.as_mut());
        }
        if report_rate_requested {
            run_report_rate_benchmark(&api, device, capture.as_mut());
        }
        if let Some(kind) = research_read {
            run_static_read(&api, device, kind, capture.as_mut());
        }
        if stability_series_requested {
            run_lighting_stability_series(&api, device, capture.as_mut());
        }
        if identity_rewrite_requested {
            run_lighting_identity_rewrite(&api, device, capture.as_mut());
        }
        if effect_smoke_requested {
            run_reversible_effect_smoke(&api, device, capture.as_mut());
        }
        if fn_f3_smoke_requested {
            run_reversible_fn_f3_smoke(&api, device, capture.as_mut());
        }
    }
}
