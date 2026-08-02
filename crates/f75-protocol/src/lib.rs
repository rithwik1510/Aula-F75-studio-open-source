use std::fmt;

pub const WIRELESS_REPORT_ID: u8 = 0x13;
pub const WIRELESS_REPORT_LEN: usize = 20;
pub const MODEL_QUERY_COMMAND: u8 = 0x05;
pub const DIRECT_RGB_COMMAND: u8 = 0x88;
pub const DIRECT_SOLID_MODE: u8 = payload_descriptor(2, 3);
pub const F75_TRI_MODE_SIGNATURE: [u8; 6] = [0x03, 0x00, 0x00, 0x00, 0x00, 0xcd];
pub const F75_KOREAN_SIGNATURE: [u8; 6] = [0x03, 0x00, 0x00, 0x00, 0x01, 0x91];
pub const F75_WIRED_ONLY_SIGNATURE: [u8; 6] = [0x03, 0x00, 0x00, 0x00, 0x00, 0xe1];

const fn payload_descriptor(kind: u8, length: u8) -> u8 {
    (kind << 4) | (length & 0x0f)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Rgb {
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Model {
    AulaF75,
    AulaF99,
    Unknown(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceVariant {
    F75TriMode,
    F75Korean,
    F75WiredOnly,
    F99,
    Unknown([u8; 6]),
}

impl fmt::Display for DeviceVariant {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::F75TriMode => formatter.write_str("AULA F75 tri-mode"),
            Self::F75Korean => formatter.write_str("AULA F75 Korean"),
            Self::F75WiredOnly => formatter.write_str("AULA F75 wired-only"),
            Self::F99 => formatter.write_str("AULA F99"),
            Self::Unknown(signature) => write!(
                formatter,
                "unknown signature {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                signature[0], signature[1], signature[2], signature[3], signature[4], signature[5]
            ),
        }
    }
}

impl Model {
    pub fn from_id(id: u8) -> Self {
        match id {
            0xcd => Self::AulaF75,
            0xa4 => Self::AulaF99,
            other => Self::Unknown(other),
        }
    }

    pub fn id(self) -> u8 {
        match self {
            Self::AulaF75 => 0xcd,
            Self::AulaF99 => 0xa4,
            Self::Unknown(id) => id,
        }
    }
}

impl fmt::Display for Model {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AulaF75 => formatter.write_str("AULA F75"),
            Self::AulaF99 => formatter.write_str("AULA F99"),
            Self::Unknown(id) => write!(formatter, "unknown Sinowealth model 0x{id:02x}"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModelIdentity {
    pub model: Model,
    pub variant: DeviceVariant,
    pub signature: [u8; 6],
    pub profile_revision: u8,
}

impl ModelIdentity {
    pub fn supports_verified_wireless_writes(self) -> bool {
        self.variant == DeviceVariant::F75TriMode
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProtocolError {
    WrongLength { actual: usize, expected: usize },
    WrongReportId(u8),
    WrongCommand(u8),
    BadChecksum { actual: u8, expected: u8 },
    EmptyLightingPayload,
    TooManyLedsInGroup(usize),
    TooManyLightingChunks(usize),
    InvalidPacketCount(u8),
    InvalidPacketIndex { index: u8, count: u8 },
    DuplicatePacketIndex(u8),
    InconsistentPacketCount { expected: u8, actual: u8 },
    IncompletePacketSet { expected: u8, actual: usize },
    InvalidPayloadLength(u8),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength { actual, expected } => {
                write!(
                    formatter,
                    "wrong report length: got {actual}, expected {expected}"
                )
            }
            Self::WrongReportId(id) => write!(formatter, "unexpected report ID 0x{id:02x}"),
            Self::WrongCommand(command) => {
                write!(formatter, "unexpected command 0x{command:02x}")
            }
            Self::BadChecksum { actual, expected } => write!(
                formatter,
                "checksum mismatch: got 0x{actual:02x}, expected 0x{expected:02x}"
            ),
            Self::EmptyLightingPayload => formatter.write_str("lighting payload is empty"),
            Self::TooManyLedsInGroup(count) => {
                write!(formatter, "lighting group has too many LEDs: {count}")
            }
            Self::TooManyLightingChunks(count) => {
                write!(formatter, "lighting frame has too many chunks: {count}")
            }
            Self::InvalidPacketCount(count) => {
                write!(formatter, "invalid packet count {count}")
            }
            Self::InvalidPacketIndex { index, count } => {
                write!(
                    formatter,
                    "packet index {index} is outside packet count {count}"
                )
            }
            Self::DuplicatePacketIndex(index) => {
                write!(formatter, "packet index {index} appears more than once")
            }
            Self::InconsistentPacketCount { expected, actual } => write!(
                formatter,
                "packet count changed from {expected} to {actual} during one response"
            ),
            Self::IncompletePacketSet { expected, actual } => write!(
                formatter,
                "response contains {actual} of {expected} expected packets"
            ),
            Self::InvalidPayloadLength(length) => {
                write!(formatter, "packet payload length {length} exceeds 14 bytes")
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

pub fn additive_checksum(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .fold(0_u8, |checksum, byte| checksum.wrapping_add(*byte))
}

pub fn model_query() -> [u8; WIRELESS_REPORT_LEN] {
    let mut report = [0_u8; WIRELESS_REPORT_LEN];
    report[0] = WIRELESS_REPORT_ID;
    report[1] = MODEL_QUERY_COMMAND;
    report[2] = 0x01;
    report[19] = additive_checksum(&report[..19]);
    report
}

pub fn direct_solid_color(color: Rgb) -> [u8; WIRELESS_REPORT_LEN] {
    let mut report = [0_u8; WIRELESS_REPORT_LEN];
    report[0] = WIRELESS_REPORT_ID;
    report[1] = DIRECT_RGB_COMMAND;
    report[2] = 0x01;
    report[4] = DIRECT_SOLID_MODE;
    report[5] = color.red;
    report[6] = color.green;
    report[7] = color.blue;
    report[19] = additive_checksum(&report[..19]);
    report
}

pub fn direct_per_key(
    groups: &[(Rgb, &[u8])],
) -> Result<Vec<[u8; WIRELESS_REPORT_LEN]>, ProtocolError> {
    let mut payload = Vec::new();

    for (color, led_indices) in groups {
        let count = u8::try_from(led_indices.len())
            .map_err(|_| ProtocolError::TooManyLedsInGroup(led_indices.len()))?;
        if count == 0 {
            continue;
        }

        payload.extend_from_slice(&[color.red, color.green, color.blue, count]);
        payload.extend_from_slice(led_indices);
    }

    if payload.is_empty() {
        return Err(ProtocolError::EmptyLightingPayload);
    }

    let chunk_count = payload.len().div_ceil(14);
    let chunk_count_byte =
        u8::try_from(chunk_count).map_err(|_| ProtocolError::TooManyLightingChunks(chunk_count))?;
    let mut reports = Vec::with_capacity(chunk_count);

    for (chunk_index, chunk) in payload.chunks(14).enumerate() {
        let mut report = [0_u8; WIRELESS_REPORT_LEN];
        report[0] = WIRELESS_REPORT_ID;
        report[1] = DIRECT_RGB_COMMAND;
        report[2] = chunk_count_byte;
        report[3] = chunk_index as u8;
        report[4] = payload_descriptor(1, chunk.len() as u8);
        report[5..5 + chunk.len()].copy_from_slice(chunk);
        report[19] = additive_checksum(&report[..19]);
        reports.push(report);
    }

    Ok(reports)
}

pub fn parse_model_response(report: &[u8]) -> Result<ModelIdentity, ProtocolError> {
    if report.len() != WIRELESS_REPORT_LEN {
        return Err(ProtocolError::WrongLength {
            actual: report.len(),
            expected: WIRELESS_REPORT_LEN,
        });
    }
    if report[0] != WIRELESS_REPORT_ID {
        return Err(ProtocolError::WrongReportId(report[0]));
    }
    if report[1] != MODEL_QUERY_COMMAND {
        return Err(ProtocolError::WrongCommand(report[1]));
    }

    let expected = additive_checksum(&report[..19]);
    if report[19] != expected {
        return Err(ProtocolError::BadChecksum {
            actual: report[19],
            expected,
        });
    }

    let signature: [u8; 6] = report[5..11]
        .try_into()
        .expect("validated model responses always contain bytes 5..10");
    let variant = match signature {
        F75_TRI_MODE_SIGNATURE => DeviceVariant::F75TriMode,
        F75_KOREAN_SIGNATURE => DeviceVariant::F75Korean,
        F75_WIRED_ONLY_SIGNATURE => DeviceVariant::F75WiredOnly,
        signature if signature[5] == 0xa4 => DeviceVariant::F99,
        signature => DeviceVariant::Unknown(signature),
    };
    let model = match variant {
        DeviceVariant::F75TriMode | DeviceVariant::F75Korean | DeviceVariant::F75WiredOnly => {
            Model::AulaF75
        }
        DeviceVariant::F99 => Model::AulaF99,
        DeviceVariant::Unknown(signature) => Model::Unknown(signature[5]),
    };

    Ok(ModelIdentity {
        model,
        variant,
        signature,
        profile_revision: report[11],
    })
}

/// Statically derived protocol candidates. Most remain research-only; the
/// lighting read and exact-record write helpers are also used by the product
/// service for the narrow effect-code path verified on live tri-mode hardware.
pub mod research {
    use super::{ProtocolError, WIRELESS_REPORT_ID, WIRELESS_REPORT_LEN, additive_checksum};
    use std::collections::BTreeMap;

    pub const LIGHTING_RECORD_LEN: usize = 128;
    pub const LIGHTING_EFFECT_CODE_OFFSET: usize = 10;
    pub const LIGHTING_DYNAMIC_STATE_OFFSET_82: usize = 82;
    pub const MATRIX_RECORD_LEN: usize = 504;
    pub const MATRIX_SLOT_COUNT: usize = 126;
    pub const MATRIX_ACTION_LEN: usize = 4;
    const SET_LIGHTING_COMMAND: u8 = 0x04;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum StaticRead {
        Matrix { layer: u8 },
        Macro,
        Lighting,
        Onboard,
        Game,
        LedRgbTable,
    }

    impl StaticRead {
        pub const fn command(self) -> u8 {
            match self {
                Self::Matrix { .. } => 0x41,
                Self::Macro => 0x43,
                Self::Lighting => 0x44,
                Self::Onboard => 0x4a,
                Self::Game => 0x42,
                Self::LedRgbTable => 0x49,
            }
        }

        pub const fn response_command(self) -> u8 {
            self.command()
        }

        pub const fn selector(self) -> u8 {
            match self {
                Self::Matrix { layer } => layer,
                Self::Macro | Self::Lighting | Self::Onboard | Self::Game | Self::LedRgbTable => 0,
            }
        }

        pub const fn operation(self) -> &'static str {
            match self {
                Self::Matrix { layer: 0 } => "research-read-matrix-default",
                Self::Matrix { .. } => "research-read-matrix-fn",
                Self::Macro => "research-read-macro",
                Self::Lighting => "research-read-lighting",
                Self::Onboard => "research-read-onboard",
                Self::Game => "research-read-game",
                Self::LedRgbTable => "research-read-rgb-table",
            }
        }
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct ReadChunk {
        pub packet_count: u8,
        pub packet_index: u8,
        pub payload: Vec<u8>,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct LightingRecordCandidate {
        /// Raw firmware effect identifier. Stable captures around a physical
        /// Fn+\ step changed only this byte.
        pub effect_code: u8,
        /// This byte reacts immediately to Fn+Down/Fn+Up but also drifts
        /// without input. It is dynamic state, not a writable brightness field.
        pub dynamic_state_82: u8,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct MatrixActionCandidate {
        pub raw: [u8; MATRIX_ACTION_LEN],
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum MatrixActionKindCandidate {
        Empty,
        Keyboard { modifiers: u8, usage: u8 },
        Consumer { usage: u16 },
        Opaque { family: u8, data: [u8; 3] },
    }

    impl MatrixActionCandidate {
        pub fn kind(self) -> MatrixActionKindCandidate {
            match self.raw {
                [0, 0, 0, 0] => MatrixActionKindCandidate::Empty,
                [0, modifiers, 0, usage] => {
                    MatrixActionKindCandidate::Keyboard { modifiers, usage }
                }
                [2, 0, usage_high, usage_low] => MatrixActionKindCandidate::Consumer {
                    usage: u16::from_be_bytes([usage_high, usage_low]),
                },
                [family, a, b, c] => MatrixActionKindCandidate::Opaque {
                    family,
                    data: [a, b, c],
                },
            }
        }
    }

    pub fn static_read_query(kind: StaticRead) -> Result<[u8; WIRELESS_REPORT_LEN], ProtocolError> {
        let selector = kind.selector();
        if selector > 0x0f {
            return Err(ProtocolError::InvalidPayloadLength(selector));
        }
        let mut report = [0_u8; WIRELESS_REPORT_LEN];
        report[0] = WIRELESS_REPORT_ID;
        report[1] = kind.command();
        report[2] = 0x01;
        report[4] = selector << 4;
        report[19] = additive_checksum(&report[..19]);
        Ok(report)
    }

    pub fn parse_static_read_chunk(
        report: &[u8],
        expected: StaticRead,
    ) -> Result<ReadChunk, ProtocolError> {
        if report.len() != WIRELESS_REPORT_LEN {
            return Err(ProtocolError::WrongLength {
                actual: report.len(),
                expected: WIRELESS_REPORT_LEN,
            });
        }
        if report[0] != WIRELESS_REPORT_ID {
            return Err(ProtocolError::WrongReportId(report[0]));
        }
        if report[1] != expected.response_command() {
            return Err(ProtocolError::WrongCommand(report[1]));
        }
        let checksum = additive_checksum(&report[..19]);
        if report[19] != checksum {
            return Err(ProtocolError::BadChecksum {
                actual: report[19],
                expected: checksum,
            });
        }

        let packet_count = report[2] & 0x7f;
        let packet_index = report[3];
        if packet_count == 0 {
            return Err(ProtocolError::InvalidPacketCount(packet_count));
        }
        if packet_index >= packet_count {
            return Err(ProtocolError::InvalidPacketIndex {
                index: packet_index,
                count: packet_count,
            });
        }
        let payload_length = report[4] & 0x0f;
        if payload_length > 14 {
            return Err(ProtocolError::InvalidPayloadLength(payload_length));
        }

        Ok(ReadChunk {
            packet_count,
            packet_index,
            payload: report[5..5 + usize::from(payload_length)].to_vec(),
        })
    }

    pub fn reassemble_read_chunks(
        chunks: impl IntoIterator<Item = ReadChunk>,
    ) -> Result<Vec<u8>, ProtocolError> {
        let mut expected_count = None;
        let mut indexed = BTreeMap::new();
        for chunk in chunks {
            if let Some(expected) = expected_count
                && expected != chunk.packet_count
            {
                return Err(ProtocolError::InconsistentPacketCount {
                    expected,
                    actual: chunk.packet_count,
                });
            }
            expected_count = Some(chunk.packet_count);
            let index = chunk.packet_index;
            if indexed.insert(index, chunk.payload).is_some() {
                return Err(ProtocolError::DuplicatePacketIndex(index));
            }
        }

        let expected = expected_count.ok_or(ProtocolError::InvalidPacketCount(0))?;
        if indexed.len() != usize::from(expected) {
            return Err(ProtocolError::IncompletePacketSet {
                expected,
                actual: indexed.len(),
            });
        }
        Ok(indexed.into_values().flatten().collect())
    }

    /// Encodes an exact, previously read lighting record using the installed
    /// driver's statically confirmed SetLED segmentation. Product callers must
    /// preserve the record and restrict mutations to independently verified
    /// fields.
    pub fn encode_lighting_record_candidate(
        payload: &[u8],
    ) -> Result<Vec<[u8; WIRELESS_REPORT_LEN]>, ProtocolError> {
        if payload.len() != LIGHTING_RECORD_LEN {
            return Err(ProtocolError::WrongLength {
                actual: payload.len(),
                expected: LIGHTING_RECORD_LEN,
            });
        }

        let packet_count = payload.len().div_ceil(14) as u8;
        let mut reports = Vec::with_capacity(usize::from(packet_count));
        for (packet_index, chunk) in payload.chunks(14).enumerate() {
            let mut report = [0_u8; WIRELESS_REPORT_LEN];
            report[0] = WIRELESS_REPORT_ID;
            report[1] = SET_LIGHTING_COMMAND;
            report[2] = packet_count;
            report[3] = packet_index as u8;
            report[4] = chunk.len() as u8;
            report[5..5 + chunk.len()].copy_from_slice(chunk);
            report[19] = additive_checksum(&report[..19]);
            reports.push(report);
        }
        Ok(reports)
    }

    pub fn encode_matrix_record_candidate(
        layer: u8,
        payload: &[u8],
    ) -> Result<Vec<[u8; WIRELESS_REPORT_LEN]>, ProtocolError> {
        if layer > 1 {
            return Err(ProtocolError::InvalidPayloadLength(layer));
        }
        if payload.len() != MATRIX_RECORD_LEN {
            return Err(ProtocolError::WrongLength {
                actual: payload.len(),
                expected: MATRIX_RECORD_LEN,
            });
        }

        let packet_count = payload.len().div_ceil(14) as u8;
        let mut reports = Vec::with_capacity(usize::from(packet_count));
        for (packet_index, chunk) in payload.chunks(14).enumerate() {
            let mut report = [0_u8; WIRELESS_REPORT_LEN];
            report[0] = WIRELESS_REPORT_ID;
            report[1] = 0x01;
            report[2] = packet_count;
            report[3] = packet_index as u8;
            report[4] = (layer << 4) | chunk.len() as u8;
            report[5..5 + chunk.len()].copy_from_slice(chunk);
            report[19] = additive_checksum(&report[..19]);
            reports.push(report);
        }
        Ok(reports)
    }

    pub fn parse_lighting_record_candidate(
        payload: &[u8],
    ) -> Result<LightingRecordCandidate, ProtocolError> {
        if payload.len() != LIGHTING_RECORD_LEN {
            return Err(ProtocolError::WrongLength {
                actual: payload.len(),
                expected: LIGHTING_RECORD_LEN,
            });
        }
        Ok(LightingRecordCandidate {
            effect_code: payload[LIGHTING_EFFECT_CODE_OFFSET],
            dynamic_state_82: payload[LIGHTING_DYNAMIC_STATE_OFFSET_82],
        })
    }

    pub fn parse_matrix_record_candidate(
        payload: &[u8],
    ) -> Result<Vec<MatrixActionCandidate>, ProtocolError> {
        if payload.len() != MATRIX_RECORD_LEN {
            return Err(ProtocolError::WrongLength {
                actual: payload.len(),
                expected: MATRIX_RECORD_LEN,
            });
        }
        Ok(payload
            .chunks_exact(MATRIX_ACTION_LEN)
            .map(|chunk| MatrixActionCandidate {
                raw: chunk.try_into().expect("fixed-size chunk"),
            })
            .collect())
    }

    /// Validates the acknowledgement fields checked by the installed driver's
    /// common send routine plus the checksum confirmed by a live identity
    /// rewrite. Callers can additionally require an exact report echo.
    pub fn parse_static_write_ack_candidate(
        report: &[u8],
        expected_command: u8,
        expected_packet_index: u8,
    ) -> Result<(), ProtocolError> {
        if report.len() != WIRELESS_REPORT_LEN {
            return Err(ProtocolError::WrongLength {
                actual: report.len(),
                expected: WIRELESS_REPORT_LEN,
            });
        }
        if report[0] == 0xff {
            return Err(ProtocolError::WrongReportId(report[0]));
        }
        if report[2] & 0x80 != 0 {
            return Err(ProtocolError::InvalidPacketCount(report[2]));
        }
        if report[1] != expected_command {
            return Err(ProtocolError::WrongCommand(report[1]));
        }
        if report[3] != expected_packet_index {
            return Err(ProtocolError::InvalidPacketIndex {
                index: report[3],
                count: expected_packet_index.saturating_add(1),
            });
        }
        let checksum = additive_checksum(&report[..19]);
        if report[19] != checksum {
            return Err(ProtocolError::BadChecksum {
                actual: report[19],
                expected: checksum,
            });
        }
        Ok(())
    }

    /// Clean live tri-mode hardware returns a two-byte GetOnBoard record.
    /// The fields remain opaque until differential captures correlate them
    /// with visible device state.
    pub fn parse_onboard_snapshot_candidate(payload: &[u8]) -> Result<[u8; 2], ProtocolError> {
        if payload.len() != 2 {
            return Err(ProtocolError::WrongLength {
                actual: payload.len(),
                expected: 2,
            });
        }
        Ok(payload.try_into().expect("length checked above"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_query_matches_the_observed_wire_contract() {
        let report = model_query();
        assert_eq!(&report[..3], &[0x13, 0x05, 0x01]);
        assert_eq!(report[19], 0x19);
    }

    #[test]
    fn parses_the_connected_f75_response() {
        let report = [
            0x13, 0x05, 0x01, 0x00, 0x0a, 0x03, 0x00, 0x00, 0x00, 0x00, 0xcd, 0x01, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0xf4,
        ];

        assert_eq!(
            parse_model_response(&report),
            Ok(ModelIdentity {
                model: Model::AulaF75,
                variant: DeviceVariant::F75TriMode,
                signature: F75_TRI_MODE_SIGNATURE,
                profile_revision: 0x01,
            })
        );
    }

    #[test]
    fn distinguishes_variants_that_share_the_f75_usb_identity() {
        let mut korean = [
            0x13, 0x05, 0x01, 0x00, 0x0a, 0x03, 0x00, 0x00, 0x00, 0x01, 0x91, 0x01, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        korean[19] = additive_checksum(&korean[..19]);
        let identity = parse_model_response(&korean).unwrap();

        assert_eq!(identity.model, Model::AulaF75);
        assert_eq!(identity.variant, DeviceVariant::F75Korean);
        assert!(!identity.supports_verified_wireless_writes());
    }

    #[test]
    fn builds_a_solid_color_report_with_a_valid_checksum() {
        let report = direct_solid_color(Rgb::new(0x12, 0x34, 0x56));

        assert_eq!(
            &report[..8],
            &[0x13, 0x88, 0x01, 0x00, 0x23, 0x12, 0x34, 0x56]
        );
        assert_eq!(report[19], additive_checksum(&report[..19]));
    }

    #[test]
    fn builds_a_per_key_frame_for_two_independent_keys() {
        let esc = [0_u8];
        let space = [35_u8];
        let reports = direct_per_key(&[
            (Rgb::new(255, 0, 0), esc.as_slice()),
            (Rgb::new(0, 0, 255), space.as_slice()),
        ])
        .expect("valid per-key frame");

        assert_eq!(reports.len(), 1);
        assert_eq!(
            &reports[0][..15],
            &[
                0x13, 0x88, 0x01, 0x00, 0x1a, 255, 0, 0, 1, 0, 0, 0, 255, 1, 35
            ]
        );
        assert_eq!(reports[0][19], additive_checksum(&reports[0][..19]));
    }

    #[test]
    fn static_read_candidates_are_quarantined_but_checksum_valid() {
        let matrix =
            research::static_read_query(research::StaticRead::Matrix { layer: 1 }).unwrap();
        let lighting = research::static_read_query(research::StaticRead::Lighting).unwrap();
        let rgb_table = research::static_read_query(research::StaticRead::LedRgbTable).unwrap();

        assert_eq!(&matrix[..5], &[0x13, 0x41, 0x01, 0x00, 0x10]);
        assert_eq!(&lighting[..5], &[0x13, 0x44, 0x01, 0x00, 0x00]);
        assert_eq!(&rgb_table[..5], &[0x13, 0x49, 0x01, 0x00, 0x00]);
        assert_eq!(matrix[19], additive_checksum(&matrix[..19]));
        assert_eq!(lighting[19], additive_checksum(&lighting[..19]));
    }

    #[test]
    fn static_read_response_chunks_are_length_and_checksum_checked() {
        let mut report = [0_u8; WIRELESS_REPORT_LEN];
        report[0] = 0x13;
        report[1] = 0x44;
        report[2] = 2;
        report[3] = 1;
        report[4] = 0x13;
        report[5..8].copy_from_slice(&[0xaa, 0xbb, 0xcc]);
        report[19] = additive_checksum(&report[..19]);

        assert_eq!(
            research::parse_static_read_chunk(&report, research::StaticRead::Lighting).unwrap(),
            research::ReadChunk {
                packet_count: 2,
                packet_index: 1,
                payload: vec![0xaa, 0xbb, 0xcc],
            }
        );
        assert_eq!(research::StaticRead::Onboard.response_command(), 0x4a);
    }

    #[test]
    fn research_read_chunks_reassemble_in_packet_order() {
        let payload = research::reassemble_read_chunks([
            research::ReadChunk {
                packet_count: 2,
                packet_index: 1,
                payload: vec![0xcc],
            },
            research::ReadChunk {
                packet_count: 2,
                packet_index: 0,
                payload: vec![0xaa, 0xbb],
            },
        ])
        .unwrap();

        assert_eq!(payload, [0xaa, 0xbb, 0xcc]);
        assert!(matches!(
            research::reassemble_read_chunks([research::ReadChunk {
                packet_count: 2,
                packet_index: 0,
                payload: vec![0xaa],
            }]),
            Err(ProtocolError::IncompletePacketSet {
                expected: 2,
                actual: 1
            })
        ));
    }

    #[test]
    fn onboard_snapshot_candidate_requires_the_observed_length() {
        assert_eq!(
            research::parse_onboard_snapshot_candidate(&[0x64, 0x01]),
            Ok([0x64, 0x01])
        );
        assert!(matches!(
            research::parse_onboard_snapshot_candidate(&[0x03]),
            Err(ProtocolError::WrongLength {
                actual: 1,
                expected: 2
            })
        ));
    }

    #[test]
    fn matrix_candidate_requires_126_four_byte_slots() {
        let mut payload = vec![0_u8; research::MATRIX_RECORD_LEN];
        payload[0..4].copy_from_slice(&[0x00, 0x00, 0x00, 0x29]);
        payload[84 * 4..84 * 4 + 4].copy_from_slice(&[0x07, 0x00, 0x00, 0x1d]);

        let slots = research::parse_matrix_record_candidate(&payload).unwrap();
        assert_eq!(slots.len(), research::MATRIX_SLOT_COUNT);
        assert_eq!(slots[0].raw, [0x00, 0x00, 0x00, 0x29]);
        assert_eq!(
            slots[0].kind(),
            research::MatrixActionKindCandidate::Keyboard {
                modifiers: 0,
                usage: 0x29
            }
        );
        assert_eq!(slots[84].raw, [0x07, 0x00, 0x00, 0x1d]);
        assert_eq!(
            slots[84].kind(),
            research::MatrixActionKindCandidate::Opaque {
                family: 0x07,
                data: [0x00, 0x00, 0x1d]
            }
        );
        assert!(matches!(
            research::parse_matrix_record_candidate(&payload[..503]),
            Err(ProtocolError::WrongLength {
                actual: 503,
                expected: research::MATRIX_RECORD_LEN
            })
        ));
    }

    #[test]
    fn matrix_encoder_uses_set_command_layer_selector_and_exact_record_length() {
        let mut payload = vec![0_u8; research::MATRIX_RECORD_LEN];
        payload[24 * 4..24 * 4 + 4].copy_from_slice(&[0x00, 0x04, 0x00, 0x2b]);

        let reports = research::encode_matrix_record_candidate(1, &payload).unwrap();
        assert_eq!(reports.len(), 36);
        assert_eq!(&reports[0][..5], &[0x13, 0x01, 36, 0, 0x1e]);
        assert_eq!(reports[35][4], 0x1e);
        assert_eq!(reports[35][19], additive_checksum(&reports[35][..19]));
        assert!(research::encode_matrix_record_candidate(2, &payload).is_err());
        assert!(research::encode_matrix_record_candidate(1, &payload[..503]).is_err());
    }

    #[test]
    fn clean_hardware_read_fixtures_replay() {
        fn report(hex: &str) -> Vec<u8> {
            hex.as_bytes()
                .chunks_exact(2)
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect()
        }

        let onboard = report("134a0100026401000000000000000000000000c5");
        let onboard_chunk =
            research::parse_static_read_chunk(&onboard, research::StaticRead::Onboard).unwrap();
        let onboard_payload = research::reassemble_read_chunks([onboard_chunk]).unwrap();
        assert_eq!(
            research::parse_onboard_snapshot_candidate(&onboard_payload),
            Ok([0x64, 0x01])
        );

        let lighting_reports = [
            "13440a000e0003030200000404070007200100ae",
            "13440a010e010000000100020100ff0200010077",
            "13440a020e010003010000000000000000000076",
            "13440a030e000000000000000000000000000072",
            "13440a040e81ff09370137063709370937033762",
            "13440a050e0937093709370937002509370117f1",
            "13440a060e09370037093709370937093709372c",
            "13440a070e074707470744074407440744074489",
            "13440a080e07440744040904040404040404043a",
            "13440a09025aa50000000000000000000000006b",
        ];
        let lighting_chunks = lighting_reports.map(|hex| {
            research::parse_static_read_chunk(&report(hex), research::StaticRead::Lighting).unwrap()
        });
        let lighting_payload = research::reassemble_read_chunks(lighting_chunks).unwrap();
        assert_eq!(lighting_payload.len(), 128);
        assert_eq!(
            &lighting_payload[..8],
            &[0x00, 0x03, 0x03, 0x02, 0, 0, 4, 4]
        );
        assert_eq!(&lighting_payload[126..], &[0x5a, 0xa5]);

        let restore = research::encode_lighting_record_candidate(&lighting_payload).unwrap();
        assert_eq!(restore.len(), 10);
        assert_eq!(&restore[0][..5], &[0x13, 0x04, 0x0a, 0x00, 0x0e]);
        assert_eq!(&restore[0][5..19], &lighting_payload[..14]);
        assert_eq!(restore[0][19], 0x6e);
        assert_eq!(
            &restore[9][..7],
            &[0x13, 0x04, 0x0a, 0x09, 0x02, 0x5a, 0xa5]
        );
        assert_eq!(restore[9][19], 0x2b);
        assert!(matches!(
            research::encode_lighting_record_candidate(&lighting_payload[..127]),
            Err(ProtocolError::WrongLength {
                actual: 127,
                expected: research::LIGHTING_RECORD_LEN
            })
        ));

        let dim_packet = report("13440a050e0437093709370937002509370007db");
        let bright_packet = report("13440a050e0437093709370937002509370907e4");
        let dim_chunk =
            research::parse_static_read_chunk(&dim_packet, research::StaticRead::Lighting).unwrap();
        let bright_chunk =
            research::parse_static_read_chunk(&bright_packet, research::StaticRead::Lighting)
                .unwrap();
        assert_eq!(dim_chunk.packet_index, 5);
        assert_eq!(bright_chunk.packet_index, 5);
        assert_eq!(dim_chunk.payload[12], 0x00);
        assert_eq!(bright_chunk.payload[12], 0x09);

        let mut dim_record = lighting_payload.clone();
        dim_record[research::LIGHTING_DYNAMIC_STATE_OFFSET_82] = dim_chunk.payload[12];
        let mut bright_record = lighting_payload;
        bright_record[research::LIGHTING_DYNAMIC_STATE_OFFSET_82] = bright_chunk.payload[12];
        assert_eq!(
            research::parse_lighting_record_candidate(&dim_record)
                .unwrap()
                .dynamic_state_82,
            0x00
        );
        assert_eq!(
            research::parse_lighting_record_candidate(&bright_record)
                .unwrap()
                .dynamic_state_82,
            0x09
        );

        let effect_0f_packet = report("13440a000e000303020000040407000f200100b6");
        let effect_07_packet = report("13440a000e0003030200000404070007200100ae");
        let effect_0a_packet = report("13440a000e000303020000040407000a200100b1");
        let effect_0f_chunk =
            research::parse_static_read_chunk(&effect_0f_packet, research::StaticRead::Lighting)
                .unwrap();
        let effect_07_chunk =
            research::parse_static_read_chunk(&effect_07_packet, research::StaticRead::Lighting)
                .unwrap();
        let effect_0a_chunk =
            research::parse_static_read_chunk(&effect_0a_packet, research::StaticRead::Lighting)
                .unwrap();
        assert_eq!(effect_0f_chunk.payload[10], 0x0f);
        assert_eq!(effect_07_chunk.payload[10], 0x07);
        assert_eq!(effect_0a_chunk.payload[10], 0x0a);

        let mut effect_0f_record = bright_record.clone();
        effect_0f_record[research::LIGHTING_EFFECT_CODE_OFFSET] = 0x0f;
        let mut effect_07_record = bright_record;
        effect_07_record[research::LIGHTING_EFFECT_CODE_OFFSET] = 0x07;
        assert_eq!(
            research::parse_lighting_record_candidate(&effect_0f_record)
                .unwrap()
                .effect_code,
            0x0f
        );
        assert_eq!(
            research::parse_lighting_record_candidate(&effect_07_record)
                .unwrap()
                .effect_code,
            0x07
        );

        let mut ack = [0_u8; WIRELESS_REPORT_LEN];
        ack[0] = WIRELESS_REPORT_ID;
        ack[1] = 0x04;
        ack[3] = 5;
        ack[19] = additive_checksum(&ack[..19]);
        assert_eq!(
            research::parse_static_write_ack_candidate(&ack, 0x04, 5),
            Ok(())
        );
        ack[2] = 0x80;
        ack[19] = additive_checksum(&ack[..19]);
        assert!(matches!(
            research::parse_static_write_ack_candidate(&ack, 0x04, 5),
            Err(ProtocolError::InvalidPacketCount(0x80))
        ));
    }
}
