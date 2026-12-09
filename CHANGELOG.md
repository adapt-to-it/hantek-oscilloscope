# Changelog

Changes in each release of Hantek Oscilloscope. The installers are on the
[Releases](https://github.com/adapt-to-it/hantek-oscilloscope/releases) page.

## 0.2.16

### Changed
- `h6022 serve` starts without the oscilloscope and survives unplugging it. It keeps its ports
  open, looks for the scope every half second and resumes by itself when it is plugged in.
  `/health` and `device_status` report `"device": "missing"` while it is absent, and the app shows
  "No Hantek connected" on the device chip. `device_status` also warns, and `snapshot` and the
  other tools that need a frame fail at once instead of waiting.
- `/ws` sends the text message `{"device":"missing"}` while the scope is absent, at connect or
  when it is unplugged, and `{"device":"connected"}` when it comes back. With the scope plugged
  in from the start a client gets only binary frames, as before. The Python `frames()` skips
  these messages and warns.
- `LinkStatus` carries `device`. The link protocol stays at version 1: an older app ignores the
  field, and an older server, which omits it, counts as connected.

### Fixed
- The installers' copyright field holds the owner, `Copyright (c) 2026 Marco Abbattista`,
  instead of the license expression. It shows in the macOS About window and in the installer
  metadata.

## 0.2.15

### Changed
- Less CPU with an edge trigger. The rising, falling and either-edge triggers now scan the raw
  8-bit samples instead of converting each one to volts, and skip quickly over the samples that
  cannot cross the level. With a rising edge the acquisition engine uses about 38% less CPU on a
  32-bit ARM board (#37); with either edge the trigger is about 7 times faster (#38). The other
  trigger types are unchanged.

## 0.2.14

### Added
- `h6022 serve --idle-after <seconds>`: a server left on all the time stops the USB stream after
  that many seconds without clients and uses no CPU. The first client starts it again within a
  second: an app or a `/ws` connection, an MCP call or `h6022 tool`, a recording in progress.
  `/health` and `device_status` report `"idle": true` while it sleeps, and the app shows "Waking
  up…" on the device chip. The default, 0, never sleeps (#31).
- Command-line tool for 32-bit ARM Linux (`armv7-unknown-linux-gnueabihf`), for Orange Pi,
  Raspberry Pi 2/3 and similar boards. It needs glibc 2.35 or later, for example Raspberry Pi OS
  Bookworm (#32).

### Fixed
- Android app: on Android 17 a server on the local network (`h6022 serve --lan`) showed "server
  unreachable" even though it answered from other devices, because Android 17 blocks the local
  network until the app has the new "Nearby devices" permission. The app now declares it and asks
  for it when connecting to a remote server (not for 127.0.0.1 or for the USB port). If it is
  refused, the connect screen says so instead of "server unreachable".

## 0.2.13

### Added
- Android app: the oscilloscope on the phone's USB port (OTG). The "Oscilloscope on the USB port"
  button on the connect screen asks Android for access, loads the firmware and starts the
  capture on the phone itself, with no computer in between. Android asks for access twice the
  first time, before and after the firmware is loaded. A USB-C hub with a video output can keep
  dropping the device every few seconds: a plain OTG adapter is stable.

### Changed
- Android app: lighter display. The trace is refreshed 30 times a second instead of 60, stops
  while the app is in the background and travels in a frame half the size. On the test phone the
  app uses about half the CPU it used before; the desktop app keeps 60 frames a second.

### Fixed
- Android app: after a reload of the page the trace no longer stays on "Waiting for data".
- Android app: a USB access dialog closed without an answer no longer leaves the connect button
  stuck on "Connecting".

## 0.2.12

### Added
- Memory depth in the Horizontal section: Auto, 100k or 10k samples per channel in a frame. Below
  Auto the sample rate drops at the long timebases and frames get smaller, for a remote
  oscilloscope on a slow link or a small machine; the short timebases keep the full rate. The
  limit also applies when the app connects to an `h6022 serve`, and the choice is kept across
  restarts (#29, part of #24).

### Changed
- Remote link: the app confirms the frames it receives, and `h6022 serve` keeps at most two
  unconfirmed frames in flight. On a slow link the frame rate drops instead of the delay growing
  in the network buffers. An older app or server works as before (#28, part of #24).

## 0.2.11

### Added
- Android app, in testing: an APK on the Releases page for arm64, armv7 and x86_64 phones and
  tablets. It connects to an `h6022 serve --lan` on another computer of the local network; the
  oscilloscope on the phone's USB port (OTG) is not supported yet. The phone layout has a connect
  screen, quick adjust for timebase, V/div and trigger, measurements, the decoder, the spectrum
  and the recordings, bottom tabs in portrait and a side rail in landscape, and pinch on the trace
  for t/div and V/div. Files are saved in `Download/h6022-recordings`. In help mode a tap shows the
  help of a control without triggering it.

### Changed
- A remote recording download resumes on its own after a dropped connection, from the byte
  reached, up to 10 attempts; the bar shows the attempt in progress. A transfer that sends nothing
  for 30 s counts as dropped.
- The decoder settings are kept across restarts.

### Fixed
- Trigger with short windows (under about 50 us per window): frames are no longer lost as Auto
  frames without sync (#23).
- USB reading on ARM boards under Linux uses heap buffers: the mapped ones are not cached and made
  the USB thread the busiest one of `h6022 serve` (#26).
- The "Drag 1, 2 and T" hint no longer covers the CH2 trace on short plots.

## 0.2.10

### Added
- Hantek 6022BL, in testing (#17). The device is found with USB ID `04b4:602a` and gets its own
  firmware, built from the same source as the 6022BE one with the 6022BL pin assignments for
  the voltage ranges, AC/DC coupling and calibration output, as in Hantek6022API. `h6022 info`
  prints the model. The Linux udev rule covers the 6022BL. Oscilloscope mode only: the logic
  analyzer is not supported.

## 0.2.9

### Added
- `--host` and `--token` (or `H6022_HOST` and `H6022_TOKEN`) for `h6022 tool` and `h6022 mcp-proxy`,
  and the same variables for `info` and `measure`, to drive an `h6022 serve --lan` on another
  computer. `serve`, `bench`, `eeprom` and `measure --sim` ignore `H6022_HOST`. Part of #13.
- `h6022 tool` accepts the MCP tool names as written by agents (`device_status`) as well as
  `device-status`.

### Changed
- Everything the backend sends is in English: MCP tool descriptions and schema docs, server and
  error texts, decoder annotations. Signal classification returns a `code` with `params`, and
  decoding returns `byte_count` and `error_count`; the app translates them into its five
  languages. For MCP clients, `summary` is now English with a decimal point; the new fields are
  additive.

### Fixed
- Dragging the offset, trigger or cursor handles no longer selects the page text.
- Decoder labels that do not fit their block in the UI language are hidden instead of
  overflowing it.

## 0.2.8

### Added
- Remote device in the desktop app: **Connect remote…** links the app to an `h6022 serve --lan`
  on another computer of the local network (host, port, token). The trace, the controls and the
  measurements work as with a local device; frames travel as 8-bit codes over the new `/link`
  WebSocket. If the link drops, the app reconnects on its own. Part of #13.
- Remote recordings: REC on a remote device records on the server and then downloads the file
  into the Downloads folder of the computer running the app, with resume and a SHA-256 check.
  **Keep a copy on the device** leaves the file on the server too. The **Recordings on
  device** panel lists, downloads and deletes the files kept on the server (`/recordings`).
- Without `--sim` and without a device the app now starts with no source, instead of falling
  back to the simulator: the top bar offers Simulator, Retry USB and Connect remote.

### Changed
- In remote mode the app's MCP server is off: agents connect to the server's own MCP instead.

### Fixed
- Frames per second in the footer are averaged over 2 s, so a source whose counters arrive in
  bursts no longer alternates between 0 and twice the real rate.

## 0.2.7

### Changed
- Acquisition engine: samples stay as the 8-bit ADC codes from the device, with their
  calibration and probe scale, through the ring buffer and the frames. Volts are computed
  only where they are used (measurements, spectrum, recordings, MCP), and no longer in the
  thread that reads USB; the display and the decimated views find the min/max on the codes
  and convert two values per column. The conversion is lossless. The ring buffer takes a
  quarter of the memory (134 MB instead of 537 MB at the longest record with two channels),
  and copying a frame out of it at that length takes about 4 ms instead of 30 ms. Thanks to
  @universam1 for the analysis (#13).
- USB reading runs on its own thread, separate from trigger and frame processing: a pause in
  processing no longer stops the device's transfers from being re-queued. With injected
  pauses at 30 MS/s, the stream used to break at every pause over 70 ms; it now holds up to
  0.6 s.

### Added
- WebSocket `/ws?format=u8`: ADC codes plus the scale per channel (`H6022WS2`), 4× less data
  than f32 with the same volts after decoding. The default stays f32 (`H6022WS1`).
  `python/h6022.py` decodes both: `frames(fmt="u8")`.
- `h6022 serve --lan`: the MCP and WebSocket server can be reached from other computers on the
  local network, for example a Raspberry Pi with the oscilloscope and a PC with the agent.
  Clients on other computers send a token (`--token` or `H6022_TOKEN`). Their files stay
  inside `~/h6022-recordings`, up to a quota (`--quota-mb`, 2048 MB by default). Without
  `--lan` the server stays on `127.0.0.1`. Part of #13.
- Python client: `frames(..., token=...)` for a server started with a token.

### Fixed
- WebSocket `max_fps`: the limit now keeps a fixed schedule, so `max_fps=30` delivers about
  30 frames per second instead of about 22 when the engine's frame timing jitters.

### Security
- The server checks the `Host` and `Origin` headers on every route, `/ws` and `/health`
  included, and not only on `/mcp`: a website opened in a browser can no longer read the
  WebSocket stream through DNS rebinding.

## 0.2.6

### Fixed
- Settings changed through MCP or the CLI while the app is open now show up in the window:
  channels, V/div, trigger and acquisition mode follow the engine, and the display,
  measurements and spectrum use the same channels as the controls. Thanks to @universam1
  (#12).
- Recordings are shared between the app and MCP: one started by an agent shows REC in the
  window and can be stopped from either side, and a second one can no longer start while the
  first is running.
- Changing V/div or the offset in the window no longer resets a sample rate or record length
  set through MCP or the CLI; only a time/div change recomputes them.
- Run after Single keeps a trigger mode changed through MCP in the meantime.
- The trigger level marker uses the scale and color of the trigger source channel, so it sits
  on the right height when the source is CH2.

## 0.2.5

### Changed
- Acquisition engine: less CPU per sample in the three steps that run on every block from the
  device: splitting CH1 and CH2, converting to volts and the edge trigger. At 16 MSa/s with
  two channels (32 MB/s) the engine thread goes from about 18% to 2% of a core in the desktop
  app, the `h6022 serve` process from about 13% to 3%, and `h6022 bench` uses a quarter of the
  CPU. The data rate is unchanged: the USB link of the 6022BE still tops out at about 45 MB/s.

## 0.2.4

### Added
- `h6022 help`: the full reference of every command and option in a single output, generated
  from the command definitions; `h6022 help <command>` for one command.
- `h6022 mcp-proxy`: a stdio MCP server for Claude Code that is never marked as failed when the
  app is not running yet. It lists the tools itself, attaches to a running app or `h6022 serve`,
  or starts `h6022 serve` on the first tool call, and stops it on exit. Register it with
  `claude mcp add h6022 -- h6022 mcp-proxy`.
  Thanks to @universam1 ([#6](https://github.com/adapt-to-it/hantek-oscilloscope/pull/6)).
- `h6022 tool`: one command for each MCP tool, with the options taken from the same tool
  definitions, and JSON output. Agents with a shell get decoders, classification, pattern
  search, recording and live configuration from the CLI. It attaches to the running app or
  `h6022 serve`, or starts `h6022 serve` for the duration of the command.
- `h6022 measure --probe1 / --probe2`: probe attenuation, for example 10 with x10 probes.

### Changed
- Tool descriptions (MCP and `h6022 tool`): every `set_config` field and the recording limits
  are documented, including the JSON format of `trigger_logic` and `trigger_sequence`.
- MCP server: measurements, spectrum, analysis, decoders, `find_pattern`, export and the end
  of a recording run off the async threads. The server has two of them, shared with the
  display WebSocket: two long `measure` calls on 1M-sample records used to stall every other
  request for up to 650 ms, now 20 ms as at rest.
- Desktop app: starting and stopping a recording no longer runs on the window thread.
- `h6022 mcp-proxy` forwards tool calls in parallel: a long `measure` no longer holds back a
  `device_status` (2 s before, 7 ms now). `capture` with the app open streams the CSV instead of
  loading it into memory.
- `h6022 info`, `capture` and `measure` work while the app or `h6022 serve` is open: they go
  through the server instead of failing on the busy USB device, and restore its settings
  afterwards. `bench` and `eeprom` explain that the device is in use.
- `h6022 measure` in normal mode explains that no edge crossed the trigger level when no frame
  arrives, instead of a bare timeout.
- README: the MCP section becomes "Use with AI agents", with the CLI and MCP side by side.

### Fixed
- Desktop app: the Display section has the Persistence switch and the cursor controls (off,
  time, voltage, both, and the reference channel for voltage cursors). The display could draw
  both, but nothing turned them on. Thanks to @fsikeda
  ([#8](https://github.com/adapt-to-it/hantek-oscilloscope/issues/8)).
- Desktop app: traces no longer disappear at fast time bases (below about 5 µs/div at
  16 MSa/s). With fewer samples than display columns the line broke at every empty column;
  samples are now joined by straight segments.

## 0.2.3

### Fixed
- The app no longer freezes and uses far less CPU with long records (slow time bases, up to
  1 million samples per channel). Measurements, spectrum, XY, decoder, classification and export
  ran on the main thread, which also drives the window, and the UI called them on fixed timers
  that piled up. They now run on worker threads, and the UI never starts a request while the
  previous one is still running and waits longer when a request is slow.
- Spectrum: the window coefficients and the FFT plan are cached. A 2^19-point spectrum with the
  flat-top window takes 8.6 ms instead of 40 ms.
- Measurements: phase and delay reuse the edges found by the measurement of each channel instead of
  searching them again, and the quantization step no longer sorts every sample.
- Measurements and spectrum are not recomputed while the frame does not change (stopped, or Normal
  trigger with no event).
  Thanks to @universam1 ([#5](https://github.com/adapt-to-it/hantek-oscilloscope/pull/5)).

### Documentation
- README and website: on Linux x64 the desktop app (built from source), the CLI and the MCP server were tested with the device.

## 0.2.2

### Added
- German interface: all messages and the help texts of Explain mode (key `i`).
  The language selector now offers Italiano, English, Français, Español and Deutsch.
  Thanks to @universam1 ([#4](https://github.com/adapt-to-it/hantek-oscilloscope/pull/4)).

### Changed
- The Duty and Overshoot labels in the measurement cards are translated in every language.
  Italian keeps the English terms, as in Italian technical usage.

### Fixed
- Measurement cards: the CH2 header and the trend icon no longer overflow the card
  when a label is long. Long labels are truncated and show the full text on hover,
  and the cards are at least 300 px wide.

### Documentation
- New website page for Windows 10 and 11: download, WinUSB driver installation with Zadig,
  restoring the Hantek driver, FAQ.
- README and website: on Linux ARM64 the CLI and the MCP server were tested with the device.
  The protocol decoders and pattern recognition are not yet tested with real signals.
