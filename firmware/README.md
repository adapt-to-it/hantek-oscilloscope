# Firmware

This folder contains the Cypress FX2LP firmware that the host loads into the Hantek 6022BE and
6022BL at every connection.

- `dso6022be/` derives from the `Firmware/DSO6022BE` folder of
  [Ho-Ro/Hantek6022API](https://github.com/Ho-Ro/Hantek6022API). `UPSTREAM_COMMIT` records the
  upstream commit. Copyright (C) 2009 Ubixum, Inc., (C) 2015 Jochen Hoenicke, and later
  contributors.
- `dso6022bl/` derives from the `Firmware/DSO6022BL` folder of the same repository and commit.
  It compiles the code of `dso6022be/` (`scope6022.inc`, `waveforms.inc`, `descriptor.inc`)
  with the 6022BL pin assignments: voltage range relays on port A, AC/DC coupling of CH1 on
  PE1 and PE3, calibration output on PC2, PA7 high for the analog mode. The USB product ID is
  0x602A.
- `fx2lib/` is [fx2lib](https://github.com/djmuhlestein/fx2lib), Copyright (C) Ubixum, Inc.

Both are licensed under the GNU Lesser General Public License, version 2.1 or later. See
`fx2lib/COPYING` and `fx2lib/COPYING.LESSER`. The MIT/Apache-2.0 license of the rest of the
repository does not apply to this folder.

The Rust driver embeds `dso6022be/dso6022be-firmware.hex` and `dso6022bl/dso6022bl-firmware.hex`
as separate binaries and sends the one for the connected model. To rebuild the firmware, install
SDCC and run `make` in `dso6022be/` and in `dso6022bl/`. A change to the shared files in
`dso6022be/` needs both.

## Changes from upstream

- Version 3.00 (`bcdDevice` 0x0300).
- Request 0xe7 (IN, 4 bytes) returns the version and the capability bits.
- Request 0xe8 (IN, 2 bytes) returns how many times the endpoint FIFO became full since
  sampling started. A full FIFO means lost samples. Requests 0xe7 and 0xe8 do not stop sampling.
- The 640 kS/s waveform (id 164) now runs the GPIF at 48 MHz. Upstream ran it at 30 MHz,
  so it sampled at 400 kS/s.
