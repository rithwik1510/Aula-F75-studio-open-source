# F75 Studio

An independent, open-source Tauri desktop controller for the AULA F75, built
from a hardware-first reverse-engineering process.

F75 Studio is not affiliated with AULA. Product names are used only to identify
compatible hardware.

## Current status

Wireless model detection, live solid RGB, and direct per-key addressing are
verified on the local AULA F75 over its 2.4 GHz receiver. These commands are
non-persistent: stopping their keepalive returns the keyboard to its onboard
lighting. Firmware writes and onboard profile changes are not implemented.

The desktop app under `apps/desktop` now includes working Solid, Breathe, and
Wave modes, speed and brightness controls, an animated 81-control preview, and
automatic onboard-pattern restoration. Solid is operator-verified on hardware;
Breathe and Wave are implemented and automatically verified, with their
operator smoke test intentionally deferred.

The tracked delivery ledger is in
[the implementation plan](docs/implementation-plan.md).
The open protocol evidence format and offline replay workflow are in
[the capture format guide](docs/capture-format.md).
Read-only static provenance for quarantined protocol candidates is in
[the driver evidence notebook](docs/static-driver-evidence.md).
Current compatibility and deferred operator checks are in
[the hardware support matrix](docs/support-matrix.md).
The open local profile schema and v1 migration behavior are in
[the profile format](docs/profile-format.md).

```powershell
cd apps/desktop
npm install
npm run dev
```

Create a production Windows installer with:

```powershell
cd apps/desktop
npm run build
```

The NSIS installer uses current-user installation. It does not require a
firmware driver, account, cloud service, or telemetry permission.

## Run the HID inventory

```powershell
cargo run -p f75-hid-probe
```

To enumerate every HID device instead of known F75 IDs:

```powershell
cargo run -p f75-hid-probe -- --all
```

To capture the wired F75 endpoint topology without sending any HID report:

```powershell
cargo run -p f75-hid-probe -- --wired-inventory --capture .\f75-wired-inventory.jsonl
```

The wired inventory includes both known F75 VID/PID candidates and records
interface, usage, release, and report sizes. It deliberately does not reuse the
wireless identity query.

To issue the receiver's descriptor-declared, read-only status `GET_REPORT`:

```powershell
cargo run -p f75-hid-probe -- --read-status
```

To perform the allow-listed, non-persistent model identity handshake:

```powershell
cargo run -p f75-hid-probe -- --detect-model
```

To run the guarded colour-and-intensity smoke test:

```powershell
cargo run -p f75-hid-probe -- --rgb-smoke
```

To test two independently addressed keys and a short function-row animation:

```powershell
cargo run -p f75-hid-probe -- --per-key-smoke
```

To measure paced writes of the already verified, non-persistent solid command
from 10 through 80 reports per second:

```powershell
cargo run -p f75-hid-probe -- --report-rate-benchmark --acknowledge-live-rate-benchmark --capture .\f75-rate.jsonl
```

This benchmark is bounded to ten seconds of live orange lighting, verifies the
full tri-mode signature first, stops on its first short/failed write, and then
lets the onboard pattern resume. It does not read or write firmware.

See [the reverse-engineering plan](docs/reverse-engineering-plan.md) for current
evidence, safety constraints, and milestone order.

The user-facing capability and delivery roadmap is in
[the product plan](docs/product-plan.md).

Contributions are welcome under the [MIT license](LICENSE). Protocol
contributions must follow the evidence and restore requirements in
[CONTRIBUTING.md](CONTRIBUTING.md).
Maintainers should use the
[release checklist](docs/release-checklist.md) before tagging a build.
