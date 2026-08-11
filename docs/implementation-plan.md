# F75 Studio implementation plan

Status date: 2026-07-26

This is the execution ledger for the product plan. A feature is only **Done**
when its real interface works, its failure states are honest, and the nearest
automated checks pass. Hardware-dependent behavior additionally requires a
recorded operator smoke test.

## Status vocabulary

- **Done** — implemented and proportionally verified.
- **Building** — the current vertical slice.
- **Research gate** — packet evidence or operator observation is required before
  a safe implementation can exist.
- **Pending** — understood work that has not started.

No production control may pretend to work while its protocol is unknown.
Research-gated controls remain absent, not decorative or silently disabled.

## Definition of product completion

F75 Studio is complete when:

1. The supported F75 variant is identified safely over 2.4 GHz and wired USB.
2. Connection, sleep, endpoint contention, suspend, resume, and replug recover
   without restarting the app.
3. Solid, animated, and per-key live lighting work within a measured link and
   power budget.
4. Lighting can be stored onboard and restored from a previously read record.
5. Default and Fn-layer key mappings plus verified wheel actions can be read,
   changed, and reverted.
6. Macros are editable within measured device limits.
7. Local profiles combine all supported settings in an open import/export
   format.
8. Every visible control works, accessibility is complete, diagnostics are
   actionable, and a Windows installer is produced.
9. Firmware, bootloader, flash operations, cloud accounts, telemetry, and
   Bluetooth configuration remain out of scope.

## Slice 0 — verified foundation

Status: **Done for 2.4 GHz; research-gated for wired transport**

Delivered:

- Tauri 2 + React desktop shell
- `f75-protocol` packet codec with checksum fixtures
- `f75-device` model-gated HID lifecycle module
- Verified wireless endpoint session that cannot be constructed for Korean,
  wired-only, or unknown signatures
- `3554:fa09`, usage page `ff02`, usage `0002` discovery
- Signature query and `0xcd` model validation
- Connected, Asleep, Disconnected, and Unavailable presentation
- Exact 81-control canvas geometry
- Solid direct lighting and onboard-pattern restoration
- Breathe and coalesced Wave scheduler
- Original application identity and Windows executable

Open foundation gates:

- Distinguish Off-channel from Asleep
- Identify wired framing and all known signatures
- [x] Read the current onboard lighting record
- [x] Capture/replay file format
- Incremental-versus-absolute frame result
- Sustainable report rate and battery cost

## Slice 1 — per-key lighting studio

Status: **Done in code** — implementation and automated/UI verification complete;
operator hardware smoke intentionally deferred.

- Canvas hit testing for keys and wheel
- Click and drag painting
- Selection tools: all, clear, row, arrows, WASD, number row
- Color groups with one complete 81-control frame
- Honest report-count estimate before Apply
- Static custom-scene preview
- Apply and live-session revert
- Keyboard-accessible key selection

Exit condition: a user can paint a full board, apply it through the verified
direct-per-key command, and stop back to the onboard pattern.

## Slice 2 — local lighting profiles

Status: **Done in code** — operator restart/import/export smoke intentionally
deferred.

- [x] Versioned local profile schema
- [x] Create, rename, duplicate, delete, and reorder
- [x] Store Solid, Breathe, Wave, and per-key scenes
- [x] Store the supported battery-guard policy in schema v2
- [x] Migrate schema v1 without inventing missing settings
- [x] Atomic persistence and last-known-good recovery
- [x] Open JSON import/export with validation
- [x] Recent-profile ordering and unsaved-change handling

Exit condition: all live-lighting work survives an app restart without an
account or network connection.

## Slice 3 — lifecycle and power policy

Status: **Done in code** — receiver wake/replug and Windows suspend/exit smoke
remain deferred; Windows session lock and Off-channel discrimination still
require implementation or evidence.

- [x] Background device monitor with debounced state transitions
- [x] Receiver replug and keyboard wake recovery
- [x] Single-instance protection
- [x] Vendor-app endpoint-contention classification
- [x] Queue one desired change while Asleep
- [x] Persisted idle live-session auto-stop policy
- [x] Stop on Windows suspend and app exit
- [x] Stop on Windows session lock (best-effort secure-desktop detection)
- [x] Never auto-restore after suspend or transport failure
- [x] Visible streaming and battery-cost warning

## Slice 4 — evidence and performance infrastructure

Status: **Building** — capture/replay foundation is done; hardware rate and
battery measurements remain research gates.

- [x] Append-only UTC capture records with exact request/response bytes
- [x] Redaction-free but firmware-safe contribution format
- [x] Replay adapter for codec and state-machine regression tests
- [x] Offline validation and ordered reassembly of captured research reads
- Incremental-versus-absolute experiment
- [x] Bounded, model-gated sustainable reports-per-second benchmark command
- [x] Adaptive `max_fps` from actual reports per rendered frame
- Hardware benchmark result and replacement of the provisional 80 reports/s ceiling
- One-hour live-versus-onboard battery measurement

## Slice 5 — onboard lighting

Status: **Building** — effect-code read/write is verified; the remaining
firmware fields and effect catalog are still research gates.

- [x] Evidence-backed two-byte opaque onboard snapshot parser
- [x] Non-destructive current-record read
- [x] Golden read fixture and parser
- [x] Physical brightness differential; offset 82 disproved as persistent state
- [x] Reversible effect-code change with recorded restore and exact readback
- [x] Product device-service read–modify–write with three-code allowlist,
  ten exact acknowledgement echoes, exact readback, and automatic saved-record
  restore on failure
- [x] Honest onboard-preset UI for `0x07`, `0x0a`, and `0x0f`; only `0x07` is
  human-named as the operator-verified key-reactive wave
- Decode effect, brightness, speed, direction, color, and random flags
- Read and write custom per-key onboard storage
- Sleep/debounce only after readback exists

Exit condition: a custom pattern survives app closure and every Apply has a
known Revert record.

## Slice 6 — key and wheel mapping

Status: **Research / decoding gate**

- [x] Read full default and Fn-layer matrix: 504 bytes each, 126 four-byte
  slots, first 90 correlated with the six-row column-major physical matrix
- [x] Locate knob-associated slot 84 (`07 00 00 1d` on the default layer);
  press/rotation semantics remain unproven
- [x] Decode ordinary Keyboard/Keypad and Consumer Control action families
- [x] Implement a probe-only, model-gated Fn+F3 reversible smoke with exact
  acknowledgements, full-record readback, and automatic restore
- [x] Run the reversible Fn+F3 write and verify the final restored layer matches
  the original across all 504 bytes
- [x] Operator-confirm the temporary Fn+F3 action emitted `A`
- [x] Decode one reversible mapping and restore it
- [x] Productize guarded Fn-layer Keyboard/Keypad and Consumer Control editing
  with a persistent 504-byte pre-change backup and exact restore
- [x] Protect the Fn key, knob, matrix gaps, and opaque firmware actions in both
  the device service and UI
- Key, shortcut, multimedia, system, macro, and disabled actions
- Wheel counter-clockwise, clockwise, and press if independently stored
- Conflict and unreachable-key validation
- Apply and Revert from a known read record

## Slice 7 — macros and unified profiles

Status: **Research gate**

- [x] Statically identify 512-byte segmented macro transfer mechanism
- [x] Confirm live macro storage read size: 512 bytes across 37 response
  packets, with payload bytes redacted from console and capture evidence
- Measure macro count, event count, delay, and repeat limits
- Human-readable key-down/key-up/delay timeline
- Record and manual editing
- Repeat count, while-held, and cancellation modes
- Rate and infinite-repeat safety checks
- Combine lighting, mappings, wheel, macro, and power settings in profiles

## Slice 8 — wired transport

Status: **Deferred after v0.1** — the initial product is intentionally scoped
to the verified 2.4 GHz receiver workflow.

- [x] Read-only endpoint inventory tool for `258a:010c` and `1a2c:9407`
- [x] Signature discrimination for tri-mode and wired-only variants in the codec
- Local wired endpoint capture and safe signature-query framing
- Determine report ID, length, checksum, and query framing
- Add a wired adapter only after it is proven distinct from wireless
- Run the same read/write/restore suite through the cable

## Slice 9 — release hardening

Status: **Building** — diagnostics, original branding, accessibility dialog
behavior, release documentation, and installer configuration are implemented;
installed-build and hardware operator checks remain deferred.

- [x] Guided first connection and vendor-app contention help
- [x] Profile-dialog focus containment and restoration
- [x] Visible focus states and screen-reader status/error announcements
- Full accessibility audit across the installed WebView
- Crash-safe live-session cleanup
- [x] Privacy-safe protocol diagnostics bundle with UTC timestamp
- [x] Windows NSIS current-user installer configuration
- Installer install, upgrade, and uninstall operator test
- [x] Contributor capture documentation and hardware support matrix
- [x] Local cold-connect, device-query, and Apply latency diagnostics
- [x] Local process CPU-time, working-set, and peak-memory diagnostics
- Vendor-baseline comparison
- [x] License, contribution guide, security policy, and changelog
- [x] Production WebView CSP and minimal dialog-only capability allow-list
- [x] Windows CI and explicit installed/hardware release checklist
- First tagged release

## Execution rule

Slices run in order unless a later slice is independent and does not hide a
research gate. New packet writes are never implemented from labels or guessed
IDs: read evidence and a restore path come first.
