# The OPO protocol, as spoken by the OnePlus Buds 4

What this project knows about the protocol, from Bluetooth HCI captures of the official app
(HeyMelody for Android) and from tests run from a computer. Every statement is marked:

- **verified**: seen in captures of the official app *and* reproduced from the computer on the
  OnePlus Buds 4, with the expected effect (heard, or read back);
- **seen**: present in captures, meaning partly or fully unknown;
- **other models**: from [Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge)'s `oppo`
  module (OPPO and realme earbuds), not checked on the Buds 4.

Values (setting types, mode codes) are model specific: do not send them to another model without a
capture of that model.

## Transport (verified)

- Bluetooth Classic, RFCOMM. The earbuds announce the service UUID
  `0000079a-d102-11e1-9b23-00025b00a5a5` (service name "enco link") on **channel 15**.
- No pairing beyond the normal one, no root rights, no key: any program can connect.
- The earbuds accept the computer's connection while also connected to a phone.
- Only one connection per host: a second connection from the same computer gets `EBUSY`. Right after a
  connection is closed, reconnecting may also get `EBUSY` for a few hundred milliseconds.
- The same UUID also exists as a BLE GATT service; the official app on Android uses RFCOMM.
- Other services on the earbuds include Google Fast Pair (`df21fe2c-…`, `fe2c`): not used here.

## Frame format (verified)

```
AA | LEN | 00 00 | CODE (u16 LE) | SEQ (u8) | PLEN (u16 LE) | PAYLOAD (PLEN bytes)
```

- `LEN` = number of bytes after it = `7 + PLEN`, encoded as LEB128 (one byte below 128, two bytes
  above: a 175-byte payload gives `LEN` = 182 = `b6 01`).
- A response has `CODE | 0x8000` and the request's `SEQ`. Most responses start with a status byte,
  `00` = success.
- The earbuds do not seem to check `SEQ`; the official app increments it.
- Notifications from the earbuds use their own codes (below). Their `SEQ` is often `ff`, but not
  always: recognise them by code only.
- Several frames can arrive in one RFCOMM read, and a frame can be split across reads.

## Session opening (verified)

The official app sends, in this order (the tools here do the same):

1. Hello `0x0100`, no payload → `0x8100` (payload meaning unknown);
2. `0x0200`, no payload → `0x8200` `00 09 01 02 03 04 08 0b f1 f2 f3` (list of notification types);
3. subscribe `0x0205` `09 f1 f2 f3 01 02 03 04 08 0b` → `0x8205`.

Whether each step is required has not been tested.

**Time request.** The earbuds send `0x0500` (no payload) and expect `0x8500` with the same `SEQ` and
payload `00` + current Unix time in seconds (u32 LE). Nothing secret or device specific.

Also seen and not needed by this project: a bulk read `0x012F` (whole state in one long answer), a
request `0x0501` (no payload) from the earbuds answered by the app with `0x040F` `01`.

## Settings

### On/off settings (verified)

Write `0x0403` `<type> <00|01>` → `0x8403` `00`. Read `0x010D` with the list of types to read, as the
official app does: `09 05 04 0b 11 18 06 1b 1d 1c` (count, then types) → `0x810D`
`00 <count> (<type> <value>)…`.

| Type | Setting | Notification on change |
|---|---|---|
| `06` | game mode | `0x0204` `05 <value>` |
| `1b` | 3D audio | none |
| `1d` | BassWave | none |
| `0b` | Golden Sound (see below for switching it on) | none |
| `05`, `04`, `11`, `18`, `1c` | unknown (other models: `11` multipoint, `18` high-resolution codec) | — |

A read right after a write often returns the **previous** value; the notification, or a read about
1.5 s later, is reliable.

### Noise control (verified)

Write `0x0404` `01 01 <mode>` → `0x8404` `00`:

| Mode byte(s) | Effect | Reported state |
|---|---|---|
| `01` | off | `0x0008` |
| `02` | noise cancellation, current level | level code |
| `10` | noise cancellation, high | `0x0010` |
| `20` | noise cancellation, medium | `0x0020` |
| `40` | noise cancellation, low | `0x0040` |
| `80` | noise cancellation, auto | `0x0080` |
| `04` | transparency | `0x0100` |
| `00 08` | adaptive | `0x0800` |

Read `0x010C` `01 01` → `0x810C` `00 01 01 <state u16 LE>`. Notification `0x0204`
`03 01 01 <state u16 LE>`, sent **before** the write's response. In auto mode the earbuds also send
`0x0204` `03 04 01 <x> 00` (meaning unknown).

The earbuds change this on their own: when put in the case they go to transparency then off, and come
back to the configured mode when taken out.

### Equalizer (verified)

- Presets: write `0x0406` `<n>` → `0x8406` `00`, then notification `0x0504` `<n>`: `00` balanced,
  `01` serenade, `02` bass.
- Read the current preset: `0x010F` → `00 <n>`; `04` = custom.
- Custom curve, created with the official app and stored in the earbuds. Read `0x0122` →
  `00 <count> <active> <curve>`, where `<curve>` = `fa 06 <id> <name length> <name, UTF-8>
  <band count> (<Hz u16 LE> <gain>)…` (6 bands seen: 62, 250, 1000, 4000, 8000, 16000 Hz). Select
  it by writing `0x0418` `02 <curve>` (the curve sent back unchanged) → `0x8418` `00 04`; no
  notification. `count` = `00` when no curve exists. The app uses `01` instead of `02` when it creates
  a curve: not used here. Meaning of `fa 06`: unknown.

### BassWave level (verified)

Write `0x041B` `fb 05 <level, i8>` → `0x841B` `00`; `fb 05` are the bounds −5 and +5. Read `0x0124`
→ `00 fb 05 <level>`.

### Golden Sound (verified)

Off: `0x0403` `0b 00`. On, as the official app does:

1. read `0x0115` and `0x011E` (two stored profiles: the user's hearing test results);
2. write `0x0411` `01 01 01 00 07`;
3. write `0x040E` with the `0x8115` answer minus its status byte, unchanged;
4. write `0x0415` with the `0x811E` answer minus its status byte, unchanged;
5. write `0x0403` `0b 01`.

Each write is answered with status `00`. The profiles are personal data: this project never stores,
logs or modifies them.

### Find my earbuds (verified)

`0x0400` `01` starts ringing, `0x0400` `00` stops it; answer `0x8400` `00`. Loud.

## Battery (verified)

Read `0x0106` → `0x8106` `00 <count> (<index> <level>)…`; notification `0x0204` `01 <count>
(<index> <level>)…` when a level changes. Index `01` left, `02` right, `03` case; level = percent
(bits 0–6), bit 7 = charging. The case is listed **only while the earbuds sit in it with the lid
open**; while they are worn, only left and right are sent (the official app receives the same).

## Other notifications (seen)

All with code `0x0204`, first payload byte = type:

| Type | Example | Meaning |
|---|---|---|
| `02` | `02 03 01 07 02 07 03 04` | three (index, value) pairs, index as for the battery; values change when the earbuds are worn, put in the case, or the lid closes (`07` worn, down to `00` in the closed case). Probably wear/case state bits; unconfirmed |
| `06` | device list | the hosts the earbuds are connected to (Bluetooth addresses and names) |
| `08` | `08 02 05` | unknown |
| `f1` | `f1 02 01 00 00 02` | unknown |

Game mode was found off after the earbuds had been in the case (unconfirmed).

## Other commands (other models, not used)

From Gadgetbridge: firmware version `0x0105` (answer: text), wear state `0x0109`, touch gestures
`0x0108`/`0x0401`, multipoint `0x0112`/`0x040B`, find the phone (from the earbuds) `0x0502`. Firmware
update, pairing and reset commands exist in the protocol family; this project never sends them.
