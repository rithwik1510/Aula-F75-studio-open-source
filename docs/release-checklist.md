# Release checklist

F75 Studio does not call a build “supported” merely because it compiles. Use
this checklist for the first tagged release and every hardware-affecting
release after it.

## Automated gate

```powershell
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
npm run check --prefix apps/desktop
npm run build:web --prefix apps/desktop
npm run build --prefix apps/desktop
```

Record the installer SHA-256 and exact source revision.

## Installed application

1. Install as the current user without elevation.
2. Launch from the Start menu and confirm the original icon.
3. Confirm a second launch focuses the first instance.
4. Export diagnostics and inspect the privacy fields.
5. Install the same version again, then uninstall it.
6. Confirm profile files are not unexpectedly deleted by uninstall.

## Wireless hardware

1. Start with the official AULA app closed.
2. Verify connected, asleep/wake, receiver replug, and endpoint-busy guidance.
3. Apply and stop Solid, Breathe, Wave, and a multi-colour per-key scene.
4. Confirm the original onboard pattern returns after every stop.
5. Lock Windows while streaming and confirm live control stops.
6. Suspend/resume while streaming and confirm nothing auto-restores.
7. Restart and verify profile persistence, v1 import, v2 export, and battery
   policy restoration.
8. Run the bounded report-rate benchmark and archive its capture.

## Research-gated capabilities

Onboard settings, mappings, macros, and wired writes remain absent until each
has a read fixture, a narrow reversible write, readback, and recorded restore.
Do not waive this gate to meet a release date.

## Release notes

- Update the changelog and support matrix.
- Name operator-tested model signatures, firmware revisions, and transports.
- List deferred smoke tests explicitly.
- State that the project is unofficial and does not update firmware.
