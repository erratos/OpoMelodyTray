# OpoMelodyTray

Control **OnePlus Buds 4** earbuds from Linux: game mode (low latency), noise control, equalizer and
the other settings of the official phone app, from a tray icon or the command line.

> **Unofficial project.** Not affiliated with, endorsed by or supported by OnePlus or OPPO.
> "OnePlus" and "HeyMelody" are trademarks of their respective owners; they are used here only to
> say which devices and app this project interoperates with. Use at your own risk.

The earbuds speak a proprietary protocol (called "OPO" here) over Bluetooth RFCOMM. The official app,
HeyMelody, only exists for Android and iOS. This project re-implements the part of the protocol needed
for the settings, from captures of the official app talking to the author's own earbuds. See
[docs/protocol.md](docs/protocol.md).

## Features

| Setting | Command line | Tray icon |
|---|---|---|
| Battery (left, right, case) | `opomelody status` | tooltip and menu |
| Game mode | `opomelody game on\|off\|toggle` | left click, menu |
| Noise control: off, noise cancellation (high, medium, low, auto), adaptive, transparency | `opomelody anc …` | menu |
| 3D audio | `opomelody spatial on\|off\|toggle` | menu |
| BassWave and its level (−5 to +5) | `opomelody basswave …`, `opomelody basswave-level <n>` | menu |
| Golden Sound | `opomelody golden-sound on\|off\|toggle` | menu |
| Equalizer: balanced, serenade, bass, custom | `opomelody eq …` | menu |
| Find my earbuds (ring) | `opomelody find on\|off` | menu |

The tray program shows one icon per connected pair of supported earbuds. The icon appears when the
earbuds connect and disappears when they disconnect; the program itself keeps running in the
background. An overlay marks game mode.

## Supported devices

| Device | Status |
|---|---|
| OnePlus Buds 4 | every setting above verified |
| Other OnePlus/OPPO/realme earbuds that announce the OPO service | listed by `opomelody devices`, **not driven** |

Values differ from one model to another, so a model is only driven once its values have been checked
against a capture of the official app. Contributions with captures for other models are welcome (see
below).

## Requirements

- Linux with BlueZ (`bluetoothd`), the earbuds paired and connected.
- For the tray icon: a desktop with StatusNotifierItem support (KDE Plasma out of the box; GNOME needs
  the AppIndicator extension).
- To build: a recent Rust toolchain (tested with Rust 1.100; edition 2024 needs at least 1.85), and
  the D-Bus development files (`dbus` on Arch Linux,
  `libdbus-1-dev` and `pkg-config` on Debian/Ubuntu).

No root rights are needed. The earbuds can stay connected to a phone at the same time.

## Build and install

```sh
cargo build --release
install -Dm755 target/release/opomelody ~/.local/bin/opomelody
install -Dm755 target/release/opomelody-tray ~/.local/bin/opomelody-tray
```

To start the tray icon with the desktop session, create `~/.config/autostart/opomelody-tray.desktop`:

```ini
[Desktop Entry]
Type=Application
Name=OpoMelodyTray
Comment=Tray icon for OnePlus Buds
Exec=opomelody-tray
Icon=audio-headphones
X-GNOME-Autostart-enabled=true
```

## Usage

```sh
opomelody devices            # earbuds known to BlueZ that speak OPO
opomelody status             # battery and every setting
opomelody game on            # game mode
opomelody anc transparency   # noise control
opomelody basswave-level -2
opomelody -v status          # also print the frames exchanged
opomelody --help
```

With several pairs connected, choose one with `--device <address>`.

The tray icon: left click toggles game mode; right click opens the menu. The menu follows the
earbuds' notifications, and everything is read again when it opens, to catch changes made from the
phone. Nothing is read in between.

## Good to know

- **One connection at a time.** Only one program on the computer can open the OPO channel: while
  `opomelody-tray` runs, `opomelody` cannot connect (it says so).
- **Case battery.** The earbuds report the case level only while they sit in the open case. The tray
  keeps the last level in `~/.cache/opomelody/` and shows it greyed and in parentheses when it is
  not current; `opomelody status` shows it only when current.
- **Golden Sound and the custom equalizer** must be set up once with the official app: the hearing
  profile and the custom curve are stored in the earbuds. This project reads them and sends them back
  unchanged to switch them on; it never creates or modifies them.
- **Find my earbuds is loud.** Take the earbuds out of your ears first.

## Safety

The earbuds' firmware is closed and cannot be repaired from outside. This project only sends
commands seen in captures of the official app, or the same command with another value of the same
setting. It never sends firmware update, pairing, reset or unknown commands, and does not probe the
earbuds with random commands.

## How it was made, and credits

The protocol was decoded from Bluetooth HCI captures of the official app on the author's own
earbuds, then every setting was tried from the computer.
[Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge), whose `oppo` module drives several
OPPO and realme earbuds with the same family of protocol, helped to understand it (no code copied).

Thanks to the article [Cracking OPOv1](https://aasheesh.vercel.app/blog/oneplus-buds) for the
inspiration.

## Project layout

| Crate | Content |
|---|---|
| `crates/opomelody` | library: frames, session (handshake, requests, notifications), OnePlus Buds 4 settings, device discovery through BlueZ |
| `crates/opomelody-cli` | the `opomelody` command |
| `crates/opomelody-tray` | the `opomelody-tray` program, and the library behind it: icon, menu and device watching, common to every model; one driver per model (`Driver` trait) |

## Contributing support for another model

Please open an issue with: the model name, `bluetoothctl info <address>` (remove the address), and an
HCI capture of the official app while you change each setting one at a time, noting the time and
the setting. Do not attach captures you would not share publicly: they contain the Bluetooth
addresses and names of your devices.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT)
at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this
project by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.
