# Hantek Oscilloscope

Open-source software for Hantek USB oscilloscopes. It currently supports the Hantek 6022BE, and the Hantek 6022BL in testing.
It runs on macOS, Windows and Linux.

Project website: **[adapt-to-it.github.io/hantek-oscilloscope](https://adapt-to-it.github.io/hantek-oscilloscope/)**

> [!WARNING]
> **Windows and Linux are only partly tested.** The author develops and tests the software
> on macOS with a real Hantek 6022BE. On Windows the desktop app works with the device; the CLI and
> the MCP server have not been tried there yet. On Linux x64 the desktop app (built from source),
> the CLI and the MCP server work with the device (CachyOS, Wayland); the `.deb`, `.rpm` and
> `.AppImage` packages have not been tried there yet. On Linux ARM64 the CLI and the MCP server work with
> the device; the desktop app has not been tried there yet. If you try them, report the result with the
> [platform test report](https://github.com/adapt-to-it/hantek-oscilloscope/issues/new?template=6-platform-report.yml).

It is a modern alternative to the original Hantek software and to OpenHantek. A single Rust
engine drives the device. A desktop app, a command-line tool, an MCP server for AI agents and a
Python API all use that engine.

![Time-domain view](docs/screenshots/tauri-tempo.png)

## Features

- **Acquisition**: two channels, 8 bit, up to 48 MS/s. Continuous streaming, block capture and
  roll mode for slow time bases.
- **Software trigger**: edge, pulse width, runt, window, slope, timeout, two-channel pattern,
  logical AND/OR and A → B sequence. Auto, normal and single modes.
- **Measurements**: Vpp, Vmax, Vmin, mean, RMS, frequency, period, duty cycle, rise and fall
  time, overshoot, phase between channels, with statistics.
- **Analysis**: cursors, FFT with Hann, Blackman-Harris and flat-top windows, spectrogram, math
  channels, filters, XY mode, color persistence, sin(x)/x interpolation.
- **Protocol decoders**: UART with automatic baud-rate detection, I2C, CAN, 1-Wire, PWM and servo,
  IR (NEC, RC5), Manchester. **Not tested yet with real signals.**
- **Pattern recognition**: signal classification, waveform search, packet segmentation.
  **Not tested yet with real signals.**
- **Recording and export**: CSV, NumPy `.npy`, WAV, VCD.
- **Automation**: MCP server over streamable HTTP, binary WebSocket for Python and numpy.
- **Remote device**: the app can use a 6022BE connected to another computer on the local network,
  for example a Raspberry Pi next to the circuit.
- **Interface** in English, Italian, French, Spanish and German. Press `i` to show an explanation of
  any control.

| Spectrum | XY mode |
|---|---|
| ![Spectrum](docs/screenshots/tauri-spettro.png) | ![XY](docs/screenshots/tauri-xy.png) |

## Supported devices

| Device | Status |
|---|---|
| Hantek 6022BE | Supported |
| Hantek 6022BL | In testing: oscilloscope mode only, not yet confirmed on a real device ([#17](https://github.com/adapt-to-it/hantek-oscilloscope/issues/17)) |

The software loads its own firmware into the device RAM at every connection. The device keeps no
firmware, so unplugging it restores the original state.

## Platforms

| OS | Status |
|---|---|
| macOS (Apple Silicon and Intel) | Tested with the device |
| Windows | Desktop app tested with the device. CLI and MCP server not tested |
| Linux x64 | Desktop app (built from source), CLI and MCP server tested with the device (CachyOS, Wayland, WebKitGTK). Packages not tested |
| Linux ARM64 | CLI and MCP server tested with the device. Desktop app not tested |

The USB layer uses [nusb](https://github.com/kevinmehall/nusb) and does not depend on libusb.

## Install

Download the installer for your system from the
[Releases](https://github.com/adapt-to-it/hantek-oscilloscope/releases) page.

| OS | File |
|---|---|
| macOS | `.dmg`, universal build for Apple Silicon and Intel |
| Windows x64 | `.msi` or `-setup.exe` |
| Windows ARM64 | `arm64-setup.exe` |
| Linux x64 and ARM64 | `.deb`, `.rpm` or `.AppImage` |
| Linux ARM 32-bit (armv7) | command-line tool only: `h6022-cli-…-armv7-unknown-linux-gnueabihf.tar.gz` |

Each release also contains the `h6022` command-line tool for every platform. The armv7 build needs
glibc 2.35 or later (Debian 12, Raspberry Pi OS Bookworm, Ubuntu 22.04).

### macOS

The app and the `.dmg` are signed with a Developer ID certificate and notarized by Apple.
Open the `.dmg` and drag the app to **Applications**.

### Windows

Windows needs the WinUSB driver for the oscilloscope. You install it once with
[Zadig](https://zadig.akeo.ie):

1. Connect the oscilloscope.
2. In Zadig, choose **Options → List All Devices**.
3. Select the device with ID `04B4 6022` (`04B4 602A` for the 6022BL), choose **WinUSB** and
   click **Replace Driver**.
4. Start the app. It loads the firmware, and the device reconnects with ID `04B5 6022`
   (`04B5 602A` for the 6022BL).
5. In Zadig, select the reconnected device and install **WinUSB** again.

The original Hantek software stops working while WinUSB is installed. To restore it, reinstall
the Hantek driver from Device Manager.

### Linux

The `.deb` and `.rpm` packages install a udev rule that gives the local user access to the
device. With the `.AppImage` or the CLI, install the rule by hand:

```bash
sudo cp packaging/linux/60-hantek-oscilloscope.rules /etc/udev/rules.d/
```

```bash
sudo udevadm control --reload-rules && sudo udevadm trigger
```

## Build from source

Requirements: Rust 1.88 or later, Node.js 20 or later. On Linux, also the WebKitGTK
development packages:

```bash
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev patchelf
```

```bash
cd ui && npm install && cd ..
```

To run the desktop app in development mode, from the repository root:

```bash
ui/node_modules/.bin/tauri dev
```

To build the installable package:

```bash
ui/node_modules/.bin/tauri build
```

To build and use the command-line tool:

```bash
cargo run --release -p h6022-cli -- info
```

The CLI offers the `info`, `capture`, `bench`, `eeprom`, `measure`, `serve`, `mcp-proxy` and
`tool` commands. `measure` takes `--probe1` and `--probe2` for x10 probes.

## Use the oscilloscope from another computer

The app can show and control a 6022BE connected to another computer on the local network, for
example a Raspberry Pi next to the circuit and a laptop at the desk.

On the computer with the oscilloscope, start the server in LAN mode with a token of your choice.
The app must not run there, because the USB device has a single owner:

```bash
H6022_TOKEN=choose-a-secret h6022 serve --lan
```

In the app on the other computer:

1. Without a local device the top bar shows **No device · Connect remote…**: click it. With a
   local device or the simulator, open the device menu from the same chip and choose
   **Connect remote…**.
2. Enter the address of the computer with the oscilloscope, port `6022` and the token, then
   click **Connect**. The chip shows **Remote · `address`** and the trace starts.
3. Controls, trigger, measurements, spectrum and decoders work as with a local device. If the
   network drops, the app reconnects on its own.
4. **Disconnect** in the device menu closes the link and leaves the app without a source.

The app remembers address, port and token for the next time.

**Recordings.** REC records on the server, next to the device, and when you stop the app
downloads the file into the **Downloads** folder of your computer, with a progress badge in the
top bar. The download resumes after an interruption and checks the SHA-256 of the file. With
**Keep a copy on the device**, in the connect dialog, the file also stays on the server.
**Recordings on device…**, in the device menu, lists the files kept on the server, with their
size, and downloads or deletes them. The space is limited by the server quota (`--quota-mb`,
2048 MB by default) and is shown in the device menu.

**MCP.** While the app uses a remote device its own MCP server is off: agents connect to the
MCP server of the computer with the oscilloscope, as described in
[From another computer on the local network](#from-another-computer-on-the-local-network).

The link is plain HTTP and WebSocket, protected by the token. It is meant for a network you
trust; to reach a server outside it, use a VPN.

## Use with AI agents

An AI agent can configure the oscilloscope, capture, measure, decode and record, in two ways.
Both use the same tools: `device_status`, `get_config`, `set_config`, `run`, `stop`,
`capture`, `snapshot`, `measure`, `spectrum`, `decode`, `analyze_signal`, `classify_signal`,
`find_pattern`, `find_packets`, `start_recording`, `stop_recording` and `export_logic`.

Both attach to the running app or `h6022 serve` on `127.0.0.1`, so the agent works on the
instrument you are looking at. When neither is running, they start `h6022 serve` themselves and
stop it when done. The USB device has a single owner, so start the app first if you want the
window.

### CLI, for agents with a shell

Claude Code, Codex and other agents that run commands can use `h6022 tool`, with one command
per tool and its options listed by `--help`. The output is JSON.

```bash
h6022 tool --help
h6022 tool set-config --probe1 10 --trigger-level-v 1.2
h6022 tool measure --frames 5
h6022 tool start-recording --path run.csv --max-seconds 10
```

Options: `--port`, `--sim` (start the simulator) and `--no-spawn` (attach only). Settings and
recordings that span several commands need the app or `h6022 serve` running: a server started
by a single command stops with it, so `start-recording` then waits for `--max-seconds` or
`--max-frames`.

`h6022 help` prints every command and option in one go, which is the quickest way for an agent
to learn the CLI; `h6022 help tool measure` prints a single command.

The classic commands `info`, `capture` and `measure` also work while the app is open: they go
through it, and its settings are restored afterwards. `bench` and `eeprom` need the USB device
for themselves, so close the app first. Set `H6022_PORT` if the server is not on the default
port.

To drive an `h6022 serve --lan` on another computer, pass `--host <address>` and
`--token <secret>` (or set `H6022_HOST` and `H6022_TOKEN`) to `h6022 tool` and `h6022 mcp-proxy`;
`info` and `measure` read `H6022_HOST` and `H6022_TOKEN` too. A remote host disables the automatic
server start, and `capture` is not available there (use `h6022 tool snapshot`). Tool names
work with either a dash or an underscore: `h6022 tool device-status` or `device_status`.

### MCP, for every other client

The app and `h6022 serve` expose an MCP server over HTTP at `http://127.0.0.1:<port>/mcp`.
For local clients, such as Claude Code, Claude Desktop or Cursor, use the stdio proxy: it is
always available, even when the app is closed.

```bash
claude mcp add h6022 -- h6022 mcp-proxy
```

The proxy lists the tools itself. On the first tool call it attaches to the app or
`h6022 serve`, or starts `h6022 serve`. Options: `--port`, `--sim` and `--no-spawn`.

### From another computer on the local network

`h6022 serve --lan` makes the server reachable from the local network, for example a Raspberry
Pi with the oscilloscope and a PC with the agent. Without `--lan` it accepts only clients on the
same computer.

```bash
H6022_TOKEN=choose-a-secret h6022 serve --lan
```

On the other computer:

```bash
claude mcp add --transport http h6022 http://<pi-address>:6022/mcp --header "Authorization: Bearer choose-a-secret"
```

In LAN mode:

- Clients on other computers must send the token. Without a token anyone on the network can
  use the oscilloscope, and the server warns about it at startup. Clients on the same computer,
  such as the app and the CLI, do not need it.
- The server accepts IP addresses and `localhost` in the `Host` header. Add names such as
  `pi.local` with `--allow-host`. A website opened in a browser cannot reach the server through
  DNS rebinding.
- Remote clients write files only inside `~/h6022-recordings`, with relative paths, up to a
  quota of 2048 MB (`--quota-mb`). A recording stops when the folder reaches the quota.
- Traffic is plain HTTP: the token and the samples are not encrypted. This is meant for a
  network you trust. To reach the server from outside it, use a VPN or an SSH tunnel to
  `127.0.0.1` instead of opening the port on the router.

The Python client takes the token as `frames(url, token=...)`.

A server left on all the time can sleep while nobody uses it: with `--idle-after 60` it stops the
USB stream after 60 seconds without clients and uses no CPU. The first client starts it again
within a second: an app or a `/ws` connection, an MCP call or `h6022 tool`, a recording in
progress. `/health` and `device_status` report `"idle": true` while it sleeps; `/health` does not
wake it. The default, 0, never sleeps.

`h6022 serve` also starts without the oscilloscope. A server on a board where the scope is not
always plugged in opens its ports anyway and looks for the scope every half second. Until it
finds it, `/health` and `device_status` report `"device": "missing"` and the app shows "No Hantek
connected" on the device chip. The settings sent meanwhile are kept and applied when the scope
appears. If the scope is unplugged while the server runs, it goes back to waiting and resumes by
itself, so `Restart=on-failure` is not needed in a systemd unit. While the scope is missing a
`/ws` client gets the text message `{"device":"missing"}` and no binary frames, then
`{"device":"connected"}` when it comes back; with the scope plugged in it gets only binary frames.
The Python client skips these messages and warns.

## Python

`python/h6022.py` receives the samples over WebSocket as numpy arrays. See
`python/example_plot.py`.

## Repository layout

```
crates/
  h6022-usb      firmware loading, vendor commands, EEPROM, bulk streaming
  h6022-core     trigger, time base, auto/normal/single/roll modes, simulator
  h6022-dsp      measurements, FFT, filters, math channels
  h6022-decode   serial decoders, pulse analysis, pattern search
  h6022-record   recording to CSV, NumPy, WAV
  h6022-server   MCP and WebSocket server
  h6022-view     display logic shared by the views
  h6022-cli      command-line tool
  h6022-app      desktop app (Tauri)
ui/              Svelte interface
firmware/        FX2LP firmware (C, SDCC)
python/          Python client
```

## Issues and discussions

Choose the channel that matches your request. Each one has a form that asks for the details we
need.

### Issues: confirmed problems and concrete requests

| Category | Use it when | Label |
|---|---|---|
| [Bug report](https://github.com/adapt-to-it/hantek-oscilloscope/issues/new?template=1-bug.yml) | A feature gives a wrong result or behaves unexpectedly | `bug` |
| [Crash or freeze](https://github.com/adapt-to-it/hantek-oscilloscope/issues/new?template=2-crash.yml) | The app or the CLI closes, freezes or loses the device | `crash` |
| [Feature request](https://github.com/adapt-to-it/hantek-oscilloscope/issues/new?template=3-feature.yml) | You want a new function or an improvement | `enhancement` |
| [Protocol decoder request](https://github.com/adapt-to-it/hantek-oscilloscope/issues/new?template=4-decoder.yml) | You want a new serial decoder or a decoder option | `decoder` |
| [New device support](https://github.com/adapt-to-it/hantek-oscilloscope/issues/new?template=5-new-device.yml) | You want support for another Hantek model | `device-support` |
| [Platform test report](https://github.com/adapt-to-it/hantek-oscilloscope/issues/new?template=6-platform-report.yml) | You tried the software on Windows, Linux or a new macOS version | `platform-report` |
| [Documentation or translation](https://github.com/adapt-to-it/hantek-oscilloscope/issues/new?template=7-docs.yml) | A text, an explanation or a translation is wrong or missing | `documentation` |

Before you open an issue, search the
[existing issues](https://github.com/adapt-to-it/hantek-oscilloscope/issues?q=is%3Aissue). If
one already describes your problem, add your details there.

### Discussions: questions, ideas and projects

| Category | Use it when |
|---|---|
| [Q&A](https://github.com/adapt-to-it/hantek-oscilloscope/discussions/categories/q-a) | You need help with installation, drivers, settings or measurements |
| [Ideas](https://github.com/adapt-to-it/hantek-oscilloscope/discussions/categories/ideas) | You have an idea that is not yet a concrete feature request |
| [Show and tell](https://github.com/adapt-to-it/hantek-oscilloscope/discussions/categories/show-and-tell) | You want to share a project, a measurement, a script or a hardware mod |
| [Polls](https://github.com/adapt-to-it/hantek-oscilloscope/discussions/categories/polls) | The maintainers ask the community to choose between options |
| [Announcements](https://github.com/adapt-to-it/hantek-oscilloscope/discussions/categories/announcements) | The maintainers publish releases and news |

### Security

Report vulnerabilities privately through a
[security advisory](https://github.com/adapt-to-it/hantek-oscilloscope/security/advisories/new).
Do not open a public issue.

### How we handle requests

1. Every new issue receives the `needs-triage` label.
2. A maintainer reproduces the problem and replaces the label with `confirmed`, or with
   `needs-info` if details are missing. An issue in `needs-info` for 30 days without an answer
   is closed.
3. A request that the hardware cannot satisfy receives `hardware-limit` and is closed with an
   explanation. The 6022BE has 2 analog channels, 8 bit, 20 MHz and no hardware trigger.
4. Labels `platform: windows`, `platform: linux` and `platform: macos` mark problems that occur
   on one system only.
5. Issues with `good first issue` or `help wanted` are open to contributors.

## Releases

The workflows do not run on every push. GitHub Actions runs only when you publish a release.
To publish one, run this command from an up-to-date `main` branch:

```bash
scripts/release.sh 0.2.0
```

The script updates the version in `Cargo.toml`, `tauri.conf.json` and `ui/package.json`,
commits, creates the `v0.2.0` tag and pushes it. The tag starts the Release workflow:

1. It checks that the tag matches the version in `tauri.conf.json`.
2. It runs the tests on macOS, Windows and Linux. If one fails, the release stops.
3. It builds the installers and the CLI and attaches them to a GitHub Release.

To run only the tests without a release, open **Actions → CI → Run workflow**. A version with a
suffix, such as `0.2.0-beta.1`, becomes a pre-release.

The macOS build is ad-hoc signed by default. To sign it with a Developer ID certificate and
notarize the app and the `.dmg`, add these repository secrets: `APPLE_CERTIFICATE` (base64 `.p12`),
`APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`
(app-specific password) and `APPLE_TEAM_ID`.

## License

The Rust code and the interface are licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.

The firmware in `firmware/` derives from
[Ho-Ro/Hantek6022API](https://github.com/Ho-Ro/Hantek6022API) and
[fx2lib](https://github.com/djmuhlestein/fx2lib), and keeps its LGPL-2.1-or-later license.
See [firmware/README.md](firmware/README.md).

## Disclaimer

This project is not affiliated with or endorsed by Hantek. Hantek is a trademark of its owner.
