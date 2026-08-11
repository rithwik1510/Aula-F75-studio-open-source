# F75 Studio capture and replay format

The research tools write protocol evidence as append-only JSON Lines. Each line
is one independently valid record, so a power loss cannot invalidate earlier
observations and captures remain easy to diff or process without proprietary
software.

## Safety boundary

`--capture` records only operations the probe was already asked to perform. It
does not enable a write mode, discover hidden commands, or replay packets to
hardware. `--replay-capture` is fully offline: it validates the file and feeds
known responses back through the codec without opening HID endpoints.

The default probe remains read-only enumeration. The non-persistent request
captured by `--detect-model` is the already allow-listed identity query. RGB
smoke flags remain explicit operator actions and model-gate every lighting
write. The report-rate benchmark additionally requires its acknowledgement
flag and sends only the verified live solid command for a bounded ten seconds.

Static-analysis read candidates require
`--acknowledge-static-read-candidate`. Macro storage has a second acknowledgement
because it may contain personal input; its reassembled payload is hidden from
console output. Macro response and pending-packet bytes are also replaced with
empty `bytesHex` values in captures; only validation and packet-count metadata
is recorded.

## Record schema

Schema version 1 contains:

- `schemaVersion`: integer `1`
- `timestampUtc`: RFC 3339 UTC timestamp with milliseconds
- `sessionId`: UUID generated for each probe run
- `sequence`: monotonically increasing record number within that session
- `transport`: human-readable transport identity
- `endpoint`: exact VID:PID and HID usage identity
- `direction`: `request`, `response`, or `event`
- `operation`: stable semantic operation name
- `bytesHex`: complete raw bytes as lowercase hexadecimal, or an empty string
  for events without a packet
- `result`: success, timeout, short-write, or exact failure context
- `elapsedMs`: operation latency when measurable

No normalization, truncation, or checksum repair is performed. The sole
redaction rule is mandatory for macro reads because their payload may contain
personal input. Other operations preserve exact HID protocol bytes.

## Commands

Create or append to a capture while running the safe identity query:

```powershell
cargo run -p f75-hid-probe -- --detect-model --capture evidence\f75-model.jsonl
```

Validate and replay that capture entirely offline:

```powershell
cargo run -p f75-hid-probe -- --replay-capture evidence\f75-model.jsonl
```

Capture the bounded report-rate benchmark:

```powershell
cargo run -p f75-hid-probe -- --report-rate-benchmark --acknowledge-live-rate-benchmark --capture evidence\f75-rate.jsonl
```

Capture only the report topology of known wired candidates:

```powershell
cargo run -p f75-hid-probe -- --wired-inventory --capture evidence\f75-wired-inventory.jsonl
```

The replay reports record/exchange counts and re-parses captured model responses
with the same `f75-protocol` codec used by the app.

## Contribution checklist

When sharing evidence, include:

1. The unedited `.jsonl` file.
2. Keyboard label/model and connection mode.
3. Whether the official AULA application was open.
4. The exact operator action and visible keyboard result.
5. A UTC note for any wake, replug, cable change, or restore action not visible
   in the HID stream.

Never submit firmware images, bootloader operations, personal keystrokes, or
captures from unrelated HID devices.
