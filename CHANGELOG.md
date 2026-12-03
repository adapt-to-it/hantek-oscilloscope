# Changelog

Changes in each release of Hantek Oscilloscope. The installers are on the
[Releases](https://github.com/adapt-to-it/hantek-oscilloscope/releases) page.

## Unreleased

### Added
- `h6022 mcp-proxy`: a stdio MCP server for Claude Code that is never marked as failed when the
  app is not running yet. It lists the tools itself, attaches to a running app or `h6022 serve`,
  or starts `h6022 serve` on the first tool call, and stops it on exit. Register it with
  `claude mcp add h6022 -- h6022 mcp-proxy`.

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
