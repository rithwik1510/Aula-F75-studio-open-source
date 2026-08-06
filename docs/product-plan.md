# F75 desktop controller product plan

## Product thesis

The application should make the keyboard feel like a controllable creative
surface, not expose a driver-shaped collection of tabs.

The core interaction is a live keyboard canvas:

- choose an effect and see an honest preview
- adjust only the controls that effect actually supports
- paint or select keys directly
- apply, revert, and save without ambiguity
- understand whether a setting is live-streamed or stored onboard

The project only beats the vendor application if a pattern the user creates
survives closing the application. Live streaming is a richer canvas, but
onboard persistence is the feature that makes this a driver replacement rather
than a remote control. Both are required.

## Capability confidence

### Verified on the local F75 over its 2.4 GHz receiver

- Receiver discovery at `3554:fa09`
- Keyboard identity and model validation (`0xcd`)
- Packet checksum validation
- Solid RGB colour control
- Direct colour intensity control
- Individual LED addressing
- Multi-key colour groups
- Animated per-key frames
- Direct-mode keepalive
- Automatic return to the onboard effect when direct streaming stops
- Safe refusal to write while the wireless configuration channel is asleep

### Declared by the F75-specific device table, protocol pending

- Ten brightness levels
- Five speed levels
- Direction where supported by the selected effect
- Single/custom colour where supported
- Random/colourful mode where supported
- Eighteen populated hardware-effect records
- Custom/self-defined lighting stored onboard
- Lighting off
- Sleep timers from 60 seconds through 20 minutes
- Debounce configuration
- Default and Fn-layer key assignments
- A separately addressable wheel control

The device table labels the eighteen lighting choices as:

1. Solid
2. Breathing
3. Rainbow
4. Fade
5. Raindrops
6. Colour Wheel
7. Ripple
8. Twinkle
9. Reactive Fade
10. Snake
11. Neon Flow
12. Reactive
13. Sine Wave
14. Scan
15. Windmill
16. Waterfall
17. Bloom
18. Storm

These are user-friendly working names. Hardware IDs and exact option support
must come from packet evidence, not from list position assumptions.

### Present in the shared driver but not yet proven for this F75

- Key-to-key remapping
- Key combinations
- Multimedia actions
- System commands
- Disable key
- Timed macros
- Macro repeat count
- Repeat while held
- Repeat until another key is pressed
- Local profile import/export
- Battery percentage
- Music-reactive lighting

Shared-driver labels are hypotheses only. They do not enter the product as
supported capabilities until a device-specific read/write transaction verifies
them.

## Device identity and variants

Identity comes from the six-byte signature in the model-query response, never
from USB identifiers alone. The vendor device tables publish three variants:

| Variant | Signature | Wired ID | Wireless ID |
| --- | --- | --- | --- |
| AULA F75 | `03 00 00 00 00 cd` | `258a:010c` | `3554:fa09` |
| AULA F75 KR | `03 00 00 00 01 91` | `258a:010c` | `3554:fa09` |
| AULA F75 Wired | `03 00 00 00 00 e1` | `258a:010c` | none |

The tri-mode F75 and the wired-only F75 are different hardware that share one
wired USB ID. Discovery over a cable is therefore two stages: enumerate, then
identify. An unrecognised signature must produce an explicit "untested
variant" state, never a silent refusal and never an optimistic assumption that
it behaves like the primary variant.

Firmware revision is recorded at connect and capabilities are gated on it. The
device tables carry a firmware field and a commented-out minimum-version key,
which implies the vendor expects protocol drift across revisions. Untested
firmware gets the same explicit state as an untested variant.

## Transport and connection model

The keyboard is tri-mode. The application supports the 2.4 GHz receiver first
and wired second. Bluetooth configuration is a non-goal, but Bluetooth must
still be represented in the connection state, because a user who switches the
physical mode switch has not disconnected anything.

Connection states:

- `Connected` — the configuration channel answers the signature query.
- `Asleep` — the receiver is present and the channel is dormant. Pending changes
  are queued and the interface shows `Tap any key to apply`.
- `Off-channel` — the receiver is present, the keyboard is reachable neither
  awake nor asleep, and the most likely explanation is that the physical mode
  switch is on Bluetooth or the alternate wireless channel. This state must name
  that cause. Showing `Tap any key to apply` here produces an interface that
  waits forever for an event that cannot arrive.
- `Disconnected` — no receiver and no wired device.
- `Unavailable` — the endpoint exists but cannot be opened, most commonly
  because the vendor application or a second instance of this application holds
  it. This is a runtime state with an actionable message, not a documented
  precondition.

Windows suspend, resume, and receiver re-enumeration must return to a correct
state without a restart, and must release direct mode on the way down.

Whether the wired transport shares the receiver's report ID, report length, and
packet framing is unverified. Until it is, the architecture treats the codec as
potentially transport-specific rather than assuming one codec behind two
adapters.

## Performance and power budget

Animated lighting is bandwidth-bound, and the budget has to be measured before
features are designed on top of it.

A worst-case frame in which all 81 keys carry distinct colours encodes as 81
groups of five bytes, which is 29 reports for one frame. At 30 frames per
second that is roughly 870 reports per second across a 2.4 GHz relay to a
battery device. This is very likely beyond what the link sustains, and the
failure mode is not a clean error: it is tearing, latency, and dropped frames
that read as bugs.

Three levers, all of which the group encoding already supports:

- **Delta encoding.** Send only the keys whose colour changed since the last
  frame. Legal only if frames are incremental rather than absolute, which is the
  top open protocol question.
- **Colour-group coalescing.** Keys sharing a colour cost one index byte each
  instead of five. Quantising an effect's palette directly buys frame rate.
- **Adaptive frame rate.** Measure the sustainable ceiling, expose it as a
  `max_fps` capability, and degrade visibly rather than silently.

The effect scheduler is designed against this budget, not retrofitted to it.

Direct mode also holds the radio active at the keepalive interval for as long as
streaming continues. The battery cost is unmeasured and must be quantified
before live effects are presented as an everyday default. The product carries an
explicit policy: a visible indicator whenever live streaming is active, an idle
auto-stop, and a stop on session lock.

## Product surfaces

### 1. Device home

- F75 connection state as defined above, including `Off-channel`
- 2.4 GHz or wired transport, and detected variant and firmware
- Battery only after the status bytes are decoded
- Current profile and current lighting source
- Clear distinction between `Onboard` and `Live from app`
- Live-streaming indicator with its power caveat when active

Until onboard readback is decoded, this surface must say that the onboard state
is unknown rather than display a guess.

### 2. Lighting studio

- Large interactive F75 keyboard canvas
- Effect gallery with real animated thumbnails
- Solid colour and intensity
- Brightness, speed, direction, and colour controls shown conditionally
- Key selection by click, drag, row, zone, and common gaming groups
- Colour-group palette
- Live preview, Apply, Revert, and Save as profile
- App-powered effects including gradients, waves, ripples, audio response, and
  reactive typing
- Saving a custom per-key pattern to the keyboard so it persists with the
  application closed

`Revert` has two distinct meanings and the interface must not blur them.
Reverting a live session stops streaming and returns control to whatever the
keyboard holds onboard. Reverting an onboard change restores a previously read
onboard record, and is only offered once that read exists.

### 3. Key and wheel mapping

- Select a key or the wheel directly on the keyboard canvas
- Show Default and Fn-layer behavior side by side
- Remap to a key, shortcut, multimedia action, system action, macro, or disabled
- Treat wheel clockwise, counter-clockwise, and press as separate actions if
  packet evidence confirms that granularity
- Conflict and unreachable-key warnings before Apply

### 4. Macro editor

- Human-readable event timeline
- Record or manually add key down, key up, and delay events
- Repeat count, repeat while held, and cancellation behavior
- Safety limits for event count, rate, and infinite repetition
- Explicit onboard-versus-app execution label

### 5. Profiles

- Local-only, with no account and no network component
- Lighting, remaps, wheel behavior, and power settings in one profile
- Import/export as a documented open format
- Auto-switching by application is a later optional feature

## Keyboard geometry model

A single generated artifact describes the physical board: for each of the 81
controls, its LED index, matrix position, label, and physical rectangle. It is
the shared input to both the canvas renderer and the effect engine, so that an
effect computes over real coordinates rather than over an arbitrary index order.

The vendor device tables contain per-key rectangles and a set of hand-authored
spatial groupings, including columnar bands for horizontal sweeps and
column-plus-level bands for audio bars. These are useful confirmation that the
geometry is right and that the audio-bar structure is sound. The shipped artifact
is derived from the physical keyboard and from captured evidence, not
redistributed from the vendor installation.

## Technical architecture

```text
React UI
  -> typed Tauri commands
  -> device service
       -> variant and firmware identity
       -> capability model
       -> profile coordinator
       -> live effect scheduler (frame budget, delta encoding)
       -> F75 protocol codec
       -> HID transport
            -> wired adapter
            -> 2.4 GHz adapter
```

Rules:

- The React frontend never sends raw HID bytes.
- The protocol crate creates and validates every packet.
- Device writes are model-gated and allow-listed.
- Capabilities are gated on the resolved variant and firmware, not on the
  presence of a USB identifier.
- Live lighting owns one cancellable keepalive task.
- Stopping or crashing the app releases direct mode and restores onboard
  lighting.
- Sleeping keyboards queue the desired change and display `Tap any key to
  apply`; they are never treated as disconnected immediately. Off-channel
  keyboards are never shown that message.
- Onboard writes require a known read/restore path.

The keyboard canvas animates up to 81 controls alongside a gallery of animated
effect thumbnails. It is rendered on a canvas surface driven by one shared
animation loop, not as a tree of independently re-rendering components.

Tauri, hidapi, and the protocol crate are all portable. Windows is the first
supported platform, but platform-specific assumptions stay behind the transport
adapter so that Linux and macOS remain reachable later at low cost.

## Verification strategy

Physical hardware cannot be a prerequisite for running the test suite, and
contributors will hold variants and firmware revisions that the maintainers do
not.

- The protocol crate is tested against golden byte fixtures, with no HID
  dependency.
- Every probe transaction is recorded to an append-only capture log carrying UTC
  timestamps, transport, variant, firmware, and exact raw request and response
  bytes.
- A replay harness feeds those captures back through the codec, so a recorded
  session becomes a regression test.
- The capture format and the contribution path for new captures are defined at
  the start of the project, because they are how the protocol coverage grows
  beyond one desk.
- Continuous integration runs codec and replay tests only. Hardware tests are a
  separate, explicitly manual suite.

## Success criteria

The claim is that this is better than the vendor application, so the vendor
application is measured first and its numbers recorded as the baseline to beat.

- Cold start to a usable window
- Time from launch to first colour change reaching the keyboard
- Sustained CPU and memory while streaming a live effect
- Measured maximum reliable frame rate for a full-board effect
- Battery cost of one hour of live streaming versus one hour of onboard effect
- Recovery without restart from suspend, resume, and receiver re-plug

## Non-goals

- Firmware update, ISP, bootloader access, and any flash read or write. These
  are permanently out of scope, not deferred.
- Bluetooth configuration. Bluetooth is represented in the connection state but
  is not a configuration transport.
- Cloud sync, accounts, and telemetry of any kind. Profiles are local files.
- An arbitrary report console in the production build.
- Support for other vendors' keyboards. The protocol crate should not resist
  being reused, but the product targets this device family.
- Multiple simultaneous F75s, until someone asks.

This is an unofficial project with no affiliation with or endorsement by AULA.
No vendor assets, artwork, or installation files are redistributed.

## Delivery order

The ordering principle is that the riskiest unknowns are settled before polish
is built on top of them, and that read-only work precedes write work.

### Milestone 1 — foundation and honest state

- Tauri shell and device service
- Discovery by full six-byte signature across all three known variants
- Firmware revision captured and surfaced
- Wired framing verified or explicitly documented as divergent
- Complete connection state machine including `Off-channel` and `Unavailable`
- Non-destructive read of the current onboard lighting record
- Measured sustainable report rate, exposed as a `max_fps` capability
- Resolution of whether per-key frames are incremental or absolute
- Generated keyboard geometry artifact
- Capture format and replay harness
- One app-powered effect, correct rather than impressive

Onboard read moves here from the later milestone it previously occupied. It is
read-only, it is safer than the direct-mode streaming already proven, and
without it the device home screen and `Revert` cannot be honest.

### Milestone 2 — live lighting studio

- Per-key painter and colour groups
- Delta-encoded effect scheduler operating inside the measured frame budget
- Three polished app-powered effects
- Local profiles for live lighting
- Reliable stop and revert behavior
- Direct-mode power policy: live indicator, idle auto-stop, stop on lock

### Milestone 3 — onboard lighting and persistence

- Switch among all verified onboard modes
- Brightness, speed, direction, colour, and colourful/random flags
- Save and restore onboard settings
- Store a custom per-key pattern on the keyboard so it survives the application
  closing
- Sleep and debounce only after their readback is decoded

This is the milestone at which the project surpasses the vendor application.

### Milestone 4 — input configuration

- Full key matrix validation
- Default and Fn-layer remapping
- Wheel rotation and press behavior
- Multimedia and key-combination actions
- Readback, Apply, and Revert

### Milestone 5 — macros and complete profiles

- Macro protocol and limits
- Timeline editor
- Unified lighting/remap/macro profiles
- Open import/export format

### Milestone 6 — polish and open-source release

- Guided first-run connection
- Accessibility and keyboard navigation
- Failure recovery and protocol diagnostics
- Windows installer
- Contributor device-capture documentation
- Support matrix for hardware revisions and wired/wireless behavior

## Immediate research sequence

1. Determine whether per-key frames are incremental or absolute, by lighting a
   static scene and then addressing a single unrelated LED. Everything about the
   effect scheduler depends on the answer.
2. Measure the maximum sustainable report rate and the latency at which frames
   begin to drop.
3. Connect over the cable and record the wired endpoint fingerprint, report ID,
   report length, and whether the signature query framing is unchanged.
4. Build the authoritative 81-control geometry artifact from the local matrix,
   carrying LED index, matrix position, and physical rectangle.
5. Read the current onboard lighting record without changing it.
6. Capture one hardware-effect transition and restore the previous record.
7. Differentially decode brightness, speed, direction, and colour.
8. Establish whether a custom per-key pattern can be written to onboard storage,
   and what its capacity is.
9. Determine whether wheel clockwise, counter-clockwise, and press are stored as
   independent mappings.
10. Read one default key mapping, change it reversibly, and restore it.
11. Establish profile and macro capacity before designing their editors.
12. Measure the vendor application's baseline numbers for the success criteria.
