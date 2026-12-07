//! Parametri e risultati degli strumenti MCP dei decoder. Tempi in secondi, tensioni in volt.
//! I canali si indicano con 1 o 2.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParityName {
    None,
    Even,
    Odd,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DecodeParams {
    /// uart, i2c, can, onewire, manchester, pwm, servo, ir_nec or ir_rc5.
    pub protocol: String,
    /// 1 or 2. For i2c this is SCL; SDA is the other channel, which needs the two-channel mode.
    pub channel: u8,
    /// Threshold in volts; omitted: automatic threshold.
    pub threshold_v: Option<f32>,
    /// uart: speed in baud; omitted: automatic estimate.
    pub baud: Option<f64>,
    /// uart: data bits, from 5 to 9. Default 8.
    pub data_bits: Option<u8>,
    /// uart: parity. Default none.
    pub parity: Option<ParityName>,
    /// uart: stop bits, 1, 1.5 or 2. Default 1.
    pub stop_bits: Option<f32>,
    /// uart and can: inverted line. Default false.
    pub inverted: Option<bool>,
    /// can: speed in bits per second, required.
    pub bitrate: Option<f64>,
    /// manchester: bit period in seconds; omitted: automatic estimate.
    pub bit_period_s: Option<f64>,
    /// manchester: IEEE convention. Default true.
    pub ieee: Option<bool>,
    /// Maximum number of annotations returned, from 1 to 5000. Default 200.
    pub max_annotations: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AnnotationView {
    pub start_s: f64,
    pub end_s: f64,
    /// Short category: data, start, stop, address, ack, nack, error and others.
    pub kind: String,
    /// Text to show, for example "0x41 'A'".
    pub text: String,
    /// Numeric value, if any.
    pub value: Option<u64>,
    /// True for framing, parity, CRC or timing errors.
    pub error: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DecodeView {
    pub protocol: String,
    pub channel: u8,
    pub annotations: Vec<AnnotationView>,
    /// True if there are more annotations than `max_annotations`.
    pub truncated: bool,
    /// English summary of the decoded bytes and the errors.
    pub summary: String,
    /// Decoded \"data\" bytes, so clients can translate the summary.
    #[serde(default)]
    pub byte_count: usize,
    /// Error annotations.
    #[serde(default)]
    pub error_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelParams {
    /// 1 or 2.
    pub channel: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClassificationView {
    /// Class in lowercase: dc, noise, analog, clock, pwm, serial, burst, other.
    pub class: String,
    /// 0..1, how well the criteria are met.
    pub confidence: f32,
    /// A sentence in English with the key numbers.
    pub summary: String,
    /// Stable identifier of the sentence: dc, noise, analog_slow, analog_thd, clock, pwm, serial, burst, other.
    #[serde(default)]
    pub code: String,
    /// Numbers of the sentence by name, so clients can translate it.
    #[serde(default)]
    pub params: std::collections::BTreeMap<String, f64>,
    /// Estimated baud, for serial signals.
    pub baud_estimate: Option<f64>,
    /// Suggested decoders, for example uart or manchester.
    pub suggested_decoders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SegmentsParams {
    /// 1 or 2.
    pub channel: u8,
    /// Minimum pause in seconds that separates two packets; omitted: automatic estimate.
    pub min_gap_s: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SegmentView {
    pub start_s: f64,
    pub end_s: f64,
    pub transitions: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SegmentsView {
    pub segments: Vec<SegmentView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PatternParams {
    /// 1 or 2.
    pub channel: u8,
    /// Start of the sample in seconds, within the frame.
    pub start_s: f64,
    /// End of the sample in seconds, within the frame.
    pub end_s: f64,
    /// Minimum correlation between -1 and 1. Default 0.8.
    pub min_score: Option<f32>,
    /// Maximum number of matches, from 1 to 200. Default 20.
    pub max_matches: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MatchView {
    pub time_s: f64,
    /// Normalized correlation between -1 and 1.
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MatchesView {
    pub matches: Vec<MatchView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormatName {
    Vcd,
    Sr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportParams {
    /// Absolute path, or relative to the ~/h6022-recordings folder.
    pub path: String,
    /// vcd or sr. Decoder annotations go only into the vcd.
    pub format: ExportFormatName,
    /// Decoder to include as annotations in the vcd; same fields as `decode`.
    pub decode: Option<DecodeParams>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportView {
    pub path: String,
    pub bytes: u64,
}
