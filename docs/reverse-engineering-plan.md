# AULA F75 reverse-engineering plan

## Objective

Build a small, reliable, open-source desktop controller for the AULA F75. The
first milestone is proving safe communication with the keyboard through its
2.4 GHz receiver. UI work starts only after the hardware boundary is stable.

The official application is treated as a black box and a source of observable
wire behavior. Its UI, assets, implementation, and interaction model are not a
design reference for the new application.

## Evidence collected on 2026-07-25

- The keyboard is currently connected through a receiver reported by Windows as:
  - USB VID/PID: `3554:fa09`
  - USB revision: `0x3001`
  - Bus description: `2.4G Wireless Receiver`
  - Two USB HID interfaces and several HID collections
- Ordinary typing works through the receiver.
- The installed `AULA F75` application can initially show
  `Please connect your device` while the receiver is attached, then recognize
  the keyboard after typing or pressing a key.
- The installed application is:
  - `C:\Program Files (x86)\AULA\F75\OemDrv.exe`
  - file version `1.0.0.0`
  - dated 2024-05-17
- Its plain-text device tables declare:
  - standard wired VID/PID `258a:010c`
  - wireless VID/PID `3554:fa09`
  - three variants, each with a six-byte expected device signature: `3,0,0,0,0,cd`
    for the primary tri-mode F75, `3,0,0,0,1,91` for the Korean layout, and
    `3,0,0,0,0,e1` for a wired-only F75 that declares no wireless IDs
  - configuration matrix length `128`
  - CRC enabled
  - 18 populated onboard lighting-mode records
  - per-key pixel rectangles for all 81 controls, plus the default and Fn-layer
    assignment for every key
- The tables also ship hand-authored spatial groupings as plain text: columnar
  bands for horizontal sweep effects, and column-plus-level bands for an audio
  bar display. These are independent confirmation of the physical key ordering
  and of a workable audio-bar structure, though the shipped geometry artifact
  should be derived from the keyboard rather than copied from the installation.
- Binary imports confirm use of the Windows HID APIs, including:
  - `HidD_GetAttributes`
  - `HidD_GetPreparsedData`
  - `HidP_GetCaps`
  - `HidD_GetFeature`
  - `HidD_SetFeature`

## Current interpretation

The receiver ID is not merely a generic typing path accidentally unsupported by
the vendor app: the app explicitly declares it as the F75 wireless transport.
Recognition after a keypress suggests the keyboard or receiver-side
configuration channel sleeps independently from the USB receiver. Detection may
therefore require a wake event followed by a short feature-report handshake that
reads firmware/model state and expects the `0xcd` discriminator.

The standalone probe has now completed that handshake through the receiver. It
received model ID `0xcd` with a valid checksum, so dongle communication and F75
identification are verified independently of the vendor application.

Bytes 5 through 10 of that response match the primary table's declared signature
exactly, which confirms the vendor's `Psd` key is the expected response
signature rather than an opaque constant. It also exposes a trap for wired
support: the tri-mode F75 and the wired-only F75 are different hardware sharing
the wired USB ID `258a:010c`, and only the signature query distinguishes them.
Wired discovery must therefore enumerate first and identify second, and the
protocol crate must recognise `0xe1` and `0x91` rather than rejecting them as
unknown.

The receiver exposes multiple HID collections. One or more vendor-defined
collections should carry configuration feature reports while the standard
keyboard collection carries keystrokes.

## Investigation phases

### Phase 0 — inventory

1. Enumerate every HID collection for `3554:fa09`.
2. Record path, interface number, usage page, usage, report sizes, and strings.
3. Repeat for wired mode and compare the collection topology.
4. Identify the vendor-defined collection likely used for feature reports.

Exit condition: a stable endpoint fingerprint for both transports.

Wireless status: complete. Wired comparison remains useful but is no longer a
blocker for dongle-first development.

### Phase 1 — passive protocol capture

1. Capture app startup with only the receiver attached and the keyboard idle.
2. Capture the transition caused by the first keypress and the app recognizing
   the keyboard.
3. Capture wired startup when the app successfully recognizes the F75.
4. Diff control transfers and HID feature reports.
5. Identify:
   - discovery/query report
   - firmware/model response
   - configuration read
   - acknowledgement/error response

Exit condition: documented request/response framing without replaying writes.

### Phase 2 — minimal safe connection proof

1. Reimplement the discovery query in an isolated Rust library.
2. Read and validate the response length, discriminator, and CRC.
3. Expose a `detect` command that never changes device state.
4. Test wired first, then wireless.

Exit condition: our code can identify the connected F75 through the dongle.

Status: complete for the wireless receiver. The verified implementation lives
in `f75-protocol` and `f75-hid-probe`.

### Phase 3 — controlled lighting proof

1. Capture one reversible official-app change in wired mode:
   brightness only, with the previous value recorded.
2. Decode the report and checksum.
3. Add an allow-listed command encoder.
4. Apply one brightness step and immediately restore the original value.
5. Repeat through the receiver only after wireless reads are understood.

Exit condition: one verified reversible setting works through each supported
transport.

Wireless status: colour, intensity, per-key animation, and restoration were
operator-confirmed. The product can safely include direct-lighting and per-key
effect work while onboard persistence remains a separate protocol milestone.

### Phase 3b — frame semantics and link budget

Direct lighting works, but nothing is yet known about what it costs or what a
frame means. Both questions gate the entire effect engine, so they are settled
before any scheduler is written.

1. Determine whether a frame is incremental or absolute: light a static
   multi-key scene, then address one unrelated LED, and observe whether the
   original scene survives. The earlier smoke test's unobserved static scene is
   consistent with incremental frames but does not prove them.
2. Measure the maximum sustainable report rate through the receiver, and the
   rate at which frames begin to drop or tear.
3. Derive the worst-case frame cost. Eighty-one distinctly coloured keys encode
   as 81 groups of five bytes, which is 29 reports for one frame.
4. Confirm that delta encoding and colour-group coalescing behave as expected
   against the measured ceiling.
5. Measure battery drain across one hour of streaming against one hour of an
   onboard effect.

Exit condition: a documented frame contract and a measured `max_fps` figure that
the effect scheduler can be designed against.

### Phase 4 — product backend

Build a transport-neutral Rust core:

```text
Device discovery
    -> endpoint fingerprint
    -> F75 protocol codec
    -> validated device capabilities
    -> allow-listed commands
    -> profile persistence
```

The Tauri command layer will expose typed capabilities rather than raw byte
arrays. The frontend must never be able to send arbitrary HID or firmware
payloads.

The pure `f75-protocol` crate is the beginning of this boundary. It owns typed
packet construction and validation without depending on HID, Windows, or Tauri.

### Phase 5 — Tauri UI

Initial product surfaces:

- Device status with explicit wired/wireless transport, resolved variant, and
  firmware revision, and a distinct state for a keyboard switched to Bluetooth
  or the alternate wireless channel rather than merely asleep
- Lighting-mode cards with real visual previews
- Brightness, speed, direction, and supported color controls
- Per-key editor when supported by the current mode
- Onboard profile save/load, including a custom per-key pattern that survives
  the application closing
- Key remapping and macros only after their protocol is verified
- Clear `Apply`, `Revert`, and factory-default boundaries, with live-session
  revert and onboard revert treated as distinct operations

## Safety invariants

- No ISP/bootloader/firmware commands.
- No flash reads or writes.
- No arbitrary report console in the production app.
- No write command until its corresponding read and restore path are known.
- All outbound reports must be allow-listed, length-checked, and logged.
- Captures and logs must use UTC timestamps and preserve exact raw bytes.
- The first write test is wired, reversible, and limited to brightness.
- The official app must be closed before our probe opens an exclusive endpoint.
  In the product this is a runtime state with an actionable message, not a
  documented precondition; the same applies to a second instance of our own app.
- No write is attempted against an unrecognised signature or an untested
  firmware revision without explicit operator confirmation.

## Capture format

The probe writes every transaction to an append-only log from the start of the
project, not as a later contributor-facing afterthought. Each record carries a
UTC timestamp, transport, resolved variant, firmware revision, direction, and
the exact raw bytes. A replay harness feeds those logs back through the codec so
that a recorded session becomes a regression test that runs without hardware.

This is the mechanism by which protocol coverage grows beyond one desk: a
contributor with a Korean or wired-only F75 can contribute a capture without
either party trusting the other's interpretation of it.

## Architecture decision

Use Tauri 2 with a React/TypeScript frontend and Rust hardware core.

OpenRGB remains useful as an independent protocol reference and optional RGB
backend, but the project should own device detection, capability reporting, and
onboard-profile behavior. The UI should model what the keyboard can actually do,
not mirror the vendor driver's tabs or terminology.

Tauri, hidapi, and the protocol crate are all portable. Windows is the first
supported platform, but platform-specific behavior stays behind the transport
adapter so that Linux and macOS remain reachable later at low cost. Keeping that
boundary clean now is nearly free; retrofitting it is not.

This is an unofficial project with no affiliation with or endorsement by AULA.
The vendor installation is read as evidence; none of its assets, artwork, or
data files are redistributed.
