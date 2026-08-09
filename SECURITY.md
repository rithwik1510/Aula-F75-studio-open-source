# Security policy

## Supported versions

F75 Studio is pre-release software. Security fixes are applied to the latest
source on the default branch; no stable release line exists yet.

## Reporting a vulnerability

Please open a minimal private security report with the repository owner when a
private channel becomes available. Until then, do not publish an exploit,
sensitive capture, macro payload, typed input, device identifier, or private
filesystem path in a public issue.

Include the affected version, operating system, reproduction steps, impact,
and whether a physical keyboard is required. Redact user data, but preserve
exact non-personal protocol bytes and UTC timing when they are necessary to
reproduce the issue.

## Hardware safety boundary

The application deliberately excludes firmware updates, bootloader access,
flash writes, factory reset, cloud accounts, and telemetry. Verified live
lighting is non-persistent. Unknown device writes must not be enabled in a
release build.

The research probe contains separately acknowledged candidate reads derived
from static analysis. They are not product capabilities, and macro reads carry
an additional warning because they may expose personal input.

The production WebView uses an explicit Content Security Policy with no remote
script, font, image, or network origin. Its Tauri capability grants the main
window only core defaults and open/save dialogs; raw filesystem and shell
plugins are not enabled.
