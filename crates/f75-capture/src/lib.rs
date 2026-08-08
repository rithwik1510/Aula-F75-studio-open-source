use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

pub const CAPTURE_SCHEMA_VERSION: u32 = 1;
const MAX_OPERATION_CHARS: usize = 80;
const MAX_RESULT_CHARS: usize = 240;
const MAX_RECORD_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureDirection {
    Request,
    Response,
    Event,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureContext {
    pub transport: String,
    pub endpoint: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRecord {
    pub schema_version: u32,
    pub timestamp_utc: String,
    pub session_id: String,
    pub sequence: u64,
    pub transport: String,
    pub endpoint: String,
    pub direction: CaptureDirection,
    pub operation: String,
    pub bytes_hex: String,
    pub result: String,
    pub elapsed_ms: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Exchange {
    pub request: CaptureRecord,
    pub response: CaptureRecord,
}

#[derive(Debug)]
pub enum CaptureError {
    Io(String),
    Invalid(String),
    Corrupt { line: usize, error: String },
}

impl fmt::Display for CaptureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "capture I/O failed: {error}"),
            Self::Invalid(error) => write!(formatter, "invalid capture record: {error}"),
            Self::Corrupt { line, error } => {
                write!(formatter, "capture line {line} is corrupt: {error}")
            }
        }
    }
}

impl std::error::Error for CaptureError {}

pub struct CaptureWriter {
    file: File,
    path: PathBuf,
    context: CaptureContext,
    session_id: String,
    next_sequence: u64,
}

impl CaptureWriter {
    pub fn open(path: impl Into<PathBuf>, context: CaptureContext) -> Result<Self, CaptureError> {
        validate_text("transport", &context.transport, MAX_OPERATION_CHARS)?;
        validate_text("endpoint", &context.endpoint, MAX_RESULT_CHARS)?;
        let path = path.into();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|error| CaptureError::Io(error.to_string()))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|error| CaptureError::Io(error.to_string()))?;

        Ok(Self {
            file,
            path,
            context,
            session_id: Uuid::new_v4().to_string(),
            next_sequence: 0,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn record(
        &mut self,
        direction: CaptureDirection,
        operation: impl Into<String>,
        bytes: &[u8],
        result: impl Into<String>,
        elapsed: Option<Duration>,
    ) -> Result<CaptureRecord, CaptureError> {
        let record = CaptureRecord {
            schema_version: CAPTURE_SCHEMA_VERSION,
            timestamp_utc: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            session_id: self.session_id.clone(),
            sequence: self.next_sequence,
            transport: self.context.transport.clone(),
            endpoint: self.context.endpoint.clone(),
            direction,
            operation: operation.into(),
            bytes_hex: encode_hex(bytes),
            result: result.into(),
            elapsed_ms: elapsed
                .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)),
        };
        validate_record(&record)?;

        serde_json::to_writer(&mut self.file, &record)
            .map_err(|error| CaptureError::Io(error.to_string()))?;
        self.file
            .write_all(b"\n")
            .and_then(|_| self.file.flush())
            .map_err(|error| CaptureError::Io(error.to_string()))?;
        self.next_sequence += 1;
        Ok(record)
    }
}

pub struct ReplayCapture {
    records: Vec<CaptureRecord>,
}

impl ReplayCapture {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, CaptureError> {
        let file = File::open(path).map_err(|error| CaptureError::Io(error.to_string()))?;
        let mut records = Vec::new();
        for (index, line) in BufReader::new(file).lines().enumerate() {
            let line_number = index + 1;
            let line = line.map_err(|error| CaptureError::Corrupt {
                line: line_number,
                error: error.to_string(),
            })?;
            if line.trim().is_empty() {
                continue;
            }
            let record: CaptureRecord =
                serde_json::from_str(&line).map_err(|error| CaptureError::Corrupt {
                    line: line_number,
                    error: error.to_string(),
                })?;
            validate_record(&record).map_err(|error| CaptureError::Corrupt {
                line: line_number,
                error: error.to_string(),
            })?;
            records.push(record);
        }
        Ok(Self { records })
    }

    pub fn records(&self) -> &[CaptureRecord] {
        &self.records
    }

    pub fn exchanges(&self) -> Vec<Exchange> {
        let mut exchanges = Vec::new();
        let mut pending: Option<&CaptureRecord> = None;
        for record in &self.records {
            match record.direction {
                CaptureDirection::Request => pending = Some(record),
                CaptureDirection::Response => {
                    if let Some(request) = pending.take()
                        && request.session_id == record.session_id
                        && request.operation == record.operation
                    {
                        exchanges.push(Exchange {
                            request: request.clone(),
                            response: record.clone(),
                        });
                    }
                }
                CaptureDirection::Event => {}
            }
        }
        exchanges
    }
}

pub fn decode_hex(hex: &str) -> Result<Vec<u8>, CaptureError> {
    if !hex.len().is_multiple_of(2) {
        return Err(CaptureError::Invalid(
            "bytesHex must contain complete byte pairs".to_owned(),
        ));
    }
    (0..hex.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&hex[index..index + 2], 16)
                .map_err(|_| CaptureError::Invalid("bytesHex contains non-hex text".to_owned()))
        })
        .collect()
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn validate_record(record: &CaptureRecord) -> Result<(), CaptureError> {
    if record.schema_version != CAPTURE_SCHEMA_VERSION {
        return Err(CaptureError::Invalid(format!(
            "unsupported schema version {}",
            record.schema_version
        )));
    }
    DateTime::parse_from_rfc3339(&record.timestamp_utc)
        .map_err(|error| CaptureError::Invalid(format!("timestampUtc: {error}")))?;
    Uuid::parse_str(&record.session_id)
        .map_err(|error| CaptureError::Invalid(format!("sessionId: {error}")))?;
    validate_text("transport", &record.transport, MAX_OPERATION_CHARS)?;
    validate_text("endpoint", &record.endpoint, MAX_RESULT_CHARS)?;
    validate_text("operation", &record.operation, MAX_OPERATION_CHARS)?;
    validate_text("result", &record.result, MAX_RESULT_CHARS)?;
    let bytes = decode_hex(&record.bytes_hex)?;
    if bytes.len() > MAX_RECORD_BYTES {
        return Err(CaptureError::Invalid(format!(
            "record exceeds {MAX_RECORD_BYTES} bytes"
        )));
    }
    Ok(())
}

fn validate_text(field: &str, value: &str, max_chars: usize) -> Result<(), CaptureError> {
    let length = value.chars().count();
    if value.trim().is_empty() {
        return Err(CaptureError::Invalid(format!("{field} cannot be empty")));
    }
    if length > max_chars {
        return Err(CaptureError::Invalid(format!(
            "{field} cannot exceed {max_chars} characters"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn context() -> CaptureContext {
        CaptureContext {
            transport: "2.4 GHz".to_owned(),
            endpoint: "3554:fa09 ff02:0002".to_owned(),
        }
    }

    #[test]
    fn append_and_replay_preserve_exact_bytes() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("capture.jsonl");
        let mut writer = CaptureWriter::open(&path, context()).unwrap();
        writer
            .record(
                CaptureDirection::Request,
                "model-query",
                &[0x13, 0x05, 0x01, 0x19],
                "written",
                Some(Duration::from_millis(2)),
            )
            .unwrap();
        writer
            .record(
                CaptureDirection::Response,
                "model-query",
                &[0x13, 0x05, 0xcd, 0xf4],
                "read",
                Some(Duration::from_millis(8)),
            )
            .unwrap();
        drop(writer);

        let replay = ReplayCapture::load(&path).unwrap();
        assert_eq!(replay.records().len(), 2);
        assert_eq!(
            decode_hex(&replay.records()[0].bytes_hex).unwrap(),
            [0x13, 0x05, 0x01, 0x19]
        );
        assert_eq!(replay.exchanges().len(), 1);
    }

    #[test]
    fn appends_a_new_session_without_overwriting_prior_records() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("capture.jsonl");
        let first_session = {
            let mut writer = CaptureWriter::open(&path, context()).unwrap();
            let session = writer.session_id().to_owned();
            writer
                .record(CaptureDirection::Event, "inventory", &[], "first", None)
                .unwrap();
            session
        };
        let second_session = {
            let mut writer = CaptureWriter::open(&path, context()).unwrap();
            let session = writer.session_id().to_owned();
            writer
                .record(CaptureDirection::Event, "inventory", &[], "second", None)
                .unwrap();
            session
        };

        let replay = ReplayCapture::load(&path).unwrap();
        assert_eq!(replay.records().len(), 2);
        assert_ne!(first_session, second_session);
    }

    #[test]
    fn corrupt_line_reports_its_exact_location() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("capture.jsonl");
        fs::write(&path, "{\"not\":\"a record\"}\n").unwrap();

        assert!(matches!(
            ReplayCapture::load(&path),
            Err(CaptureError::Corrupt { line: 1, .. })
        ));
    }
}
