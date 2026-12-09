//! Parametri e risultati degli strumenti MCP. Tensioni in volt, tempi in secondi, frequenze in Hz.
//! I canali si indicano con 1 o 2.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CouplingName {
    Dc,
    Ac,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ModeName {
    Auto,
    Normal,
    Single,
    Roll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SlopeName {
    Rising,
    Falling,
    Either,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LogicOpName {
    And,
    Or,
}

/// Condition of one channel in the logic trigger: an edge, a level relative to the threshold, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CondName {
    Rising,
    Falling,
    Either,
    High,
    Low,
    Ignore,
}

/// Logic trigger: one condition per channel, combined with `op`.
/// The source channel uses `trigger_level_v`, the other one `other_level_v`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LogicTrigger {
    pub op: LogicOpName,
    pub ch1: CondName,
    pub ch2: CondName,
    pub other_level_v: f32,
}

/// A → B trigger: edge A on the source channel at `trigger_level_v`, then the first edge B
/// on the other channel at `other_level_v` that arrives at least `delay_s` seconds after A.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SequenceTrigger {
    pub slope_a: SlopeName,
    pub slope_b: SlopeName,
    pub other_level_v: f32,
    pub delay_s: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WindowName {
    Rectangular,
    Hann,
    Hamming,
    BlackmanHarris,
    FlatTop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FormatName {
    Csv,
    Npy,
    Wav,
}

/// Full engine configuration, as a client sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigView {
    /// Actual sample rate.
    pub sample_rate_hz: f64,
    /// 1 or 2 acquired channels.
    pub channels: u8,
    /// Range per channel: 5, 2.5, 1 or 0.5 (±V).
    pub range_v: [f32; 2],
    pub coupling: [CouplingName; 2],
    /// Probe attenuation: 1 or 10.
    pub probe: [f32; 2],
    pub mode: ModeName,
    /// Samples per channel in each frame.
    pub record_length: usize,
    /// Fraction 0..1 of the frame before the trigger.
    pub pretrigger: f32,
    pub trigger_source: u8,
    /// "edge", "pulse_width", "runt", "window", "timeout", "pattern", "logic" or "sequence".
    pub trigger_kind: String,
    /// Only for the "edge" and "timeout" triggers.
    pub trigger_slope: Option<SlopeName>,
    /// Only for the "logic" trigger.
    pub trigger_logic: Option<LogicTrigger>,
    /// Only for the "sequence" trigger.
    pub trigger_sequence: Option<SequenceTrigger>,
    pub trigger_level_v: f32,
    pub trigger_hysteresis_v: f32,
    pub trigger_holdoff_s: f64,
    /// Present above 45 MB/s: the stream arrives in segments and a record longer than one
    /// segment produces no frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// Partial change: omitted fields stay unchanged.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigPatch {
    /// Desired rate; the device uses the closest available one.
    pub sample_rate_hz: Option<f64>,
    /// 1 or 2.
    pub channels: Option<u8>,
    /// Range of channel 1 in volts: 5, 2.5, 1 or 0.5.
    pub range1_v: Option<f32>,
    /// Range of channel 2 in volts: 5, 2.5, 1 or 0.5.
    pub range2_v: Option<f32>,
    /// Coupling of channel 1.
    pub coupling1: Option<CouplingName>,
    /// Coupling of channel 2.
    pub coupling2: Option<CouplingName>,
    /// Probe attenuation on channel 1: 1 or 10.
    pub probe1: Option<f32>,
    /// Probe attenuation on channel 2: 1 or 10.
    pub probe2: Option<f32>,
    /// auto: frames even without a trigger; normal: only triggered frames; single: one frame with
    /// trigger, then stop; roll: no trigger, continuous scrolling.
    pub mode: Option<ModeName>,
    /// Samples per channel in each frame, from 16 to 16777216. Window = samples / rate.
    pub record_length: Option<usize>,
    /// Fraction of the frame before the trigger point, from 0 to 1.
    pub pretrigger: Option<f32>,
    /// 1 or 2.
    pub trigger_source: Option<u8>,
    /// Sets an edge trigger with this slope.
    /// `trigger_slope`, `trigger_logic` and `trigger_sequence` are mutually exclusive.
    pub trigger_slope: Option<SlopeName>,
    /// Sets a logic trigger. Needs two channels. JSON object, for example
    /// {"op":"and","ch1":"rising","ch2":"high","other_level_v":1.5}: op and or or; ch1 and ch2
    /// rising, falling, either, high, low or ignore. The source channel uses `trigger_level_v`,
    /// the other one `other_level_v`.
    pub trigger_logic: Option<LogicTrigger>,
    /// Sets an A → B trigger. Needs two channels. JSON object, for example
    /// {"slope_a":"rising","slope_b":"falling","other_level_v":1.5,"delay_s":0.001}: edge A
    /// on the source channel, then the first edge B on the other channel at least `delay_s` later.
    pub trigger_sequence: Option<SequenceTrigger>,
    /// Trigger threshold in volts, on the source channel.
    pub trigger_level_v: Option<f32>,
    /// Hysteresis in volts around the threshold, against false triggers from noise.
    pub trigger_hysteresis_v: Option<f32>,
    /// Minimum time between two triggers, in seconds.
    pub trigger_holdoff_s: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordingView {
    pub path: String,
    pub format: FormatName,
    pub frames: u64,
    pub running: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StatusView {
    /// "hardware" or "simulator".
    pub source: String,
    /// "running", "armed" or "stopped".
    pub state: String,
    pub frames: u64,
    pub triggers: u64,
    pub samples: u64,
    pub sample_rate_measured_hz: f64,
    /// Stream interruptions since the start.
    pub segments: u64,
    /// Samples of the last continuous segment; 0 if the stream was never interrupted.
    pub last_segment_samples: u64,
    /// Triggers discarded because the record spanned an interruption.
    pub triggers_cut: u64,
    /// True while the server sleeps without clients (`serve --idle-after`): the USB stream is
    /// stopped and restarts on this call.
    #[serde(default)]
    pub idle: bool,
    /// "connected" or "missing": `missing` while the Hantek is not plugged in. The server keeps
    /// looking for it and resumes by itself.
    pub device: String,
    /// Present when the segments are shorter than the record: the engine publishes no frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    pub config: ConfigView,
    pub recording: Option<RecordingView>,
    /// For example "ws://127.0.0.1:6022/ws". Messages in f32 volts (`H6022WS1`); with
    /// `?format=u8` 8-bit ADC codes plus the scale per channel (`H6022WS2`), a quarter of the
    /// bytes with the same volts after decoding. `?max_fps=` limits frames per second.
    pub websocket_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CaptureParams {
    /// Maximum wait for the trigger. Default 5 s, maximum 60 s.
    pub timeout_s: Option<f64>,
    /// Min/max points per channel in the response. Default 500, maximum 5000.
    pub points: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotParams {
    /// Min/max points per channel. Default 500, maximum 5000.
    pub points: Option<usize>,
}

/// A trace reduced to `points` min/max pairs over equal time intervals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TraceView {
    pub channel: u8,
    pub min_v: Vec<f32>,
    pub max_v: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FrameView {
    pub sequence: u64,
    pub triggered: bool,
    pub sample_rate_hz: f64,
    pub record_length: usize,
    /// Time of the first and last sample relative to the trigger.
    pub t_start_s: f64,
    pub t_end_s: f64,
    pub points: usize,
    pub channels: Vec<TraceView>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeasureParams {
    /// Frames to average. Default 1, maximum 50.
    pub frames: Option<u32>,
    /// Maximum wait for all frames. Default 5 s, maximum 60 s.
    pub timeout_s: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelMeasures {
    pub channel: u8,
    pub vpp: f32,
    pub vmax: f32,
    pub vmin: f32,
    pub vmean: f32,
    pub vrms: f32,
    pub vac_rms: f32,
    pub vtop: f32,
    pub vbase: f32,
    pub vamp: f32,
    pub frequency_hz: Option<f64>,
    pub period_s: Option<f64>,
    /// Percent 0..100.
    pub duty_pct: Option<f64>,
    pub pulse_width_pos_s: Option<f64>,
    pub pulse_width_neg_s: Option<f64>,
    pub rise_s: Option<f64>,
    pub fall_s: Option<f64>,
    pub overshoot_pct: Option<f32>,
    pub preshoot_pct: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeasureView {
    pub frames: u32,
    pub channels: Vec<ChannelMeasures>,
    /// Phase offset of CH2 relative to CH1, positive if CH2 lags.
    pub phase_deg: Option<f64>,
    pub delay_s: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpectrumParams {
    /// 1 or 2.
    pub channel: u8,
    /// Default flat_top.
    pub window: Option<WindowName>,
    /// Number of peaks. Default 10, maximum 50.
    pub peaks: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PeakView {
    pub frequency_hz: f64,
    pub vrms: f32,
    pub dbv: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpectrumView {
    pub channel: u8,
    pub window: WindowName,
    /// Width of one bin.
    pub bin_hz: f64,
    pub peaks: Vec<PeakView>,
    /// Harmonic distortion relative to the highest peak.
    pub thd_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordParams {
    /// Absolute path, or relative to the ~/h6022-recordings folder.
    pub path: String,
    /// Default from the path extension.
    pub format: Option<FormatName>,
    /// Stops by itself after this many frames.
    pub max_frames: Option<u64>,
    /// Stops by itself after this many seconds.
    pub max_seconds: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordSummaryView {
    pub path: String,
    pub format: FormatName,
    pub frames: u64,
    pub channels: u8,
    pub sample_rate_hz: f64,
    pub samples_per_channel: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AnalyzeParams {
    /// 1 or 2.
    pub channel: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SignalKind {
    /// Constant level.
    Dc,
    /// Noise only, no edges.
    Noise,
    /// Square wave with duty between 45 and 55 %.
    Square,
    /// Rectangular wave with another duty.
    Pwm,
    Sine,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AnalysisView {
    pub channel: u8,
    pub kind: SignalKind,
    /// A sentence in English, for example "Square wave 1.00 kHz, 0.00–3.15 V, duty 50 %".
    pub summary: String,
    /// Timebase that shows about 3 periods.
    pub suggested_time_per_div_s: Option<f64>,
    /// Smallest range that contains the signal.
    pub suggested_range_v: f32,
    pub measures: ChannelMeasures,
    pub thd_pct: Option<f64>,
}
