use f75_protocol::{
    DeviceVariant, ModelIdentity, ProtocolError, Rgb, direct_per_key, direct_solid_color,
    model_query, parse_model_response,
    research::{
        LIGHTING_EFFECT_CODE_OFFSET, LIGHTING_RECORD_LEN, MATRIX_ACTION_LEN,
        MatrixActionKindCandidate, StaticRead, encode_lighting_record_candidate,
        encode_matrix_record_candidate, parse_lighting_record_candidate,
        parse_matrix_record_candidate, parse_static_read_chunk, parse_static_write_ack_candidate,
        reassemble_read_chunks, static_read_query,
    },
};
use hidapi::{HidApi, HidDevice};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const RECEIVER_VENDOR_ID: u16 = 0x3554;
const RECEIVER_PRODUCT_ID: u16 = 0xfa09;
const CONFIG_USAGE_PAGE: u16 = 0xff02;
const CONFIG_USAGE: u16 = 0x0002;
const SOLID_REFRESH_INTERVAL: Duration = Duration::from_millis(80);
const BREATHE_FRAME_INTERVAL: Duration = Duration::from_millis(50);
const WAVE_FRAME_INTERVAL: Duration = Duration::from_millis(84);
const REPORT_GAP: Duration = Duration::from_millis(2);
const MIN_SPEED: f32 = 0.5;
const MAX_SPEED: f32 = 2.0;
const WAVE_LEVELS: usize = 8;
const MAX_CUSTOM_COLOR_GROUPS: usize = 12;
const VERIFIED_ONBOARD_EFFECT_CODES: [u8; 3] = [0x07, 0x0a, 0x0f];
const PROTECTED_FN_SLOTS: [u8; 2] = [53, 84];
const VERIFIED_CONSUMER_USAGES: [u16; 6] = [0x00b5, 0x00b6, 0x00cd, 0x00e2, 0x00e9, 0x00ea];
const DEFAULT_IDLE_STOP_MINUTES: u32 = 20;
const MIN_IDLE_STOP_MINUTES: u32 = 1;
const MAX_IDLE_STOP_MINUTES: u32 = 120;
// Until a hardware benchmark is recorded, animated scenes are throttled below
// this provisional ceiling. It only reduces the rate of already verified live
// writes; it does not claim the receiver has been characterized at this rate.
const PROVISIONAL_MAX_REPORTS_PER_SECOND: f32 = 80.0;

// The 81 physical controls from the independently derived F75 matrix. Empty
// matrix positions are deliberately absent, so every generated frame targets
// a real key or the wheel LED.
const F75_LED_INDICES: [u8; 81] = [
    0, 12, 18, 24, 30, 36, 42, 48, 54, 60, 66, 72, 78, 88, 1, 7, 13, 19, 25, 31, 37, 43, 49, 55,
    61, 67, 73, 79, 85, 2, 8, 14, 20, 26, 32, 38, 44, 50, 56, 62, 68, 74, 80, 86, 3, 9, 15, 21, 27,
    33, 39, 45, 51, 57, 63, 69, 81, 87, 4, 10, 16, 22, 28, 34, 40, 46, 52, 58, 64, 70, 82, 5, 11,
    17, 35, 53, 59, 77, 83, 89, 84,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionState {
    Connected,
    Asleep,
    OffChannel,
    Disconnected,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LiveEffect {
    Solid,
    Breathe,
    Wave,
    PerKey,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardEffect {
    pub code: u8,
    pub label: String,
    pub name_verified: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FnAction {
    Disabled,
    Keyboard { modifiers: u8, usage: u8 },
    Consumer { usage: u16 },
    Opaque { family: u8, data: [u8; 3] },
}

impl FnAction {
    fn from_raw(raw: [u8; MATRIX_ACTION_LEN]) -> Self {
        match (f75_protocol::research::MatrixActionCandidate { raw }).kind() {
            MatrixActionKindCandidate::Empty => Self::Disabled,
            MatrixActionKindCandidate::Keyboard { modifiers, usage } => {
                Self::Keyboard { modifiers, usage }
            }
            MatrixActionKindCandidate::Consumer { usage } => Self::Consumer { usage },
            MatrixActionKindCandidate::Opaque { family, data } => Self::Opaque { family, data },
        }
    }

    fn verified_raw(self) -> Result<[u8; MATRIX_ACTION_LEN], DeviceError> {
        match self {
            Self::Disabled => Ok([0; MATRIX_ACTION_LEN]),
            Self::Keyboard { modifiers, usage } if (0x04..=0xe7).contains(&usage) => {
                Ok([0, modifiers, 0, usage])
            }
            Self::Consumer { usage } if VERIFIED_CONSUMER_USAGES.contains(&usage) => {
                let [high, low] = usage.to_be_bytes();
                Ok([2, 0, high, low])
            }
            Self::Opaque { .. } => Err(DeviceError::InvalidMapping(
                "opaque firmware actions are read-only".to_owned(),
            )),
            Self::Keyboard { .. } => Err(DeviceError::InvalidMapping(
                "keyboard usage is outside the verified HID range".to_owned(),
            )),
            Self::Consumer { .. } => Err(DeviceError::InvalidMapping(
                "consumer action is outside the verified media set".to_owned(),
            )),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FnMapping {
    pub led_index: u8,
    pub action: FnAction,
    pub editable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FnLayerSnapshot {
    pub mappings: Vec<FnMapping>,
    pub restore_available: bool,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FnMappingIntent {
    pub led_index: u8,
    pub action: FnAction,
}

impl OnboardEffect {
    fn from_code(code: u8) -> Self {
        match code {
            0x07 => Self {
                code,
                label: "Key-reactive wave".to_owned(),
                name_verified: true,
            },
            _ => Self {
                code,
                label: format!("Onboard effect {code:02X}"),
                name_verified: false,
            },
        }
    }

    fn is_verified_write(code: u8) -> bool {
        VERIFIED_ONBOARD_EFFECT_CODES.contains(&code)
    }
}

impl fmt::Display for LiveEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Solid => formatter.write_str("Solid"),
            Self::Breathe => formatter.write_str("Breathe"),
            Self::Wave => formatter.write_str("Wave"),
            Self::PerKey => formatter.write_str("Per-key scene"),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PerKeyColor {
    pub led_index: u8,
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "effect", rename_all = "camelCase")]
pub enum LightingIntent {
    Solid {
        red: u8,
        green: u8,
        blue: u8,
    },
    Breathe {
        red: u8,
        green: u8,
        blue: u8,
        speed: f32,
    },
    Wave {
        red: u8,
        green: u8,
        blue: u8,
        speed: f32,
    },
    PerKey {
        keys: Vec<PerKeyColor>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSnapshot {
    pub state: ConnectionState,
    pub device_name: Option<String>,
    pub transport: Option<String>,
    pub model_id: Option<String>,
    pub profile_revision: Option<u8>,
    pub live_control: bool,
    pub live_effect: Option<LiveEffect>,
    pub live_color: Option<String>,
    pub onboard_effect: Option<OnboardEffect>,
    pub queued_lighting: bool,
    pub idle_stop_seconds: Option<u64>,
    pub link_budget: Option<LinkBudget>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkBudget {
    pub reports_per_frame: u32,
    pub frame_interval_ms: u64,
    pub max_frames_per_second: f32,
    pub estimated_reports_per_second: f32,
    pub measured: bool,
}

impl DeviceSnapshot {
    fn connected(identity: ModelIdentity, session: Option<&LightingSession>) -> Self {
        Self {
            state: ConnectionState::Connected,
            device_name: Some(identity.model.to_string()),
            transport: Some("2.4 GHz receiver".to_owned()),
            model_id: Some(format!("0x{:02X}", identity.model.id())),
            profile_revision: Some(identity.profile_revision),
            live_control: session.is_some(),
            live_effect: session.map(|session| session.scene.effect),
            live_color: session.map(|session| session.color.to_hex()),
            onboard_effect: None,
            queued_lighting: false,
            idle_stop_seconds: None,
            link_budget: session.map(|session| session.scene.link_budget()),
            message: if let Some(session) = session {
                format!(
                    "{} is being rendered live by F75 Studio.",
                    session.scene.effect
                )
            } else {
                "Ready for live lighting control.".to_owned()
            },
        }
    }

    fn disconnected() -> Self {
        Self {
            state: ConnectionState::Disconnected,
            device_name: None,
            transport: None,
            model_id: None,
            profile_revision: None,
            live_control: false,
            live_effect: None,
            live_color: None,
            onboard_effect: None,
            queued_lighting: false,
            idle_stop_seconds: None,
            link_budget: None,
            message: "The F75 wireless receiver was not found.".to_owned(),
        }
    }

    fn asleep() -> Self {
        Self {
            state: ConnectionState::Asleep,
            device_name: Some("AULA F75".to_owned()),
            transport: Some("2.4 GHz receiver".to_owned()),
            model_id: None,
            profile_revision: None,
            live_control: false,
            live_effect: None,
            live_color: None,
            onboard_effect: None,
            queued_lighting: false,
            idle_stop_seconds: None,
            link_budget: None,
            message: "Receiver found. Press a key to wake the keyboard, then refresh.".to_owned(),
        }
    }

    fn unavailable(message: impl Into<String>) -> Self {
        Self {
            state: ConnectionState::Unavailable,
            device_name: None,
            transport: Some("2.4 GHz receiver".to_owned()),
            model_id: None,
            profile_revision: None,
            live_control: false,
            live_effect: None,
            live_color: None,
            onboard_effect: None,
            queued_lighting: false,
            idle_stop_seconds: None,
            link_budget: None,
            message: message.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerPolicy {
    pub auto_stop_enabled: bool,
    pub idle_stop_minutes: u32,
}

impl Default for PowerPolicy {
    fn default() -> Self {
        Self {
            auto_stop_enabled: true,
            idle_stop_minutes: DEFAULT_IDLE_STOP_MINUTES,
        }
    }
}

trait ColorHex {
    fn to_hex(self) -> String;
}

impl ColorHex for Rgb {
    fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.red, self.green, self.blue)
    }
}

#[derive(Debug)]
pub enum DeviceError {
    ReceiverNotFound,
    Open(String),
    Timeout,
    Io(String),
    Protocol(String),
    InvalidLighting(String),
    InvalidOnboardEffect(u8),
    InvalidMapping(String),
    UnsupportedVariant(DeviceVariant),
    WorkerStopped,
}

impl fmt::Display for DeviceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReceiverNotFound => formatter.write_str("F75 wireless receiver not found"),
            Self::Open(error) => write!(formatter, "could not open receiver: {error}"),
            Self::Timeout => {
                formatter.write_str("keyboard did not answer; press a key to wake it and try again")
            }
            Self::Io(error) => write!(formatter, "HID communication failed: {error}"),
            Self::Protocol(error) => write!(formatter, "invalid keyboard response: {error}"),
            Self::InvalidLighting(error) => write!(formatter, "invalid lighting scene: {error}"),
            Self::InvalidOnboardEffect(code) => write!(
                formatter,
                "onboard effect 0x{code:02X} is not in the verified write set"
            ),
            Self::InvalidMapping(error) => write!(formatter, "invalid Fn mapping: {error}"),
            Self::UnsupportedVariant(variant) => {
                write!(
                    formatter,
                    "refusing writes to unsupported variant {variant}"
                )
            }
            Self::WorkerStopped => formatter.write_str("live lighting worker stopped"),
        }
    }
}

impl std::error::Error for DeviceError {}

#[derive(Clone, Debug)]
struct LightingScene {
    effect: LiveEffect,
    color: Rgb,
    speed: f32,
    per_key_groups: Option<Vec<(Rgb, Vec<u8>)>>,
}

impl LightingScene {
    fn new(effect: LiveEffect, color: Rgb, speed: f32) -> Self {
        Self {
            effect,
            color,
            speed: speed.clamp(MIN_SPEED, MAX_SPEED),
            per_key_groups: None,
        }
    }

    fn from_intent(intent: LightingIntent) -> Result<Self, DeviceError> {
        match intent {
            LightingIntent::Solid { red, green, blue } => Ok(Self::new(
                LiveEffect::Solid,
                Rgb::new(red, green, blue),
                1.0,
            )),
            LightingIntent::Breathe {
                red,
                green,
                blue,
                speed,
            } => Ok(Self::new(
                LiveEffect::Breathe,
                Rgb::new(red, green, blue),
                speed,
            )),
            LightingIntent::Wave {
                red,
                green,
                blue,
                speed,
            } => Ok(Self::new(
                LiveEffect::Wave,
                Rgb::new(red, green, blue),
                speed,
            )),
            LightingIntent::PerKey { keys } => Self::per_key(keys),
        }
    }

    fn per_key(keys: Vec<PerKeyColor>) -> Result<Self, DeviceError> {
        if keys.len() != F75_LED_INDICES.len() {
            return Err(DeviceError::InvalidLighting(format!(
                "per-key scenes must contain all {} physical controls, got {}",
                F75_LED_INDICES.len(),
                keys.len()
            )));
        }

        let mut seen = BTreeSet::new();
        let mut groups: BTreeMap<(u8, u8, u8), Vec<u8>> = BTreeMap::new();
        for key in keys {
            if !F75_LED_INDICES.contains(&key.led_index) {
                return Err(DeviceError::InvalidLighting(format!(
                    "LED index {} is not a physical F75 control",
                    key.led_index
                )));
            }
            if !seen.insert(key.led_index) {
                return Err(DeviceError::InvalidLighting(format!(
                    "LED index {} appears more than once",
                    key.led_index
                )));
            }

            groups
                .entry((key.red, key.green, key.blue))
                .or_default()
                .push(key.led_index);
        }

        if groups.len() > MAX_CUSTOM_COLOR_GROUPS {
            return Err(DeviceError::InvalidLighting(format!(
                "per-key scenes support at most {MAX_CUSTOM_COLOR_GROUPS} color groups, got {}",
                groups.len()
            )));
        }

        let color = groups
            .keys()
            .find(|(red, green, blue)| *red != 0 || *green != 0 || *blue != 0)
            .copied()
            .map(|(red, green, blue)| Rgb::new(red, green, blue))
            .unwrap_or(Rgb::new(0, 0, 0));
        let per_key_groups = groups
            .into_iter()
            .map(|((red, green, blue), indices)| (Rgb::new(red, green, blue), indices))
            .collect();

        Ok(Self {
            effect: LiveEffect::PerKey,
            color,
            speed: 1.0,
            per_key_groups: Some(per_key_groups),
        })
    }

    fn frame_interval(&self) -> Duration {
        let base = match self.effect {
            LiveEffect::Solid | LiveEffect::PerKey => SOLID_REFRESH_INTERVAL,
            LiveEffect::Breathe => BREATHE_FRAME_INTERVAL,
            LiveEffect::Wave => WAVE_FRAME_INTERVAL,
        };
        let reports = self.report_count() as f32;
        let budget_interval = Duration::from_secs_f32(reports / PROVISIONAL_MAX_REPORTS_PER_SECOND);
        base.max(budget_interval)
    }

    fn report_count(&self) -> usize {
        self.render(Duration::ZERO)
            .expect("validated lighting scenes always render")
            .len()
    }

    fn link_budget(&self) -> LinkBudget {
        let reports_per_frame = self.report_count() as u32;
        let interval = self.frame_interval();
        let max_frames_per_second = 1.0 / interval.as_secs_f32();
        LinkBudget {
            reports_per_frame,
            frame_interval_ms: interval.as_millis() as u64,
            max_frames_per_second,
            estimated_reports_per_second: reports_per_frame as f32 * max_frames_per_second,
            measured: false,
        }
    }

    fn render(&self, elapsed: Duration) -> Result<Vec<[u8; 20]>, ProtocolError> {
        match self.effect {
            LiveEffect::Solid => Ok(vec![direct_solid_color(self.color)]),
            LiveEffect::Breathe => {
                let cycle = elapsed.as_secs_f32() * self.speed * std::f32::consts::TAU / 2.8;
                let intensity =
                    0.14 + 0.86 * ((cycle - std::f32::consts::FRAC_PI_2).sin() + 1.0) / 2.0;
                Ok(vec![direct_solid_color(scale_color(self.color, intensity))])
            }
            LiveEffect::Wave => {
                let groups = wave_groups(self.color, self.speed, elapsed);
                let borrowed_groups = groups
                    .iter()
                    .map(|(color, indices)| (*color, indices.as_slice()))
                    .collect::<Vec<_>>();
                direct_per_key(&borrowed_groups)
            }
            LiveEffect::PerKey => {
                let groups = self
                    .per_key_groups
                    .as_ref()
                    .expect("per-key scene always owns color groups");
                let borrowed_groups = groups
                    .iter()
                    .map(|(color, indices)| (*color, indices.as_slice()))
                    .collect::<Vec<_>>();
                direct_per_key(&borrowed_groups)
            }
        }
    }
}

fn scale_color(color: Rgb, intensity: f32) -> Rgb {
    let intensity = intensity.clamp(0.0, 1.0);
    Rgb::new(
        (f32::from(color.red) * intensity).round() as u8,
        (f32::from(color.green) * intensity).round() as u8,
        (f32::from(color.blue) * intensity).round() as u8,
    )
}

fn wave_groups(color: Rgb, speed: f32, elapsed: Duration) -> Vec<(Rgb, Vec<u8>)> {
    let mut levels: [Vec<u8>; WAVE_LEVELS] = std::array::from_fn(|_| Vec::new());
    let travel = elapsed.as_secs_f32() * speed * std::f32::consts::TAU / 2.2;

    for led_index in F75_LED_INDICES {
        let column = f32::from(led_index / 6);
        let position = column / 14.0 * std::f32::consts::TAU;
        let wave = ((position - travel).sin() + 1.0) / 2.0;
        let level = (wave * (WAVE_LEVELS - 1) as f32).round() as usize;
        levels[level].push(led_index);
    }

    levels
        .into_iter()
        .enumerate()
        .filter(|(_, indices)| !indices.is_empty())
        .map(|(level, indices)| {
            let normalized = level as f32 / (WAVE_LEVELS - 1) as f32;
            let intensity = 0.1 + normalized * 0.9;
            (scale_color(color, intensity), indices)
        })
        .collect()
}

enum LightingCommand {
    SetScene(LightingScene),
    Stop,
}

struct LightingSession {
    sender: Sender<LightingCommand>,
    join: Option<JoinHandle<()>>,
    worker_error: Arc<Mutex<Option<String>>>,
    identity: ModelIdentity,
    color: Rgb,
    scene: LightingScene,
}

impl LightingSession {
    fn start(
        endpoint: VerifiedWirelessEndpoint,
        scene: LightingScene,
    ) -> Result<Self, DeviceError> {
        let VerifiedWirelessEndpoint { hid, identity } = endpoint;
        write_scene(&hid, &scene, Duration::ZERO)?;

        let (sender, receiver) = mpsc::channel();
        let worker_error = Arc::new(Mutex::new(None));
        let worker_error_handle = Arc::clone(&worker_error);
        let worker_scene = scene.clone();
        let join = thread::spawn(move || {
            lighting_worker(hid, receiver, worker_scene, worker_error_handle)
        });

        Ok(Self {
            sender,
            join: Some(join),
            worker_error,
            identity,
            color: scene.color,
            scene,
        })
    }

    fn set_scene(&mut self, scene: LightingScene) -> Result<(), DeviceError> {
        self.sender
            .send(LightingCommand::SetScene(scene.clone()))
            .map_err(|_| DeviceError::WorkerStopped)?;
        self.color = scene.color;
        self.scene = scene;
        Ok(())
    }

    fn error(&self) -> Option<String> {
        self.worker_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn stop(&mut self) {
        let _ = self.sender.send(LightingCommand::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct VerifiedWirelessEndpoint {
    hid: HidDevice,
    identity: ModelIdentity,
}

impl VerifiedWirelessEndpoint {
    fn open(attempts: usize) -> Result<Self, DeviceError> {
        let hid = open_wireless_config_endpoint()?;
        let identity = query_model(&hid, attempts)?;
        if !identity.supports_verified_wireless_writes() {
            return Err(DeviceError::UnsupportedVariant(identity.variant));
        }
        Ok(Self { hid, identity })
    }

    fn read_lighting_record(&self) -> Result<Vec<u8>, DeviceError> {
        read_lighting_record(&self.hid)
    }

    fn write_lighting_record(&self, payload: &[u8]) -> Result<(), DeviceError> {
        write_lighting_record(&self.hid, payload)
    }

    fn read_fn_record(&self) -> Result<Vec<u8>, DeviceError> {
        read_matrix_record_with_retries(&self.hid, 1)
    }

    fn write_fn_record(&self, payload: &[u8]) -> Result<(), DeviceError> {
        write_matrix_record(&self.hid, 1, payload)
    }
}

impl Drop for LightingSession {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lighting_worker(
    hid: HidDevice,
    receiver: Receiver<LightingCommand>,
    initial_scene: LightingScene,
    worker_error: Arc<Mutex<Option<String>>>,
) {
    let mut scene = initial_scene;
    let mut scene_started = Instant::now();

    loop {
        match receiver.recv_timeout(scene.frame_interval()) {
            Ok(LightingCommand::SetScene(next_scene)) => {
                scene = next_scene;
                scene_started = Instant::now();
            }
            Ok(LightingCommand::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }

        if let Err(error) = write_scene(&hid, &scene, scene_started.elapsed()) {
            *worker_error
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error.to_string());
            break;
        }
    }
}

fn write_scene(
    hid: &HidDevice,
    scene: &LightingScene,
    elapsed: Duration,
) -> Result<(), DeviceError> {
    let reports = scene
        .render(elapsed)
        .map_err(|error| DeviceError::Protocol(error.to_string()))?;

    for (index, report) in reports.iter().enumerate() {
        write_report(hid, report)?;
        if index + 1 < reports.len() {
            thread::sleep(REPORT_GAP);
        }
    }
    Ok(())
}

fn write_report(hid: &HidDevice, report: &[u8; 20]) -> Result<(), DeviceError> {
    match hid.write(report) {
        Ok(20) => Ok(()),
        Ok(length) => Err(DeviceError::Io(format!("short write ({length}/20 bytes)"))),
        Err(error) => Err(DeviceError::Io(error.to_string())),
    }
}

fn open_wireless_config_endpoint() -> Result<HidDevice, DeviceError> {
    let api = HidApi::new().map_err(|error| DeviceError::Open(error.to_string()))?;
    let endpoint = api
        .device_list()
        .find(|device| {
            device.vendor_id() == RECEIVER_VENDOR_ID
                && device.product_id() == RECEIVER_PRODUCT_ID
                && device.usage_page() == CONFIG_USAGE_PAGE
                && device.usage() == CONFIG_USAGE
        })
        .ok_or(DeviceError::ReceiverNotFound)?;

    api.open_path(endpoint.path())
        .map_err(|error| DeviceError::Open(classify_open_error(&error.to_string())))
}

fn classify_open_error(detail: &str) -> String {
    let lowercase = detail.to_ascii_lowercase();
    if lowercase.contains("access denied")
        || lowercase.contains("sharing violation")
        || lowercase.contains("being used by another process")
    {
        format!(
            "the receiver configuration endpoint is busy ({detail}). Close the official AULA software or another keyboard tool, then refresh"
        )
    } else {
        detail.to_owned()
    }
}

fn query_model(hid: &HidDevice, attempts: usize) -> Result<ModelIdentity, DeviceError> {
    let request = model_query();
    let mut response = [0_u8; 20];

    for _ in 0..attempts {
        write_report(hid, &request)?;
        match hid.read_timeout(&mut response, 250) {
            Ok(0) => thread::sleep(Duration::from_millis(50)),
            Ok(20) => {
                return parse_model_response(&response)
                    .map_err(|error| DeviceError::Protocol(error.to_string()));
            }
            Ok(length) => {
                return Err(DeviceError::Protocol(format!(
                    "unexpected response length {length}"
                )));
            }
            Err(error) => return Err(DeviceError::Io(error.to_string())),
        }
    }

    Err(DeviceError::Timeout)
}

fn drain_pending_reports(hid: &HidDevice) -> Result<(), DeviceError> {
    for _ in 0..64 {
        let mut pending = [0_u8; 20];
        match hid.read_timeout(&mut pending, 10) {
            Ok(0) => return Ok(()),
            Ok(20) => {}
            Ok(length) => {
                return Err(DeviceError::Protocol(format!(
                    "unexpected pending response length {length}"
                )));
            }
            Err(error) => return Err(DeviceError::Io(error.to_string())),
        }
    }
    Ok(())
}

fn read_lighting_record(hid: &HidDevice) -> Result<Vec<u8>, DeviceError> {
    drain_pending_reports(hid)?;
    let request = static_read_query(StaticRead::Lighting)
        .map_err(|error| DeviceError::Protocol(error.to_string()))?;
    write_report(hid, &request)?;

    let mut chunks = Vec::new();
    let mut expected_count = None;
    let mut timeouts = 0;
    let mut ignored = 0;
    while chunks.len() < usize::from(expected_count.unwrap_or(1)) && timeouts < 5 && ignored < 20 {
        let mut response = [0_u8; 20];
        match hid.read_timeout(&mut response, 500) {
            Ok(0) => timeouts += 1,
            Ok(20) => match parse_static_read_chunk(&response, StaticRead::Lighting) {
                Ok(chunk) => {
                    if expected_count.is_some_and(|count| count != chunk.packet_count) {
                        return Err(DeviceError::Protocol(
                            "lighting packet count changed during response".to_owned(),
                        ));
                    }
                    expected_count = Some(chunk.packet_count);
                    chunks.push(chunk);
                }
                Err(ProtocolError::WrongCommand(_)) => ignored += 1,
                Err(error) => return Err(DeviceError::Protocol(error.to_string())),
            },
            Ok(length) => {
                return Err(DeviceError::Protocol(format!(
                    "unexpected lighting response length {length}"
                )));
            }
            Err(error) => return Err(DeviceError::Io(error.to_string())),
        }
    }

    let payload =
        reassemble_read_chunks(chunks).map_err(|error| DeviceError::Protocol(error.to_string()))?;
    if payload.len() != LIGHTING_RECORD_LEN {
        return Err(DeviceError::Protocol(format!(
            "lighting record length changed: expected {LIGHTING_RECORD_LEN}, got {}",
            payload.len()
        )));
    }
    Ok(payload)
}

fn write_lighting_record(hid: &HidDevice, payload: &[u8]) -> Result<(), DeviceError> {
    let reports = encode_lighting_record_candidate(payload)
        .map_err(|error| DeviceError::Protocol(error.to_string()))?;
    for (packet_index, report) in reports.iter().enumerate() {
        write_report(hid, report)?;
        let mut acknowledged = false;
        for _ in 0..20 {
            let mut response = [0_u8; 20];
            match hid.read_timeout(&mut response, 1000) {
                Ok(0) => continue,
                Ok(20) => {
                    match parse_static_write_ack_candidate(&response, 0x04, packet_index as u8) {
                        Ok(()) if response == *report => {
                            acknowledged = true;
                            break;
                        }
                        Ok(()) => {
                            return Err(DeviceError::Protocol(format!(
                                "lighting packet {packet_index} acknowledgement was not an exact echo"
                            )));
                        }
                        Err(ProtocolError::WrongCommand(_)) => continue,
                        Err(error) => return Err(DeviceError::Protocol(error.to_string())),
                    }
                }
                Ok(length) => {
                    return Err(DeviceError::Protocol(format!(
                        "unexpected acknowledgement length {length}"
                    )));
                }
                Err(error) => return Err(DeviceError::Io(error.to_string())),
            }
        }
        if !acknowledged {
            return Err(DeviceError::Timeout);
        }
    }
    Ok(())
}

fn read_matrix_record(hid: &HidDevice, layer: u8) -> Result<Vec<u8>, DeviceError> {
    drain_pending_reports(hid)?;
    let kind = StaticRead::Matrix { layer };
    let request =
        static_read_query(kind).map_err(|error| DeviceError::Protocol(error.to_string()))?;
    write_report(hid, &request)?;

    let mut chunks = Vec::new();
    let mut expected_count = None;
    let mut timeouts = 0;
    let mut ignored = 0;
    while chunks.len() < usize::from(expected_count.unwrap_or(1)) && timeouts < 5 && ignored < 20 {
        let mut response = [0_u8; 20];
        match hid.read_timeout(&mut response, 500) {
            Ok(0) => timeouts += 1,
            Ok(20) => match parse_static_read_chunk(&response, kind) {
                Ok(chunk) => {
                    if expected_count.is_some_and(|count| count != chunk.packet_count) {
                        return Err(DeviceError::Protocol(
                            "matrix packet count changed during response".to_owned(),
                        ));
                    }
                    expected_count = Some(chunk.packet_count);
                    chunks.push(chunk);
                }
                Err(ProtocolError::WrongCommand(_)) => ignored += 1,
                Err(error) => return Err(DeviceError::Protocol(error.to_string())),
            },
            Ok(length) => {
                return Err(DeviceError::Protocol(format!(
                    "unexpected matrix response length {length}"
                )));
            }
            Err(error) => return Err(DeviceError::Io(error.to_string())),
        }
    }

    let payload =
        reassemble_read_chunks(chunks).map_err(|error| DeviceError::Protocol(error.to_string()))?;
    parse_matrix_record_candidate(&payload)
        .map_err(|error| DeviceError::Protocol(error.to_string()))?;
    Ok(payload)
}

fn read_matrix_record_with_retries(hid: &HidDevice, layer: u8) -> Result<Vec<u8>, DeviceError> {
    let mut errors = Vec::new();
    for _ in 0..3 {
        match read_matrix_record(hid, layer) {
            Ok(payload) => return Ok(payload),
            Err(error) => errors.push(error.to_string()),
        }
    }
    Err(DeviceError::Protocol(format!(
        "matrix read failed after three attempts: {}",
        errors.join("; ")
    )))
}

fn write_matrix_record(hid: &HidDevice, layer: u8, payload: &[u8]) -> Result<(), DeviceError> {
    let reports = encode_matrix_record_candidate(layer, payload)
        .map_err(|error| DeviceError::Protocol(error.to_string()))?;
    for (packet_index, report) in reports.iter().enumerate() {
        write_report(hid, report)?;
        let mut acknowledged = false;
        for _ in 0..20 {
            let mut response = [0_u8; 20];
            match hid.read_timeout(&mut response, 1000) {
                Ok(0) => continue,
                Ok(20) => {
                    match parse_static_write_ack_candidate(&response, 0x01, packet_index as u8) {
                        Ok(()) if response == *report => {
                            acknowledged = true;
                            break;
                        }
                        Ok(()) => {
                            return Err(DeviceError::Protocol(format!(
                                "matrix packet {packet_index} acknowledgement was not an exact echo"
                            )));
                        }
                        Err(ProtocolError::WrongCommand(_)) => continue,
                        Err(error) => return Err(DeviceError::Protocol(error.to_string())),
                    }
                }
                Ok(length) => {
                    return Err(DeviceError::Protocol(format!(
                        "unexpected matrix acknowledgement length {length}"
                    )));
                }
                Err(error) => return Err(DeviceError::Io(error.to_string())),
            }
        }
        if !acknowledged {
            return Err(DeviceError::Timeout);
        }
    }
    Ok(())
}

fn fn_layer_snapshot(
    record: &[u8],
    message: impl Into<String>,
) -> Result<FnLayerSnapshot, DeviceError> {
    let slots = parse_matrix_record_candidate(record)
        .map_err(|error| DeviceError::Protocol(error.to_string()))?;
    let mappings = F75_LED_INDICES
        .iter()
        .copied()
        .filter(|index| *index != 84)
        .map(|led_index| {
            let action = FnAction::from_raw(slots[usize::from(led_index)].raw);
            FnMapping {
                led_index,
                editable: !PROTECTED_FN_SLOTS.contains(&led_index)
                    && !matches!(action, FnAction::Opaque { .. }),
                action,
            }
        })
        .collect();
    Ok(FnLayerSnapshot {
        mappings,
        restore_available: false,
        message: message.into(),
    })
}

pub struct DeviceService {
    session: Option<LightingSession>,
    queued_scene: Option<LightingScene>,
    live_activity: Option<Instant>,
    power_policy: PowerPolicy,
    stable_snapshot: Option<DeviceSnapshot>,
    pending_state: Option<(ConnectionState, u8)>,
    onboard_effect: Option<OnboardEffect>,
}

impl DeviceService {
    pub fn new() -> Self {
        Self {
            session: None,
            queued_scene: None,
            live_activity: None,
            power_policy: PowerPolicy::default(),
            stable_snapshot: None,
            pending_state: None,
            onboard_effect: None,
        }
    }

    pub fn snapshot(&mut self) -> DeviceSnapshot {
        let candidate = self.snapshot_once();
        self.stabilize(candidate)
    }

    fn snapshot_once(&mut self) -> DeviceSnapshot {
        if self.idle_stop_due()
            && let Some(mut session) = self.session.take()
        {
            session.stop();
            self.live_activity = None;
            return self.decorate(DeviceSnapshot {
                state: ConnectionState::Connected,
                device_name: Some(session.identity.model.to_string()),
                transport: Some("2.4 GHz receiver".to_owned()),
                model_id: Some(format!("0x{:02X}", session.identity.model.id())),
                profile_revision: Some(session.identity.profile_revision),
                live_control: false,
                live_effect: None,
                live_color: None,
                onboard_effect: None,
                queued_lighting: false,
                idle_stop_seconds: None,
                link_budget: None,
                message: format!(
                    "Live control stopped after {} minutes without a change.",
                    self.power_policy.idle_stop_minutes
                ),
            });
        }

        if let Some(session) = self.session.as_ref() {
            if let Some(error) = session.error() {
                self.session.take();
                self.live_activity = None;
                return self.decorate(DeviceSnapshot::unavailable(format!(
                    "{error}. The live session was stopped; reconnect and apply again."
                )));
            }
            return self.decorate(DeviceSnapshot::connected(session.identity, Some(session)));
        }

        match VerifiedWirelessEndpoint::open(3) {
            Ok(endpoint) => {
                let identity = endpoint.identity;
                if let Some(scene) = self.queued_scene.take() {
                    match LightingSession::start(endpoint, scene.clone()) {
                        Ok(session) => {
                            self.session = Some(session);
                            self.live_activity = Some(Instant::now());
                            self.decorate(DeviceSnapshot::connected(
                                identity,
                                self.session.as_ref(),
                            ))
                        }
                        Err(error) => {
                            self.queued_scene = Some(scene);
                            self.decorate(DeviceSnapshot::unavailable(format!(
                                "Keyboard woke, but the queued lighting could not start: {error}"
                            )))
                        }
                    }
                } else {
                    if self.onboard_effect.is_none()
                        && let Ok(record) = endpoint.read_lighting_record()
                        && let Ok(candidate) = parse_lighting_record_candidate(&record)
                    {
                        self.onboard_effect = Some(OnboardEffect::from_code(candidate.effect_code));
                    }
                    self.decorate(DeviceSnapshot::connected(identity, None))
                }
            }
            Err(DeviceError::UnsupportedVariant(variant)) => {
                self.decorate(DeviceSnapshot::unavailable(format!(
                    "Detected {}, which this build does not control.",
                    variant
                )))
            }
            Err(DeviceError::Timeout) => self.decorate(DeviceSnapshot::asleep()),
            Err(DeviceError::ReceiverNotFound) => self.decorate(DeviceSnapshot::disconnected()),
            Err(error) => self.decorate(DeviceSnapshot::unavailable(error.to_string())),
        }
    }

    fn stabilize(&mut self, candidate: DeviceSnapshot) -> DeviceSnapshot {
        if candidate.live_control || candidate.queued_lighting {
            self.pending_state = None;
            self.stable_snapshot = Some(candidate.clone());
            return candidate;
        }

        let Some(stable) = self.stable_snapshot.as_ref() else {
            self.stable_snapshot = Some(candidate.clone());
            return candidate;
        };
        if stable.state == candidate.state {
            self.pending_state = None;
            self.stable_snapshot = Some(candidate.clone());
            return candidate;
        }

        let confirmations = match self.pending_state {
            Some((state, confirmations)) if state == candidate.state => confirmations + 1,
            _ => 1,
        };
        if confirmations >= 2 {
            self.pending_state = None;
            self.stable_snapshot = Some(candidate.clone());
            return candidate;
        }

        self.pending_state = Some((candidate.state, confirmations));
        let mut confirming = stable.clone();
        confirming.message = format!(
            "{} A connection change was detected and is being confirmed.",
            confirming.message
        );
        confirming
    }

    pub fn apply_lighting(
        &mut self,
        intent: LightingIntent,
    ) -> Result<DeviceSnapshot, DeviceError> {
        let scene = LightingScene::from_intent(intent)?;

        let mut updated_session = None;
        if let Some(session) = self.session.as_mut() {
            if session.error().is_none() {
                session.set_scene(scene.clone())?;
                self.queued_scene = None;
                self.live_activity = Some(Instant::now());
                updated_session = Some(DeviceSnapshot::connected(session.identity, Some(session)));
            } else {
                self.session.take();
                self.live_activity = None;
            }
        }
        if let Some(snapshot) = updated_session {
            return Ok(self.decorate(snapshot));
        }

        let endpoint = match VerifiedWirelessEndpoint::open(8) {
            Ok(endpoint) => endpoint,
            Err(DeviceError::Timeout) => {
                self.queued_scene = Some(scene);
                let mut snapshot = self.decorate(DeviceSnapshot::asleep());
                snapshot.message =
                    "Keyboard is asleep. Your lighting change is queued once; press a key to wake it."
                        .to_owned();
                return Ok(snapshot);
            }
            Err(error) => return Err(error),
        };
        let identity = endpoint.identity;

        self.session = Some(LightingSession::start(endpoint, scene)?);
        self.queued_scene = None;
        self.live_activity = Some(Instant::now());
        Ok(self.decorate(DeviceSnapshot::connected(identity, self.session.as_ref())))
    }

    pub fn apply_onboard_effect(&mut self, code: u8) -> Result<DeviceSnapshot, DeviceError> {
        if !OnboardEffect::is_verified_write(code) {
            return Err(DeviceError::InvalidOnboardEffect(code));
        }

        self.queued_scene = None;
        self.live_activity = None;
        if let Some(mut session) = self.session.take() {
            session.stop();
        }

        let endpoint = VerifiedWirelessEndpoint::open(8)?;
        let identity = endpoint.identity;
        let original = endpoint.read_lighting_record()?;
        let original_candidate = parse_lighting_record_candidate(&original)
            .map_err(|error| DeviceError::Protocol(error.to_string()))?;
        self.onboard_effect = Some(OnboardEffect::from_code(original_candidate.effect_code));

        let mut updated = original.clone();
        updated[LIGHTING_EFFECT_CODE_OFFSET] = code;
        let write_result = endpoint.write_lighting_record(&updated).and_then(|()| {
            let readback = endpoint.read_lighting_record()?;
            if readback != updated {
                return Err(DeviceError::Protocol(
                    "onboard effect readback did not exactly match the requested record".to_owned(),
                ));
            }
            Ok(())
        });

        if let Err(error) = write_result {
            let restore_result = endpoint
                .write_lighting_record(&original)
                .and_then(|()| endpoint.read_lighting_record())
                .and_then(|readback| {
                    if readback == original {
                        Ok(())
                    } else {
                        Err(DeviceError::Protocol(
                            "automatic restore readback did not match the saved record".to_owned(),
                        ))
                    }
                });
            return match restore_result {
                Ok(()) => Err(error),
                Err(restore_error) => Err(DeviceError::Protocol(format!(
                    "{error}; automatic restore also failed: {restore_error}"
                ))),
            };
        }

        self.onboard_effect = Some(OnboardEffect::from_code(code));
        let mut snapshot = DeviceSnapshot::connected(identity, None);
        snapshot.message =
            "Onboard effect saved and verified. It will continue without F75 Studio.".to_owned();
        Ok(self.decorate(snapshot))
    }

    pub fn read_fn_layer(&mut self) -> Result<FnLayerSnapshot, DeviceError> {
        let live_scene = self.pause_live_for_exclusive_io();
        let result = (|| {
            let endpoint = VerifiedWirelessEndpoint::open(8)?;
            let record = endpoint.read_fn_record()?;
            fn_layer_snapshot(&record, "Fn layer read from the keyboard.")
        })();
        self.finish_exclusive_io(live_scene, result)
    }

    pub fn read_fn_record_for_backup(&mut self) -> Result<Vec<u8>, DeviceError> {
        let live_scene = self.pause_live_for_exclusive_io();
        let result = (|| VerifiedWirelessEndpoint::open(8)?.read_fn_record())();
        self.finish_exclusive_io(live_scene, result)
    }

    pub fn apply_fn_mapping(
        &mut self,
        intent: FnMappingIntent,
        expected_original: &[u8],
    ) -> Result<FnLayerSnapshot, DeviceError> {
        if !F75_LED_INDICES.contains(&intent.led_index) || intent.led_index == 84 {
            return Err(DeviceError::InvalidMapping(format!(
                "slot {} is not a key in the verified F75 matrix",
                intent.led_index
            )));
        }
        if PROTECTED_FN_SLOTS.contains(&intent.led_index) {
            return Err(DeviceError::InvalidMapping(
                "the Fn key and knob are protected".to_owned(),
            ));
        }
        let replacement = intent.action.verified_raw()?;
        parse_matrix_record_candidate(expected_original)
            .map_err(|error| DeviceError::Protocol(error.to_string()))?;

        let live_scene = self.pause_live_for_exclusive_io();
        let result = (|| {
            let endpoint = VerifiedWirelessEndpoint::open(8)?;
            let original = endpoint.read_fn_record()?;
            if original != expected_original {
                return Err(DeviceError::InvalidMapping(
                    "the Fn layer changed after the backup was saved; refresh and try again"
                        .to_owned(),
                ));
            }
            let slots = parse_matrix_record_candidate(&original)
                .map_err(|error| DeviceError::Protocol(error.to_string()))?;
            if matches!(
                slots[usize::from(intent.led_index)].kind(),
                MatrixActionKindCandidate::Opaque { .. }
            ) {
                return Err(DeviceError::InvalidMapping(
                    "this key currently uses an opaque firmware action and is read-only".to_owned(),
                ));
            }

            let mut updated = original.clone();
            let offset = usize::from(intent.led_index) * MATRIX_ACTION_LEN;
            updated[offset..offset + MATRIX_ACTION_LEN].copy_from_slice(&replacement);
            let write_result = endpoint.write_fn_record(&updated).and_then(|()| {
                let readback = endpoint.read_fn_record()?;
                if readback == updated {
                    Ok(())
                } else {
                    Err(DeviceError::Protocol(
                        "Fn mapping readback did not exactly match the requested record".to_owned(),
                    ))
                }
            });
            if let Err(error) = write_result {
                let restore_result = endpoint
                    .write_fn_record(&original)
                    .and_then(|()| endpoint.read_fn_record())
                    .and_then(|readback| {
                        if readback == original {
                            Ok(())
                        } else {
                            Err(DeviceError::Protocol(
                                "automatic Fn-layer restore did not match the saved record"
                                    .to_owned(),
                            ))
                        }
                    });
                return match restore_result {
                    Ok(()) => Err(error),
                    Err(restore_error) => Err(DeviceError::Protocol(format!(
                        "{error}; automatic restore also failed: {restore_error}"
                    ))),
                };
            }

            fn_layer_snapshot(
                &updated,
                format!(
                    "Fn action for matrix slot {} saved and verified.",
                    intent.led_index
                ),
            )
        })();
        self.finish_exclusive_io(live_scene, result)
    }

    pub fn restore_fn_layer(
        &mut self,
        saved_record: &[u8],
    ) -> Result<FnLayerSnapshot, DeviceError> {
        parse_matrix_record_candidate(saved_record)
            .map_err(|error| DeviceError::Protocol(error.to_string()))?;
        let live_scene = self.pause_live_for_exclusive_io();
        let result = (|| {
            let endpoint = VerifiedWirelessEndpoint::open(8)?;
            let before_restore = endpoint.read_fn_record()?;
            let restore_result = endpoint.write_fn_record(saved_record).and_then(|()| {
                let readback = endpoint.read_fn_record()?;
                if readback == saved_record {
                    Ok(())
                } else {
                    Err(DeviceError::Protocol(
                        "restored Fn layer did not exactly match the saved backup".to_owned(),
                    ))
                }
            });
            if let Err(error) = restore_result {
                let _ = endpoint.write_fn_record(&before_restore);
                return Err(error);
            }
            fn_layer_snapshot(saved_record, "Saved Fn-layer backup restored and verified.")
        })();
        self.finish_exclusive_io(live_scene, result)
    }

    fn pause_live_for_exclusive_io(&mut self) -> Option<LightingScene> {
        self.queued_scene = None;
        self.live_activity = None;
        if let Some(mut session) = self.session.take() {
            let scene = session.scene.clone();
            session.stop();
            return Some(scene);
        }
        None
    }

    fn finish_exclusive_io<T>(
        &mut self,
        live_scene: Option<LightingScene>,
        operation: Result<T, DeviceError>,
    ) -> Result<T, DeviceError> {
        let resume = if let Some(scene) = live_scene {
            VerifiedWirelessEndpoint::open(8)
                .and_then(|endpoint| LightingSession::start(endpoint, scene))
                .map(|session| {
                    self.session = Some(session);
                    self.live_activity = Some(Instant::now());
                })
        } else {
            Ok(())
        };
        match (operation, resume) {
            (Ok(value), Ok(())) => Ok(value),
            (Err(error), Ok(())) => Err(error),
            (Ok(_), Err(resume_error)) => Err(DeviceError::Io(format!(
                "device operation succeeded, but live lighting could not resume: {resume_error}"
            ))),
            (Err(error), Err(resume_error)) => Err(DeviceError::Io(format!(
                "{error}; live lighting also could not resume: {resume_error}"
            ))),
        }
    }

    pub fn stop_live_control(&mut self) -> DeviceSnapshot {
        self.queued_scene = None;
        self.live_activity = None;
        if let Some(mut session) = self.session.take() {
            session.stop();
            return self.decorate(DeviceSnapshot {
                state: ConnectionState::Connected,
                device_name: Some(session.identity.model.to_string()),
                transport: Some("2.4 GHz receiver".to_owned()),
                model_id: Some(format!("0x{:02X}", session.identity.model.id())),
                profile_revision: Some(session.identity.profile_revision),
                live_control: false,
                live_effect: None,
                live_color: None,
                onboard_effect: None,
                queued_lighting: false,
                idle_stop_seconds: None,
                link_budget: None,
                message: "Live control stopped. The onboard pattern will resume shortly."
                    .to_owned(),
            });
        }

        self.snapshot()
    }

    pub fn suspend_live_control(&mut self) -> DeviceSnapshot {
        self.stop_for_system_event(
            "Live control stopped for system suspend. Apply again after resuming.",
        )
    }

    pub fn lock_live_control(&mut self) -> DeviceSnapshot {
        self.stop_for_system_event(
            "Live control stopped because Windows was locked. Apply again after unlocking.",
        )
    }

    fn stop_for_system_event(&mut self, message: &str) -> DeviceSnapshot {
        self.queued_scene = None;
        self.live_activity = None;
        if let Some(mut session) = self.session.take() {
            session.stop();
            return self.decorate(DeviceSnapshot {
                state: ConnectionState::Connected,
                device_name: Some(session.identity.model.to_string()),
                transport: Some("2.4 GHz receiver".to_owned()),
                model_id: Some(format!("0x{:02X}", session.identity.model.id())),
                profile_revision: Some(session.identity.profile_revision),
                live_control: false,
                live_effect: None,
                live_color: None,
                onboard_effect: None,
                queued_lighting: false,
                idle_stop_seconds: None,
                link_budget: None,
                message: message.to_owned(),
            });
        }

        let mut snapshot = self
            .stable_snapshot
            .clone()
            .unwrap_or_else(|| DeviceSnapshot::unavailable(message));
        snapshot.live_control = false;
        snapshot.live_effect = None;
        snapshot.live_color = None;
        snapshot.queued_lighting = false;
        snapshot.idle_stop_seconds = None;
        snapshot.message = message.to_owned();
        self.stable_snapshot = Some(snapshot.clone());
        snapshot
    }

    pub fn power_policy(&self) -> PowerPolicy {
        self.power_policy
    }

    pub fn set_power_policy(&mut self, policy: PowerPolicy) -> Result<PowerPolicy, DeviceError> {
        if !(MIN_IDLE_STOP_MINUTES..=MAX_IDLE_STOP_MINUTES).contains(&policy.idle_stop_minutes) {
            return Err(DeviceError::InvalidLighting(format!(
                "idle stop must be between {MIN_IDLE_STOP_MINUTES} and {MAX_IDLE_STOP_MINUTES} minutes"
            )));
        }
        self.power_policy = policy;
        Ok(policy)
    }

    fn idle_stop_due(&self) -> bool {
        self.session.is_some()
            && self.power_policy.auto_stop_enabled
            && self.live_activity.is_some_and(|activity| {
                activity.elapsed()
                    >= Duration::from_secs(u64::from(self.power_policy.idle_stop_minutes) * 60)
            })
    }

    fn decorate(&self, mut snapshot: DeviceSnapshot) -> DeviceSnapshot {
        snapshot.onboard_effect = if snapshot.state == ConnectionState::Connected {
            self.onboard_effect.clone()
        } else {
            None
        };
        snapshot.queued_lighting = self.queued_scene.is_some();
        snapshot.idle_stop_seconds = if snapshot.live_control && self.power_policy.auto_stop_enabled
        {
            self.live_activity.map(|activity| {
                let timeout =
                    Duration::from_secs(u64::from(self.power_policy.idle_stop_minutes) * 60);
                timeout.saturating_sub(activity.elapsed()).as_secs()
            })
        } else {
            None
        };
        if !snapshot.live_control {
            snapshot.link_budget = None;
        }
        snapshot
    }
}

impl Default for DeviceService {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DeviceService {
    fn drop(&mut self) {
        if let Some(mut session) = self.session.take() {
            session.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_connection_states_for_the_frontend_contract() {
        assert_eq!(
            serde_json::to_string(&ConnectionState::OffChannel).unwrap(),
            "\"offChannel\""
        );
    }

    #[test]
    fn serializes_live_effects_for_the_frontend_contract() {
        assert_eq!(
            serde_json::to_string(&LiveEffect::Breathe).unwrap(),
            "\"breathe\""
        );
        assert_eq!(
            serde_json::to_string(&LiveEffect::PerKey).unwrap(),
            "\"perKey\""
        );
    }

    #[test]
    fn onboard_effect_write_set_is_explicit_and_names_stay_honest() {
        assert!(OnboardEffect::is_verified_write(0x07));
        assert!(OnboardEffect::is_verified_write(0x0a));
        assert!(OnboardEffect::is_verified_write(0x0f));
        assert!(!OnboardEffect::is_verified_write(0x08));

        let named = OnboardEffect::from_code(0x07);
        assert_eq!(named.label, "Key-reactive wave");
        assert!(named.name_verified);

        let unnamed = OnboardEffect::from_code(0x0a);
        assert_eq!(unnamed.label, "Onboard effect 0A");
        assert!(!unnamed.name_verified);
        assert_eq!(
            serde_json::to_value(unnamed).unwrap()["nameVerified"],
            false
        );
    }

    #[test]
    fn fn_actions_only_encode_verified_standard_families() {
        assert_eq!(
            FnAction::Keyboard {
                modifiers: 0,
                usage: 0x04
            }
            .verified_raw()
            .unwrap(),
            [0x00, 0x00, 0x00, 0x04]
        );
        assert_eq!(
            FnAction::Consumer { usage: 0x00cd }.verified_raw().unwrap(),
            [0x02, 0x00, 0x00, 0xcd]
        );
        assert!(FnAction::Consumer { usage: 0x0223 }.verified_raw().is_err());
        assert!(
            FnAction::Opaque {
                family: 7,
                data: [0, 0, 4]
            }
            .verified_raw()
            .is_err()
        );
    }

    #[test]
    fn fn_snapshot_protects_fn_knob_and_opaque_firmware_actions() {
        let mut record = vec![0_u8; f75_protocol::research::MATRIX_RECORD_LEN];
        record[24 * 4..24 * 4 + 4].copy_from_slice(&[0x00, 0x04, 0x00, 0x2b]);
        record[53 * 4..53 * 4 + 4].copy_from_slice(&[0x0d, 0, 0, 0]);
        record[84 * 4..84 * 4 + 4].copy_from_slice(&[0x07, 0, 0, 0x1d]);

        let snapshot = fn_layer_snapshot(&record, "read").unwrap();
        assert_eq!(snapshot.mappings.len(), 80);
        assert!(
            snapshot
                .mappings
                .iter()
                .find(|mapping| mapping.led_index == 24)
                .unwrap()
                .editable
        );
        assert!(
            !snapshot
                .mappings
                .iter()
                .find(|mapping| mapping.led_index == 53)
                .unwrap()
                .editable
        );
        assert!(
            !snapshot
                .mappings
                .iter()
                .any(|mapping| mapping.led_index == 84)
        );
    }

    #[test]
    fn exclusive_device_io_pauses_without_forgetting_the_live_scene() {
        let scene = LightingScene::new(LiveEffect::Wave, Rgb::new(12, 34, 56), 1.4);
        let (sender, receiver) = mpsc::channel::<LightingCommand>();
        let join = thread::spawn(move || {
            let _ = receiver.recv();
        });
        let identity = ModelIdentity {
            model: f75_protocol::Model::AulaF75,
            variant: DeviceVariant::F75TriMode,
            signature: [0x03, 0, 0, 0, 0, 0xcd],
            profile_revision: 1,
        };
        let mut service = DeviceService::new();
        service.session = Some(LightingSession {
            sender,
            join: Some(join),
            worker_error: Arc::new(Mutex::new(None)),
            identity,
            color: scene.color,
            scene: scene.clone(),
        });
        service.live_activity = Some(Instant::now());

        let paused = service
            .pause_live_for_exclusive_io()
            .expect("active scene is retained");

        assert_eq!(paused.effect, LiveEffect::Wave);
        assert_eq!(paused.color, Rgb::new(12, 34, 56));
        assert_eq!(paused.speed, 1.4);
        assert!(service.session.is_none());
        assert!(service.live_activity.is_none());
    }

    #[test]
    fn scene_speed_is_clamped_inside_the_module() {
        let slow = LightingScene::new(LiveEffect::Wave, Rgb::new(1, 2, 3), -10.0);
        let fast = LightingScene::new(LiveEffect::Wave, Rgb::new(1, 2, 3), 20.0);

        assert_eq!(slow.speed, MIN_SPEED);
        assert_eq!(fast.speed, MAX_SPEED);
    }

    #[test]
    fn wave_groups_cover_every_physical_control_once() {
        let groups = wave_groups(Rgb::new(255, 80, 20), 1.0, Duration::from_millis(640));
        let mut indices = groups
            .iter()
            .flat_map(|(_, indices)| indices.iter().copied())
            .collect::<Vec<_>>();
        indices.sort_unstable();

        let mut expected = F75_LED_INDICES.to_vec();
        expected.sort_unstable();

        assert_eq!(indices, expected);
        assert!(groups.len() <= WAVE_LEVELS);
    }

    #[test]
    fn wave_frame_is_coalesced_below_the_naive_report_count() {
        let scene = LightingScene::new(LiveEffect::Wave, Rgb::new(120, 200, 255), 1.0);
        let reports = scene
            .render(Duration::from_millis(200))
            .expect("wave frame");

        assert!(reports.len() <= 9);
        assert!(reports.len() > 1);
    }

    #[test]
    fn complete_per_key_scene_is_grouped_and_renderable() {
        let keys = F75_LED_INDICES
            .iter()
            .map(|led_index| PerKeyColor {
                led_index: *led_index,
                red: 40,
                green: 80,
                blue: 120,
            })
            .collect();
        let scene = LightingScene::from_intent(LightingIntent::PerKey { keys })
            .expect("complete per-key scene");
        let reports = scene.render(Duration::ZERO).expect("per-key reports");

        assert_eq!(scene.effect, LiveEffect::PerKey);
        assert_eq!(scene.per_key_groups.as_ref().unwrap().len(), 1);
        assert_eq!(reports.len(), 7);
    }

    #[test]
    fn per_key_scene_rejects_incomplete_or_duplicate_indices() {
        let incomplete = vec![PerKeyColor {
            led_index: 0,
            red: 1,
            green: 2,
            blue: 3,
        }];
        assert!(matches!(
            LightingScene::from_intent(LightingIntent::PerKey { keys: incomplete }),
            Err(DeviceError::InvalidLighting(_))
        ));

        let mut duplicate = F75_LED_INDICES
            .iter()
            .map(|led_index| PerKeyColor {
                led_index: *led_index,
                red: 1,
                green: 2,
                blue: 3,
            })
            .collect::<Vec<_>>();
        duplicate[80].led_index = duplicate[0].led_index;
        assert!(matches!(
            LightingScene::from_intent(LightingIntent::PerKey { keys: duplicate }),
            Err(DeviceError::InvalidLighting(_))
        ));
    }

    #[test]
    fn power_policy_rejects_unsafe_idle_ranges() {
        let mut service = DeviceService::new();
        assert_eq!(service.power_policy(), PowerPolicy::default());
        assert!(
            service
                .set_power_policy(PowerPolicy {
                    auto_stop_enabled: true,
                    idle_stop_minutes: 0,
                })
                .is_err()
        );
        assert!(
            service
                .set_power_policy(PowerPolicy {
                    auto_stop_enabled: true,
                    idle_stop_minutes: 121,
                })
                .is_err()
        );
    }

    #[test]
    fn queued_scene_is_visible_without_claiming_live_control() {
        let mut service = DeviceService::new();
        service.queued_scene = Some(LightingScene::new(
            LiveEffect::Solid,
            Rgb::new(1, 2, 3),
            1.0,
        ));
        let snapshot = service.decorate(DeviceSnapshot::asleep());

        assert!(snapshot.queued_lighting);
        assert!(!snapshot.live_control);
        assert_eq!(snapshot.idle_stop_seconds, None);
    }

    #[test]
    fn connection_changes_require_two_observations_after_initial_state() {
        let mut service = DeviceService::new();
        let connected = DeviceSnapshot {
            state: ConnectionState::Connected,
            device_name: Some("AULA F75".to_owned()),
            transport: Some("2.4 GHz receiver".to_owned()),
            model_id: Some("0xCD".to_owned()),
            profile_revision: Some(1),
            live_control: false,
            live_effect: None,
            live_color: None,
            onboard_effect: None,
            queued_lighting: false,
            idle_stop_seconds: None,
            link_budget: None,
            message: "Ready".to_owned(),
        };
        let disconnected = DeviceSnapshot::disconnected();

        assert_eq!(
            service.stabilize(connected).state,
            ConnectionState::Connected
        );
        assert_eq!(
            service.stabilize(disconnected.clone()).state,
            ConnectionState::Connected
        );
        assert_eq!(
            service.stabilize(disconnected).state,
            ConnectionState::Disconnected
        );
    }

    #[test]
    fn endpoint_contention_has_an_actionable_diagnostic() {
        let message = classify_open_error("Access denied by operating system");
        assert!(message.contains("official AULA software"));
        assert!(message.contains("endpoint is busy"));
        assert_eq!(
            classify_open_error("device path disappeared"),
            "device path disappeared"
        );
    }

    #[test]
    fn unsupported_variant_error_names_the_signature_variant() {
        let error = DeviceError::UnsupportedVariant(DeviceVariant::F75Korean).to_string();
        assert!(error.contains("AULA F75 Korean"));
        assert!(error.contains("unsupported variant"));
    }

    #[test]
    fn provisional_link_budget_throttles_multi_report_scenes() {
        let solid = LightingScene::new(LiveEffect::Solid, Rgb::new(255, 80, 20), 1.0);
        let wave = LightingScene::new(LiveEffect::Wave, Rgb::new(255, 80, 20), 1.0);

        let solid_budget = solid.link_budget();
        let wave_budget = wave.link_budget();

        assert_eq!(solid_budget.reports_per_frame, 1);
        assert!(wave_budget.reports_per_frame > solid_budget.reports_per_frame);
        assert!(wave_budget.max_frames_per_second < solid_budget.max_frames_per_second);
        assert!(
            wave_budget.estimated_reports_per_second <= PROVISIONAL_MAX_REPORTS_PER_SECOND + 0.01
        );
        assert!(!wave_budget.measured);
    }
}
