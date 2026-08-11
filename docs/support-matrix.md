# Hardware support matrix

Status date: 2026-07-26

“Verified” means the behavior has protocol evidence and an operator result on
the local keyboard. “Implemented” means the code and automated checks exist,
but the listed operator smoke test is still deferred. “Research gate” means
the control is absent from the product until safe evidence and a restore path
exist.

| Device / transport | Identification | Live lighting | Onboard lighting | Key / wheel mapping | Macros |
| --- | --- | --- | --- | --- | --- |
| AULA F75 tri-mode, 2.4 GHz receiver `3554:fa09` | Verified full signature `03 00 00 00 00 cd`, revision `01` | Solid and per-key verified; Breathe and Wave implemented | Three effect codes implemented with exact readback; product smoke pending | Fn-layer standard key/media editor implemented with backup and exact restore; product smoke pending | 512-byte capacity verified with payload-redacted evidence; encoding research gate |
| AULA F75 tri-mode, wired `258a:010c` candidate | Deferred after dongle-only v0.1 | Deferred | Deferred | Deferred | Deferred |
| AULA F75 Korean signature `03 00 00 00 01 91` | Identified from static configuration only | Unsupported | Unsupported | Unsupported | Unsupported |
| AULA F75 wired-only signature `03 00 00 00 00 e1` | Identified from static configuration only | Unsupported | Unsupported | Unsupported | Unsupported |
| Bluetooth | Out of scope | Out of scope | Out of scope | Out of scope | Out of scope |

## Verified wireless endpoint

- Usage page: `0xff02`
- Usage: `0x0002`
- Report ID: `0x13`
- Report length: 20 bytes

The app must confirm the full tri-mode signature before sending a verified
wireless write. A matching vendor/product ID alone is not sufficient.

## Deferred operator checks

- Breathe and Wave appearance and stop behavior
- Full per-key scene and color-group edge cases
- Restart, profile import/export, and corrupt-primary recovery
- Receiver replug, wake, Windows suspend/session lock, and application exit
- Diagnostics export from an installed build
- Cold-connect and Apply latency observation from an installed build
- Installer install, launch, upgrade, and uninstall behavior

These deferred checks are not silently treated as verified. Results belong in
[the implementation ledger](implementation-plan.md).
