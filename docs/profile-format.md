# F75 Studio profile format

F75 Studio profiles are local, versioned JSON documents. They contain product
intents rather than HID packets, so they are readable, portable, and safe to
inspect without a keyboard connected.

Schema version 2 stores:

- a generated profile ID
- a user-visible name
- UTC creation and update timestamps
- one Solid, Breathe, Wave, or complete 81-control per-key scene
- the supported live-streaming battery-guard policy

Example:

```json
{
  "schemaVersion": 2,
  "id": "3a2aef6d-3336-4f75-9e4d-70a73a940aae",
  "name": "Evening glow",
  "createdAt": "2026-07-26T12:00:00.000Z",
  "updatedAt": "2026-07-26T12:00:00.000Z",
  "scene": {
    "effect": "breathe",
    "color": "#FF6B3D",
    "brightness": 82,
    "speed": 1
  },
  "powerPolicy": {
    "autoStopEnabled": true,
    "idleStopMinutes": 20
  }
}
```

Per-key scenes replace the colour fields with a `keys` array. Every one of the
81 physical controls must appear exactly once as an object containing
`ledIndex` and a `#RRGGBB` colour. At most 12 colour groups are accepted.

## Validation

- Names contain 1–60 non-whitespace characters.
- Brightness is 5–100 percent.
- Animated speed is 0.5–2.0.
- Battery-guard idle time is 1–120 minutes.
- Unknown schema versions and malformed colours are rejected before storage.
- Imports receive a new ID, so importing never overwrites an existing profile.

## Migration

Schema version 1 contained lighting only. It remains readable and importable.
F75 Studio migrates it in memory to version 2 with `powerPolicy: null`; it does
not invent a battery policy. The current policy is retained until the user
saves that profile again, at which point the supported setting is captured.

Future mapping and macro sections will only be added after their device
protocol and capacity are measured. Unknown hardware settings are not placed
in the format as placeholders.
