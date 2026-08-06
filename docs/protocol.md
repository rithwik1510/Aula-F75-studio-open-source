# F75 wireless protocol notebook

Status: discovery framing verified on the locally connected AULA F75.

## Transport fingerprint

USB receiver:

- VID/PID: `3554:fa09`
- USB revision: `0x3001`
- Manufacturer/product: `Compx / 2.4G Wireless Receiver`

Configuration collection:

- Interface: `MI_01`
- Collection: `Col01`
- Usage page/usage: `ff02:0002`
- Input report: 20 bytes
- Output report: 20 bytes
- Report ID: `0x13`
- Payload after report ID: 19 bytes

Receiver status collection:

- Interface: `MI_01`
- Collection: `Col06`
- Usage page/usage: `ff04:0002`
- Feature report: 8 bytes
- Report ID: `0x06`
- Payload after report ID: 7 bytes

## Packet checksum

For the verified `0x13` packets, byte 19 is the wrapping eight-bit sum of
bytes 0 through 18.

Two caveats. The vendor device tables set `CRC=1`, but the locally observed
trailer is an additive sum rather than a true CRC, so the vendor's terminology
should not be trusted as a description of the algorithm. And this has only been
confirmed for the model-query and direct-colour command families;
`f75-protocol` currently applies the same additive trailer to every packet it
builds. That generalisation must be re-verified per command family, especially
before the first onboard write.

## Model identity transaction

Request:

```text
13 05 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 19
```

Observed response:

```text
13 05 01 00 0A 03 00 00 00 00 CD 01 00 00 00 00 00 00 00 F4
```

Known fields:

| Byte | Meaning | Observed |
| ---: | --- | ---: |
| 0 | HID report ID | `13` |
| 1 | Model-query command | `05` |
| 2 | Transaction marker | `01` |
| 4 | Response payload-length marker | `0A` |
| 5-10 | Device signature, see below | `03 00 00 00 00 CD` |
| 11 | Profile/protocol revision, exact meaning not yet verified | `01` |
| 19 | Additive checksum | `F4` |

The local response was parsed and checksum-validated by
`f75-protocol::parse_model_response`.

### Device signature (bytes 5 through 10)

Bytes 5 through 10 are a single six-byte device signature, not a collection of
independent markers. The vendor device tables publish the expected signature for
each supported variant as their `Psd` key:

| Device table | `Psd` | Wired ID | Wireless ID |
| --- | --- | --- | --- |
| `Dev\kb\1` (AULA F75) | `3,0,0,0,0,cd` | `258a:010c` | `3554:fa09` |
| `Dev\kb\F75KR` (AULA F75 KR) | `3,0,0,0,1,91` | `258a:010c` | `3554:fa09` |
| `Dev\kb\wired` (AULA F75 Wired) | `3,0,0,0,0,e1` | `258a:010c` | none |

The locally observed bytes 5 through 10 were `03 00 00 00 00 CD`, which matches
the `Psd` value of the primary F75 table byte for byte. Byte 9 appears to be a
regional or layout variant discriminator (`01` for the Korean table) and byte 10
is the model discriminator.

Two consequences:

- Identity should be established by matching the whole six-byte signature
  against a variant table, not by reading byte 10 alone. Byte 5 is part of the
  signature and is not an independent "protocol marker".
- The AULA F75 and the AULA F75 Wired are different hardware variants that share
  the wired USB ID `258a:010c`. Over a cable, USB identifiers alone cannot
  distinguish them; only the signature query can. Any wired support must treat
  discovery as two stages: enumerate, then identify.

## Receiver feature status

An HID `GET_REPORT` for report ID `0x06` returned:

```text
06 00 02 64 64 64 AB AF
```

These fields are intentionally not named yet. The repeated `0x64` values may be
percentages, but that hypothesis requires state-differential evidence.

## Direct RGB reference

Public Sinowealth wireless work identifies command `0x88` on report `0x13` as
the direct-color path:

- A solid-color message is one 20-byte report.
- Per-key data is split into at most 14 payload bytes per report.
- Multiple reports carry packet count and packet index.
- The device needs a direct-mode keepalive or eventually returns to an onboard
  hardware effect.

This reference is not yet a locally verified write contract. It must not be
enabled in product code until a reversible local lighting experiment succeeds.

### Payload descriptor (byte 4)

Byte 4 of a `0x88` report encodes the payload shape as `(type << 4) | length`,
where `length` counts the payload bytes that follow at offset 5:

| Observed | Type | Length | Payload |
| ---: | ---: | ---: | --- |
| `0x23` | `2`, solid colour | `3` | `r, g, b` |
| `0x1a` | `1`, colour groups | `10` | two groups of `r, g, b, count, indices...` |

The solid-colour and per-key encoders in `f75-protocol` currently express this
as two unrelated constants (`DIRECT_SOLID_MODE` and a `0x10 + len` expression).
They are the same field and should be modelled as one.

Group payloads pack as `r, g, b, count, index...` repeated, split across as many
reports as needed, with byte 2 carrying the chunk count and byte 3 the chunk
index.

## Local direct-RGB smoke test

On 2026-07-25 the guarded probe:

1. Re-ran the model query and verified model `0xcd` with a valid checksum.
2. Sent allow-listed solid-color reports for:
   - bright red
   - bright green
   - bright blue
   - dim blue (`0, 0, 24`)
   - bright blue
3. Refreshed each state every 80 ms for approximately 1.28 seconds.
4. Stopped the direct-mode keepalive and waited 1.5 seconds.

Every HID write reported the full 20-byte length and no transport error. Visible
colour accuracy, intensity difference, and onboard-effect restoration require
operator confirmation before this milestone is considered complete.

## Current live-effect safety envelope

The desktop effect scheduler intentionally stays below an unmeasured maximum:

- Solid refreshes one report every 80 ms.
- Breathe renders one report every 50 ms.
- Wave quantizes brightness into at most eight colour groups, covering all 81
  physical controls in at most nine reports per frame. With an 84 ms frame wait
  and 2 ms spacing between reports, the current implementation stays near 90
  reports per second.
- Speed is clamped to `0.5x` through `2.0x` inside the device module.
- Stopping the session ends all refreshes and lets the onboard effect resume.

This is a conservative implementation bound, not a measured receiver ceiling.
The sustainable-rate benchmark and battery test remain required before raising
the frame rate.

## Unknowns

Ordered by how much downstream design they block.

1. **Are per-key frames incremental or absolute?** Do LEDs omitted from a frame
   retain their previous colour, or go dark? The local smoke test saw the
   travelling white point clearly but not the preceding two-key static scene,
   which is what an incremental frame would look like. This decides whether
   delta encoding is legal, and delta encoding is the main lever available for
   staying inside the link's bandwidth budget.
2. **Maximum sustainable report rate over the receiver.** A worst-case frame of
   81 individually coloured keys is 81 groups of five bytes, which is 29 reports
   for a single frame. Every animated feature depends on a measured ceiling here.
3. **Wired framing.** Whether `258a:010c` uses the same report ID, report
   length, and packet structure as the receiver relay, or a different contract
   entirely. Currently untested.
4. Complete onboard profile read/write commands, including whether a per-key
   pattern can be stored so it survives the app closing.
5. Hardware-effect selection, speed, brightness, direction, and colour fields.
6. Direct-mode power cost. Streaming holds the radio active on a battery device
   at the keepalive interval; the drain has not been measured.
7. Exact meaning of the seven receiver-status bytes.
8. Whether status and profiles can be read while the keyboard is asleep.
9. Whether direct-mode colour persists after receiver removal or a keyboard
   power cycle.
10. Whether the configuration channel can observe that the keyboard has been
    switched to Bluetooth or the alternate wireless channel, as distinct from
    being asleep.

## Local per-key smoke test

On 2026-07-25 the guarded probe:

1. Waited for the wireless model query to identify `0xcd`.
2. Addressed LED index `0` (Esc) as red and index `35` (Space) as blue while
   omitting all other LEDs.
3. Animated a white point twice across indices
   `0, 6, 12, 18, 24, 30, 36, 42, 48, 54, 60, 66, 72`. Later geometry work
   established that index `6` is the physical gap after Esc and that this
   original list stopped at F11. The corrected function-row sequence used by
   current code is `0, 12, 18, 24, 30, 36, 42, 48, 54, 60, 66, 72, 78`.
4. Stopped direct-mode refreshes and waited for the onboard effect.

All HID writes reported the full 20-byte report length. The operator confirmed
the white top-row chase and the return to the original onboard pattern. The
initial two-key static scene was not observed clearly, but the chase independently
verifies individual LED addressing and ordering.
