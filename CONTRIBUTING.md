# Contributing to F75 Studio

F75 Studio accepts code, documentation, reproducible captures, and hardware
observations. The project is intentionally conservative around unknown HID
commands: a plausible packet is not enough to ship a device write.

## Development setup

Install a current Rust toolchain, Node.js, and the Windows prerequisites for
Tauri 2. Then run:

```powershell
npm install --prefix apps/desktop
cargo test --workspace
npm run check --prefix apps/desktop
npm run build:web --prefix apps/desktop
```

Use `npm run dev --prefix apps/desktop` for the real desktop application. A
browser-only Vite preview shows the interface but intentionally disables HID
actions.

## Protocol evidence standard

A new device write needs all of the following before it can enter the product:

1. A non-destructive read or independently verified capture that identifies
   the relevant record.
2. Exact request and response bytes, endpoint identity, UTC timestamps, and
   the model signature.
3. A narrow hypothesis that changes one field at a time.
4. The original record saved before the experiment.
5. A tested restore command and readback confirmation.
6. A fixture and automated codec test that contain no personal input.
7. An operator smoke-test result recorded in the implementation ledger.

Do not probe firmware, bootloader, flash, reset, or undocumented destructive
commands. Do not submit macro payloads or captures that might contain typed
input. Candidate read commands stay in the quarantined probe until locally
captured and reviewed.

See [the capture guide](docs/capture-format.md) and
[the reverse-engineering plan](docs/reverse-engineering-plan.md) before any
hardware experiment.

## Code boundaries

- `f75-protocol` owns packet encoding, decoding, signatures, and pure fixtures.
- `f75-device` owns discovery, connection state, safe write policy, and live
  sessions.
- `f75-capture` owns the append-only evidence format and offline replay.
- `f75-profile` owns versioned local profile persistence and validation.
- The Tauri shell translates product intents; React never constructs HID
  packets.

Keep these modules deep: add behavior behind their existing public intent
interfaces instead of leaking byte-level details into the UI.

## Pull request checklist

- The visible control performs a real supported action.
- Failure and unsupported states are explicit.
- No new write is based only on static labels, guessed IDs, or vendor UI text.
- The nearest Rust tests and frontend checks pass.
- Hardware-dependent claims include the tested model, transport, and result.
- Documentation and the support matrix reflect the current truth.
