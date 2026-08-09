# Changelog

All notable changes to F75 Studio will be documented here.

The format follows Keep a Changelog, and the project intends to use Semantic
Versioning after its first supported release.

## [Unreleased]

### Added

- Tauri 2 desktop studio with an original interface and application icon.
- Verified AULA F75 tri-mode detection over the 2.4 GHz receiver.
- Non-persistent Solid, Breathe, Wave, and 81-control per-key lighting.
- Local versioned lighting profiles with import, export, ordering, and
  last-known-good recovery.
- Device wake, receiver replug, suspend, exit, single-instance, and idle
  battery-guard behavior.
- Privacy-safe diagnostics export.
- Append-only capture and offline replay tooling.
- Quarantined, explicitly acknowledged research reads for evidence gathering.

### Safety

- Full model-signature gate for all verified wireless writes.
- No firmware, flash, reset, onboard, mapping, or macro writes.
