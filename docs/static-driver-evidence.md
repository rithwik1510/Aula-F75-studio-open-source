# Static AULA driver protocol evidence

Status date: 2026-07-26

This notebook records read-only static analysis of the locally installed AULA
driver. It is provenance for research candidates, not proof that a packet is
safe on every F75 variant.

## Firmware lighting capabilities

The official F75 manual documents 17 firmware-defined lighting effects.
`Fn + \` cycles the lighting effect, `Fn + Tab` changes the effect colour, and
a short knob press also cycles effects while the knob is in gaming mode. These
are verified capability boundaries, not decoded protocol IDs: the app must use
neutral slot labels until captures correlate stable record fields with each
physical effect.

Manual:
`https://www.aulastar.com/uploads/soft/20241113/1-241113162Z3364.pdf`

## Analyzed artifact

- Path: `C:\Program Files (x86)\AULA\F75\OemDrv.exe`
- File version: `1.0.0.0`
- Size: `2,633,728` bytes
- SHA-256:
  `169D827903E9BC29ACF3D10ADEBB35C79D98BD93128A711790BAF3FA8E45E34E`
- PE image base: `0x00400000`
- Machine: `0x014c` (32-bit x86)

The repository does not contain or redistribute the executable, its assets, or
its UI. `tools/analyze_driver.py` only locates diagnostic-string references and
disassembles selected local addresses.

## Common packet routines

`CDev3632::AccessData` has separate send and receive routines at virtual
addresses `0x004862f0` and `0x004865d0`.

The receive routine constructs a 20-byte request with:

```text
byte 0    0x13
byte 1    command
byte 2    0x01
byte 3    0x00
byte 4    selector << 4
byte 5-18 0x00
byte 19   additive checksum over bytes 0-18
```

This independently matches the framing of the already captured `0x05` model
query. The response path checks report length, command identity, checksum,
packet count/index, and copies at most 14 payload bytes from offset 5. Packet
count is held in byte 2, packet index in byte 3, and the payload length is the
low nibble of byte 4.

Live tri-mode hardware evidence confirms that lighting response packets echo
the `0x44` read command. A previously queued `0x0a` packet was initially
misclassified as an onboard read response; later timestamps and a following
ten-packet `0x44` stream disproved that interpretation. Research reads now
drain and record pending packets before sending a new query.

Clean captures on 2026-07-26 established:

- `GetOnBoard` (`0x4a`): 1 packet, 2 payload bytes, `64 01`
  (`f75-onboard-clean-live.jsonl`, session
  `f13f0773-9636-4f10-b509-f4d7e80f5f06`).
- `GetLED` (`0x44`): 10 packets, 128 reassembled payload bytes
  (`f75-lighting-clean-live.jsonl`, session
  `49a3575a-334b-487f-855a-a05a3858da59`).

Both captures replay and reassemble offline with checksum, packet-count, and
packet-index validation. No persistent setting was changed during either read.

## Fn-arrow differential and dynamic state

A physical `Fn + Down` / `Fn + Up` experiment isolated payload offset 82:

| Visible state | Offset 82 | Packet 5 fixture |
| --- | ---: | --- |
| Dimmer after `Fn + Down` | `0x00` | `13440a050e0437093709370937002509370007db` |
| Brighter after `Fn + Up` | `0x09` | `13440a050e0437093709370937002509370907e4` |

The operator confirmed the visible brightness decrease and increase. Repeated
immediate dim reads were identical, and the immediate bright read returned to
`0x09`. However, the later identity-rewrite capture found offset 82 at `0x02`
without another keypress while the keyboard remained visibly bright. Offset 82
therefore contains dynamic effect state that reacts to the shortcut; it is not
a safe persistent brightness field. The code names it
`LIGHTING_DYNAMIC_STATE_OFFSET_82`, and no brightness mutation command is
exposed. The compact `GetOnBoard` payload stayed `64 01` throughout and is also
not the brightness record.

## Stability baseline

Capture `f75-lighting-stability-baseline-live.jsonl`, session
`f994a3d8-9d7e-4c65-bac8-a850d075ee61`, read the current 128-byte record 12
times at 500 ms intervals. All 128 offsets remained stable. The record is
therefore not a stream of continuously animated frames. Offset 82's earlier
drift reflects a discrete internal state transition that was not yet identified,
so it remains excluded from writable configuration.

## Built-in effect differential

After a physical `Fn + \` step, both the before and after records were stable
across 12 samples. Exactly one of 128 bytes changed:

```text
offset 10: 0x0f -> 0x07
```

The corresponding packet-zero fixtures are:

```text
13 44 0a 00 0e 00 03 03 02 00 00 04 04 07 00 0f 20 01 00 b6
13 44 0a 00 0e 00 03 03 02 00 00 04 04 07 00 07 20 01 00 ae
```

A second physical `Fn + \` step again changed only offset 10, from `0x07` to
`0x0a`; all 128 offsets then remained stable over another 12-sample series.
`LIGHTING_EFFECT_CODE_OFFSET` therefore names offset 10 as the raw firmware
effect code. Human-readable names remain unknown.

On 2026-07-26, capture `f75-effect-reversible-smoke-live.jsonl`, session
`a4449794-9625-4f3c-8d83-3223d7c6b597`, performed the first guarded one-field
mutation. It read and saved the current `0x0a` record, changed only offset 10
to the previously observed `0x07`, validated all ten exact acknowledgement
echoes, and obtained an exact 128-byte readback. After a three-second hold it
rewrote the complete saved `0x0a` record and obtained another exact readback.
No emergency restore path was needed.

The eight-second repeat capture
`f75-effect-reversible-smoke-repeat-live.jsonl`, session
`2d26ae82-33db-471b-b719-5b700e579e3b`, produced the same exact switch and
restore readbacks. The operator visibly identified `0x07` as a key-reactive
wave effect and confirmed that `0x0a` was restored afterward. This completes
the first end-to-end persistent one-field write gate.

The production device service now uses this narrow verified path. It reads and
saves the complete current record, accepts only the three observed codes
`0x07`, `0x0a`, and `0x0f`, changes only offset 10, requires an exact echo for
all ten write packets, and requires an exact full-record readback. Any failure
after the write begins triggers a best-effort rewrite and readback of the saved
record. The UI calls `0x07` “Key-reactive wave”; the other two remain neutral
code labels until their visuals are operator-confirmed.

## CDev3632 method map

The CDev3632 virtual table begins at `0x0060dd6c`. Diagnostic labels and wrapper
disassembly establish these command pairs:

| Method | Wrapper VA | Command | Evidence |
| --- | ---: | ---: | --- |
| SetMatrix | `0x00486830` | `0x01` | label plus send-routine call |
| GetMatrix | `0x00486870` | `0x41` | label plus receive-routine call |
| SetMacro | `0x00486940` | internal segmented path | label and helper call |
| GetMacro | `0x00486980` | `0x43` | receive-routine call |
| SetLED | `0x004869a0` | `0x04` | label plus send-routine call |
| GetLED | `0x004869f0` | `0x44` | label plus receive-routine call |
| SetOnBoard | `0x00486a20` | `0x0a` | label plus send-routine call |
| GetOnBoard | `0x00486a70` | `0x4a` | label plus receive-routine call |
| SetGame | `0x00486ad0` | `0x02` | send-routine call |
| GetGame | `0x00486b10` | `0x42` | receive-routine call |
| SetLedRgbTab | `0x00486b30` | `0x09` | label plus send-routine call |
| GetLedRgbTab | `0x00486b70` | `0x49` | receive-routine call |
| ResetDevice | `0x00486bd0` | `0x06` | label plus send-routine call |

`SetLED` calls the common send routine with command `0x04`, selector `0`, and
the caller-supplied buffer and length. The common routine divides the payload
into 14-byte chunks, writes packet count and zero-based index to bytes 2 and 3,
stores `(selector << 4) | chunk_length` in byte 4, and computes the additive
checksum. It waits up to 500 ms for each acknowledgement and has a bounded
retry path. `encode_lighting_record_candidate` reproduces only this exact
segmentation for the observed 128-byte record. The production service uses it
only for the verified effect-code read–modify–write path described above.

The acknowledgement reader accepts a 20-byte packet only when byte 0 is not
the driver's `0xff` error sentinel, byte 2 has no `0x80` error bit, byte 1
matches the sent command, and byte 3 matches the sent packet index. A live
identity rewrite additionally established that every acknowledgement is an
exact echo of the sent report, including payload and valid additive checksum.
The quarantined validator now requires the checksum, and the probe requires
full report equality.

On 2026-07-26, capture `f75-lighting-identity-rewrite-live.jsonl` session
`7c82ae2b-18be-4184-9145-1db8f03830d4` completed a guarded identity rewrite:
the current 128-byte record was read, encoded as ten `0x04` reports, all ten
exact echoes were validated, and a fresh `0x44` readback matched all 128 bytes.
The keyboard configuration was not changed.

`GetMatrix` passes the layer as the selector. Clean live reads on 2026-07-26
returned 36 packets and 504 bytes for both selectors:

- default layer: `f75-matrix-default-live.jsonl`, session
  `c1bd91fb-1c09-44f0-a5b2-abae8c507f83`
- Fn layer: `f75-matrix-fn-live.jsonl`, session
  `cce37e60-3ee1-4e25-84c1-23ead3fc0214`

Both records divide exactly into 126 four-byte slots. The first 90 positions
correlate with the verified six-row, column-major F75 matrix: slot 0 is Escape
(`00 00 00 29`), slot 6 is the physical gap, slot 7 is `1`
(`00 00 00 1e`), and slot 12 is F1 (`00 00 00 3a`). Slots 90–125 are zero in
both captures. The Fn record is sparse and contains ordinary HID-looking
records plus several opaque special-action families.

The safely decoded four-byte action families are:

- `00 <modifier> 00 <usage>`: USB Keyboard/Keypad output. This covers normal
  keys and combinations such as Fn+F3 `00 04 00 2b` (Left Alt + Tab).
- `02 00 <high> <low>`: big-endian USB Consumer Control usage. Captured F7–F12
  values match previous track (`00b6`), play/pause (`00cd`), next track
  (`00b5`), mute (`00e2`), volume down (`00ea`), and volume up (`00e9`).
- all other leading family bytes remain opaque. In particular, `07`, `08`,
  and the Fn key's `0d` family are not generalized into editable actions.

Matrix slot 84, which the independently derived geometry assigns to the knob,
contains default action `07 00 00 1d` and a zero Fn action. This establishes a
knob-associated matrix record but does not yet prove whether it represents
press, rotation, or mode switching; no wheel control is exposed in the
product.

The probe contains a guarded Fn+F3 reversible smoke. It requires
three explicit acknowledgements and an evidence capture, verifies the saved Fn
record contains `00 04 00 2b` at slot 24, replaces only that slot with the
letter A (`00 00 00 04`), requires 36 exact acknowledgement echoes and an exact
504-byte readback, holds for 30 seconds, then rewrites and re-reads the complete
saved record. Any intermediate failure attempts the full-record restore.

The first live run used capture `f75-fn-f3-reversible-smoke-live.jsonl`,
session `78387c8b-461d-47c3-91dc-181be4cb8bcd`. The temporary 504-byte record
was written with exact acknowledgements and read back exactly. The first
post-restore query received 35 of 36 packets, so the probe conservatively sent
the emergency full-record restore. A separate fresh capture,
`f75-matrix-fn-post-restore-live.jsonl`, session
`2594369f-4382-4126-bddb-c881c4257326`, returned all 504 bytes; an offline
byte-for-byte comparison against the original Fn capture was exact with zero
differences. The probe now retries a complete matrix query up to three times
so a transient incomplete response is not misreported as a restore failure.
Operator confirmation of the temporary `A` behavior was still pending after
that first run.

A third run used `f75-fn-f3-reversible-smoke-third-live.jsonl`, session
`bab90651-69ea-4e42-a375-5e5bbea3b93e`. The temporary write and readback were
exact, the operator confirmed Fn+F3 emitted `A`, and the complete original Fn
record restored with an exact 504-byte readback. This verifies command `0x01`
with selector 1 for a one-slot standard Keyboard/Keypad action change.

The driver sync path requests up to `0x190` bytes from `GetLED`. Static
analysis suggested that `GetOnBoard` requests one byte, while a clean live
tri-mode capture returned the two-byte payload `64 01`. Live evidence governs
the quarantined parser; field semantics remain unknown.

The wrapper disassembly also confirms that `SetOnBoard` uses command `0x0a`,
while `GetOnBoard` uses `0x4a`. The clean live two-byte record may combine
multiple settings, so the quarantined parser exposes only an opaque
`onboard_snapshot_candidate` and refuses lengths other than the observed two
bytes. The production app does not consume it.

`SetMacro` does not use the ordinary wrapper directly. Its helper at
`0x004868a0` splits the caller-supplied buffer into `0x200`-byte segments,
sends command `0x03` with the zero-based segment index as selector, and pauses
100 ms between successful segments. `GetMacro` uses command `0x43` and a
caller-supplied destination length.

A privacy-redacted live read on 2026-07-26 returned 512 bytes across 37 response
packets. The successful session is `27aac126-1697-4669-90c8-d287969aa557` in
`f75-macro-capacity-redacted-live.jsonl`. All 37 macro response records have
empty `bytesHex` fields and explicit redaction markers; a local audit found
zero non-empty macro response payloads in the capture. This confirms storage
size without exposing stored input. Event encoding, macro count, delay and
repeat limits, and safe cancellation remain unknown; no macro write encoder is
implemented.

## Quarantine rule

The statically derived read candidates live only under
`f75_protocol::research`. They are not reachable from the Tauri production
command layer. The probe requires:

```text
--research-read <target> --acknowledge-static-read-candidate
```

The `macro` target additionally requires:

```text
--acknowledge-macro-may-contain-personal-input
```

because onboard macro storage may contain sensitive user-entered sequences.
The probe never prints those payload bytes and now redacts every macro response
and drained pending packet from JSONL captures as well; captures retain only
packet validation and count metadata.

The same quarantine exposes the statically confirmed `game` (`0x42`) and
`rgb-table` (`0x49`) reads. Their names are provenance labels from wrapper
methods, not decoded product capabilities.

Every research read first re-runs the fully verified six-byte F75 tri-mode
identity gate. It records the exact request, every response packet, UTC timing,
and transport context when `--capture` is supplied. It does not interpret or
write back the returned payload.

No candidate moves into the product service until an unedited capture confirms
the request/response framing and a golden fixture passes through the parser.
