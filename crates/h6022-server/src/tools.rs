//! Strumenti MCP. Ogni strumento è un metodo di `H6022Mcp` che lavora sullo stato condiviso.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use axum::http::request::Parts;
use h6022_core::{
    ChannelSamples, DeviceState, EngineConfig, EngineHandle, Frame, LogicCond, LogicOp, RunState,
    Slope, TriggerKind, TriggerMode,
};
use h6022_dsp::measure::{Measurements, delay_seconds, measure as measure_wave, phase_degrees};
use h6022_dsp::spectrum::spectrum as spectrum_of;
use h6022_dsp::{Waveform, Window};
use h6022_record::{Format, RecordLimit, RecordStatus, RecordSummary, Recorder};
use h6022_usb::{AcquisitionConfig, Channel, ChannelMode, Coupling, SampleRate, VoltageRange};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::Extensions;
use rmcp::{ErrorData, Json, ServerHandler, tool, tool_handler, tool_router};

use crate::AppState;
use crate::access::{self, RemoteAccess};
use crate::api::{
    AnalysisView, AnalyzeParams, CaptureParams, ChannelMeasures, CondName, ConfigPatch, ConfigView,
    CouplingName, FormatName, FrameView, LogicOpName, LogicTrigger, MeasureParams, MeasureView,
    ModeName, PeakView, RecordParams, RecordSummaryView, RecordingView, SequenceTrigger,
    SignalKind, SlopeName, SnapshotParams, SpectrumParams, SpectrumView, StatusView, TraceView,
    WindowName,
};

/// Attesa di `latest` quando non c'è un frame: copre il risveglio dello stream USB.
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct H6022Mcp {
    pub(crate) state: AppState,
    tool_router: ToolRouter<Self>,
}

impl H6022Mcp {
    pub fn new(state: AppState) -> H6022Mcp {
        H6022Mcp {
            state,
            tool_router: Self::tool_router() + Self::decode_router(),
        }
    }

    /// Definizioni degli strumenti senza motore, per il proxy stdio.
    pub fn tool_definitions() -> Vec<rmcp::model::Tool> {
        (Self::tool_router() + Self::decode_router()).list_all()
    }
}

#[tool_router(router = tool_router)]
impl H6022Mcp {
    #[tool(description = "Returns the device state, counters, configuration and recording.")]
    pub async fn device_status(&self, ext: Extensions) -> Result<Json<StatusView>, ErrorData> {
        Ok(Json(self.status(&ext)?))
    }

    #[tool(description = "Returns the engine's current configuration.")]
    pub async fn get_config(&self) -> Result<Json<ConfigView>, ErrorData> {
        Ok(Json(config_view(&self.state.engine.config())))
    }

    #[tool(
        description = "Changes the configuration; omitted fields stay unchanged. \
        Above 45 MB/s the response contains a warning: the record must fit in one continuous segment."
    )]
    pub async fn set_config(
        &self,
        params: Parameters<ConfigPatch>,
    ) -> Result<Json<ConfigView>, ErrorData> {
        let patch = params.0;
        let mut cfg = self.state.engine.config();
        let touches_ch2 =
            patch.range2_v.is_some() || patch.coupling2.is_some() || patch.probe2.is_some();

        if let Some(hz) = patch.sample_rate_hz {
            if !(hz.is_finite() && hz > 0.0) {
                return Err(invalid("sample_rate_hz must be positive"));
            }
            cfg.acquisition.sample_rate = SampleRate::nearest(hz);
        }
        if let Some(n) = patch.channels {
            cfg.acquisition.mode = channel_mode(n)?;
        }
        if let Some(v) = patch.range1_v {
            cfg.acquisition.range[0] = range_from_volts(v)?;
        }
        if let Some(v) = patch.range2_v {
            cfg.acquisition.range[1] = range_from_volts(v)?;
        }
        if let Some(c) = patch.coupling1 {
            cfg.acquisition.coupling[0] = coupling(c);
        }
        if let Some(c) = patch.coupling2 {
            cfg.acquisition.coupling[1] = coupling(c);
        }
        if let Some(p) = patch.probe1 {
            cfg.probe[0] = p;
        }
        if let Some(p) = patch.probe2 {
            cfg.probe[1] = p;
        }
        if let Some(m) = patch.mode {
            cfg.mode = trigger_mode(m);
        }
        if let Some(n) = patch.record_length {
            cfg.record_length = n;
        }
        if let Some(p) = patch.pretrigger {
            cfg.pretrigger = p;
        }
        if let Some(s) = patch.trigger_source {
            cfg.trigger.source = channel(s)?;
        }
        let kinds = [
            patch.trigger_slope.is_some(),
            patch.trigger_logic.is_some(),
            patch.trigger_sequence.is_some(),
        ];
        if kinds.iter().filter(|&&set| set).count() > 1 {
            return Err(invalid(
                "use only one of trigger_slope, trigger_logic and trigger_sequence",
            ));
        }
        if let Some(s) = patch.trigger_slope {
            cfg.trigger.kind = TriggerKind::Edge { slope: slope(s) };
        }
        if let Some(l) = patch.trigger_logic {
            cfg.trigger.kind = logic_kind(l)?;
        }
        if let Some(q) = patch.trigger_sequence {
            cfg.trigger.kind = sequence_kind(q)?;
        }
        if let Some(l) = patch.trigger_level_v {
            cfg.trigger.level = l;
        }
        if let Some(h) = patch.trigger_hysteresis_v {
            cfg.trigger.hysteresis = h;
        }
        if let Some(h) = patch.trigger_holdoff_s {
            cfg.trigger.holdoff = h;
        }
        if cfg.acquisition.mode == ChannelMode::Single
            && (touches_ch2 || cfg.trigger.source == Channel::Ch2)
        {
            return Err(invalid("CH2 is not active with a single channel"));
        }
        if cfg.acquisition.mode == ChannelMode::Single
            && matches!(
                cfg.trigger.kind,
                TriggerKind::Logic { .. } | TriggerKind::Sequence { .. }
            )
        {
            return Err(invalid("logic and sequence triggers need two channels"));
        }

        self.state
            .engine
            .set_config(cfg)
            .map_err(|e| invalid(e.to_string()))?;
        Ok(Json(config_view(&self.state.engine.config())))
    }

    #[tool(description = "Starts acquisition and returns the device state.")]
    pub async fn run(&self, ext: Extensions) -> Result<Json<StatusView>, ErrorData> {
        self.state.engine.run();
        Ok(Json(self.status(&ext)?))
    }

    #[tool(description = "Stops frame publishing and returns the device state.")]
    pub async fn stop(&self, ext: Extensions) -> Result<Json<StatusView>, ErrorData> {
        self.state.engine.pause();
        Ok(Json(self.status(&ext)?))
    }

    #[tool(
        description = "Waits for one triggered frame in single mode and returns the decimated trace."
    )]
    pub async fn capture(
        &self,
        params: Parameters<CaptureParams>,
    ) -> Result<Json<FrameView>, ErrorData> {
        let timeout = timeout_secs(params.0.timeout_s, 5.0)?;
        let points = points_of(params.0.points)?;
        let engine = &self.state.engine;
        let previous = engine.config().mode;
        let rx = engine.subscribe();
        self.set_mode(TriggerMode::Single)?;
        engine.run();

        let outcome = match tokio::task::spawn_blocking(move || wait_triggered(&rx, timeout)).await
        {
            Ok(Some(frame)) => Ok(frame),
            Ok(None) => Err(internal(format!(
                "no trigger within {} s",
                timeout.as_secs_f64()
            ))),
            Err(e) => Err(internal(e.to_string())),
        };
        let restored = self.restore(previous);
        let frame = outcome?;
        restored?;
        offload(move || Ok(frame_view(&frame, points)))
            .await
            .map(Json)
    }

    #[tool(description = "Returns the latest published frame as a decimated trace.")]
    pub async fn snapshot(
        &self,
        params: Parameters<SnapshotParams>,
    ) -> Result<Json<FrameView>, ErrorData> {
        let points = points_of(params.0.points)?;
        let frame = self.latest().await?;
        offload(move || Ok(frame_view(&frame, points)))
            .await
            .map(Json)
    }

    #[tool(
        description = "Averages the measurements over several consecutive frames for each channel."
    )]
    pub async fn measure(
        &self,
        params: Parameters<MeasureParams>,
    ) -> Result<Json<MeasureView>, ErrorData> {
        let n = frames_of(params.0.frames)?;
        let timeout = timeout_secs(params.0.timeout_s, 5.0)?;
        let rx = self.state.engine.subscribe();
        // Raccolta e calcolo fuori dai thread di tokio: con record lunghi le misure costano
        // centinaia di ms per frame.
        offload(move || {
            let frames = collect_frames(&rx, n, timeout);
            if frames.len() < n {
                return Err(internal(format!(
                    "only {} of {} frames within {} s",
                    frames.len(),
                    n,
                    timeout.as_secs_f64()
                )));
            }

            let last = Arc::clone(&frames[frames.len() - 1]);
            let mut per_channel: Vec<(u8, Vec<Measurements>)> = vec![(1, Vec::new())];
            if last.ch2.is_some() {
                per_channel.push((2, Vec::new()));
            }
            for frame in &frames {
                for (number, list) in per_channel.iter_mut() {
                    if let Some(wave) = wave_by_number(frame, *number) {
                        list.push(measure_wave(&wave));
                    }
                }
            }
            let channels = per_channel
                .iter()
                .map(|(number, list)| channel_measures(*number, list))
                .collect();
            let (phase_deg, delay_s) =
                match (last.ch1.volts(), last.ch2.as_ref().map(|c| c.volts())) {
                    (a, Some(b)) => (phase_degrees(&a, &b), delay_seconds(&a, &b)),
                    _ => (None, None),
                };
            Ok(MeasureView {
                frames: n as u32,
                channels,
                phase_deg,
                delay_s,
            })
        })
        .await
        .map(Json)
    }

    #[tool(
        description = "Computes the spectrum of a channel on the latest frame, with peaks and THD."
    )]
    pub async fn spectrum(
        &self,
        params: Parameters<SpectrumParams>,
    ) -> Result<Json<SpectrumView>, ErrorData> {
        let number = params.0.channel;
        let ch = channel(number)?;
        let window = params.0.window.unwrap_or(WindowName::FlatTop);
        let peaks_n = peaks_of(params.0.peaks)?;
        let frame = self.latest().await?;
        offload(move || {
            let wave = &wave_of(&frame, ch)?;
            let sp = spectrum_of(wave, window_of(window));
            let peaks: Vec<PeakView> = sp
                .peaks(peaks_n)
                .into_iter()
                .map(|pk| PeakView {
                    frequency_hz: pk.frequency,
                    vrms: pk.vrms,
                    dbv: dbv(pk.vrms),
                })
                .collect();
            let thd_pct = peaks.first().and_then(|pk| sp.thd_pct(pk.frequency_hz));
            Ok(SpectrumView {
                channel: number,
                window,
                bin_hz: sp.bin_hz,
                peaks,
                thd_pct,
            })
        })
        .await
        .map(Json)
    }

    #[tool(description = "Starts recording frames to disk as csv, npy or wav.")]
    pub async fn start_recording(
        &self,
        params: Parameters<RecordParams>,
    ) -> Result<Json<RecordingView>, ErrorData> {
        let mut slot = self.recorder()?;
        begin_recording(
            &mut slot,
            &self.state.engine,
            params.0,
            self.state.remote.as_deref(),
        )
        .map(Json)
    }

    #[tool(description = "Stops the running recording and returns the summary.")]
    pub async fn stop_recording(&self) -> Result<Json<RecordSummaryView>, ErrorData> {
        let taken = self.recorder()?.take();
        let recorder = taken.ok_or_else(|| invalid("no recording is active"))?;
        // Lo stop aspetta il thread di scrittura e svuota i buffer su disco.
        let summary = offload(move || recorder.stop().map_err(|e| internal(e.to_string()))).await?;
        Ok(Json(record_summary_view(summary)))
    }

    #[tool(
        description = "Classifies the signal of a channel on the latest frame and suggests timebase and range."
    )]
    pub async fn analyze_signal(
        &self,
        params: Parameters<AnalyzeParams>,
    ) -> Result<Json<AnalysisView>, ErrorData> {
        let number = params.0.channel;
        let ch = channel(number)?;
        let frame = self.latest().await?;
        offload(move || {
            let wave = &wave_of(&frame, ch)?;
            let m = measure_wave(wave);
            let thd = m
                .frequency
                .and_then(|f| spectrum_of(wave, Window::FlatTop).thd_pct(f));
            let kind = classify(&m, thd);
            let probe = frame.config.probe[usize::from(number - 1)];
            Ok(AnalysisView {
                channel: number,
                kind,
                summary: describe(kind, &m),
                suggested_time_per_div_s: m.period.map(|p| 0.3 * p),
                suggested_range_v: suggested_range(&m, probe),
                measures: channel_measures(number, std::slice::from_ref(&m)),
                thd_pct: thd,
            })
        })
        .await
        .map(Json)
    }
}

impl H6022Mcp {
    /// `ext` porta la richiesta HTTP: serve a comporre `websocket_url` con l'indirizzo che il
    /// client ha usato, perché in modalità LAN il server ascolta su 0.0.0.0.
    fn status(&self, ext: &Extensions) -> Result<StatusView, ErrorData> {
        let engine = &self.state.engine;
        let stats = engine.stats();
        let state = match engine.state() {
            RunState::Running => "running",
            RunState::Armed => "armed",
            RunState::Stopped => "stopped",
        };
        let guard = self.recorder()?;
        let recording = guard.as_ref().map(|r| recording_view(r.status()));
        let record = engine.config().record_length as u64;
        let short = stats.last_segment_samples;
        let idle = engine.is_idle();
        let device = engine.device_state();
        let warning = if device == DeviceState::Missing {
            Some(
                "no Hantek 6022 is connected: the server keeps looking for it and resumes when \
                 it is plugged in"
                    .to_string(),
            )
        } else if idle {
            Some(
                "server inattivo senza client (serve --idle-after): questa chiamata riavvia lo \
                 stream USB, i frame tornano entro un secondo"
                    .to_string(),
            )
        } else {
            (short > 0 && record > short).then(|| {
                format!(
                    "record di {record} campioni più lungo dei segmenti continui ({short}): \
                     il motore non pubblica frame; riduci record_length sotto {short}"
                )
            })
        };
        Ok(StatusView {
            source: self.state.source.to_string(),
            state: state.to_string(),
            frames: stats.frames,
            triggers: stats.triggers,
            samples: stats.samples,
            sample_rate_measured_hz: stats.sample_rate_measured,
            segments: stats.segments,
            last_segment_samples: short,
            triggers_cut: stats.triggers_cut,
            idle,
            device: device.as_str().to_string(),
            warning,
            config: config_view(&engine.config()),
            recording,
            websocket_url: websocket_url(self.state.addr, ext),
        })
    }

    /// Ultimo frame. Se non ce n'è, per esempio con il server che si riattiva, attende il
    /// prossimo per `FIRST_FRAME_WAIT`.
    pub(crate) async fn latest(&self) -> Result<Arc<Frame>, ErrorData> {
        let engine = &self.state.engine;
        if let Some(frame) = engine.latest_frame() {
            return Ok(frame);
        }
        if engine.device_state() == DeviceState::Missing {
            return Err(internal("no Hantek 6022 is connected"));
        }
        let awake = engine.hold();
        let rx = engine.subscribe();
        if let Some(frame) = engine.latest_frame() {
            return Ok(frame);
        }
        tokio::task::spawn_blocking(move || {
            let _awake = awake;
            rx.recv_timeout(FIRST_FRAME_WAIT).ok()
        })
        .await
        .ok()
        .flatten()
        .ok_or_else(|| internal("no frame available"))
    }

    fn recorder(&self) -> Result<MutexGuard<'_, Option<Recorder>>, ErrorData> {
        self.state
            .recorder
            .lock()
            .map_err(|_| internal("recording not available"))
    }

    fn set_mode(&self, mode: TriggerMode) -> Result<(), ErrorData> {
        let engine = &self.state.engine;
        let mut cfg = engine.config();
        cfg.mode = mode;
        engine.set_config(cfg).map_err(|e| internal(e.to_string()))
    }

    /// Ripristina il modo di trigger; con un modo diverso da Single riprende l'acquisizione.
    fn restore(&self, previous: TriggerMode) -> Result<(), ErrorData> {
        self.set_mode(previous)?;
        if previous != TriggerMode::Single {
            self.state.engine.run();
        }
        Ok(())
    }
}

/// URL del WebSocket per il client: l'`Host` della richiesta, se c'è (il server l'ha già
/// validato), altrimenti l'indirizzo di ascolto.
fn websocket_url(addr: SocketAddr, ext: &Extensions) -> String {
    let host = ext
        .get::<Parts>()
        .and_then(|parts| parts.headers.get(axum::http::header::HOST))
        .and_then(|h| h.to_str().ok())
        .map_or_else(|| addr.to_string(), str::to_owned);
    format!("ws://{host}/ws")
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for H6022Mcp {}

pub(crate) fn invalid(msg: impl Into<String>) -> ErrorData {
    ErrorData::invalid_params(msg.into(), None)
}

pub(crate) fn internal(msg: impl Into<String>) -> ErrorData {
    ErrorData::internal_error(msg.into(), None)
}

pub(crate) fn channel(number: u8) -> Result<Channel, ErrorData> {
    match number {
        1 => Ok(Channel::Ch1),
        2 => Ok(Channel::Ch2),
        _ => Err(invalid("invalid channel: use 1 or 2")),
    }
}

fn channel_mode(channels: u8) -> Result<ChannelMode, ErrorData> {
    match channels {
        1 => Ok(ChannelMode::Single),
        2 => Ok(ChannelMode::Dual),
        _ => Err(invalid("channels must be 1 or 2")),
    }
}

fn range_from_volts(volts: f32) -> Result<VoltageRange, ErrorData> {
    VoltageRange::all()
        .into_iter()
        .find(|r| (r.half_span_volts() - volts).abs() < 1e-6)
        .ok_or_else(|| invalid("invalid range: use 5, 2.5, 1 or 0.5 V"))
}

/// Volt del canale `ch`, convertiti dai codici a ogni chiamata.
pub(crate) fn wave_of(frame: &Frame, ch: Channel) -> Result<Waveform, ErrorData> {
    match ch {
        Channel::Ch1 => Ok(frame.ch1.volts()),
        Channel::Ch2 => frame
            .ch2
            .as_ref()
            .map(|c| c.volts())
            .ok_or_else(|| invalid("CH2 is not active: the mode has a single channel")),
    }
}

fn wave_by_number(frame: &Frame, number: u8) -> Option<Waveform> {
    match number {
        1 => Some(frame.ch1.volts()),
        2 => frame.ch2.as_ref().map(|c| c.volts()),
        _ => None,
    }
}

fn points_of(value: Option<usize>) -> Result<usize, ErrorData> {
    let n = value.unwrap_or(500);
    if n == 0 || n > 5000 {
        return Err(invalid("points must be between 1 and 5000"));
    }
    Ok(n)
}

fn peaks_of(value: Option<usize>) -> Result<usize, ErrorData> {
    let n = value.unwrap_or(10);
    if n == 0 || n > 50 {
        return Err(invalid("peaks must be between 1 and 50"));
    }
    Ok(n)
}

fn frames_of(value: Option<u32>) -> Result<usize, ErrorData> {
    let n = value.unwrap_or(1);
    if !(1..=50).contains(&n) {
        return Err(invalid("frames must be between 1 and 50"));
    }
    Ok(n as usize)
}

fn timeout_secs(value: Option<f64>, default: f64) -> Result<Duration, ErrorData> {
    let s = value.unwrap_or(default);
    if !(s > 0.0 && s <= 60.0) {
        return Err(invalid("timeout_s must be greater than 0 and at most 60"));
    }
    Ok(Duration::from_secs_f64(s))
}

/// Attende un frame con trigger; `None` se scade il tempo o il motore si chiude.
fn wait_triggered(rx: &Receiver<Arc<Frame>>, timeout: Duration) -> Option<Arc<Frame>> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        match rx.recv_timeout(left) {
            Ok(frame) if frame.triggered => return Some(frame),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

/// Raccoglie fino a `n` frame; ne restituisce meno se scade il tempo.
/// Esegue un calcolo o un'attesa bloccante fuori dai thread di tokio, che servono anche il
/// WebSocket del display e le altre richieste.
pub(crate) async fn offload<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ErrorData> + Send + 'static,
) -> Result<T, ErrorData> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| internal(e.to_string()))?
}

fn collect_frames(rx: &Receiver<Arc<Frame>>, n: usize, timeout: Duration) -> Vec<Arc<Frame>> {
    let deadline = Instant::now() + timeout;
    let mut frames = Vec::with_capacity(n);
    while frames.len() < n {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left) {
            Ok(frame) => frames.push(frame),
            Err(_) => break,
        }
    }
    frames
}

/// Stessi gruppi di `min_max_decimate`, con gli estremi cercati sui codici: converte in volt
/// solo due valori per gruppo invece dell'intero canale.
fn trace(channel: u8, ch: &ChannelSamples, points: usize) -> TraceView {
    let n = ch.len();
    let count = points.min(n);
    let (min_v, max_v) = (0..count)
        .filter_map(|i| ch.extremes(i * n / count..(i + 1) * n / count))
        .unzip();
    TraceView {
        channel,
        min_v,
        max_v,
    }
}

fn frame_view(frame: &Frame, points: usize) -> FrameView {
    let rate = frame.ch1.sample_rate();
    let n = frame.ch1.len();
    let points = points.min(frame.config.record_length);
    let mut channels = vec![trace(1, &frame.ch1, points)];
    if let Some(ch2) = &frame.ch2 {
        channels.push(trace(2, ch2, points));
    }
    FrameView {
        sequence: frame.sequence,
        triggered: frame.triggered,
        sample_rate_hz: rate,
        record_length: frame.config.record_length,
        t_start_s: frame.ch1.t0(),
        t_end_s: frame.ch1.t0() + n.saturating_sub(1) as f64 / rate,
        points: channels.first().map_or(0, |t| t.min_v.len()),
        channels,
    }
}

fn mean_of(ms: &[Measurements], f: impl Fn(&Measurements) -> Option<f64>) -> Option<f64> {
    let (sum, count) = ms
        .iter()
        .filter_map(f)
        .fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    (count > 0).then(|| sum / count as f64)
}

fn mean_req(ms: &[Measurements], f: impl Fn(&Measurements) -> f64) -> f64 {
    mean_of(ms, |m| Some(f(m))).unwrap_or(0.0)
}

fn channel_measures(channel: u8, ms: &[Measurements]) -> ChannelMeasures {
    ChannelMeasures {
        channel,
        vpp: mean_req(ms, |m| f64::from(m.vpp)) as f32,
        vmax: mean_req(ms, |m| f64::from(m.vmax)) as f32,
        vmin: mean_req(ms, |m| f64::from(m.vmin)) as f32,
        vmean: mean_req(ms, |m| f64::from(m.vmean)) as f32,
        vrms: mean_req(ms, |m| f64::from(m.vrms)) as f32,
        vac_rms: mean_req(ms, |m| f64::from(m.vac_rms)) as f32,
        vtop: mean_req(ms, |m| f64::from(m.vtop)) as f32,
        vbase: mean_req(ms, |m| f64::from(m.vbase)) as f32,
        vamp: mean_req(ms, |m| f64::from(m.vamp)) as f32,
        frequency_hz: mean_of(ms, |m| m.frequency),
        period_s: mean_of(ms, |m| m.period),
        duty_pct: mean_of(ms, |m| m.duty_positive.map(|d| d * 100.0)),
        pulse_width_pos_s: mean_of(ms, |m| m.pulse_width_positive),
        pulse_width_neg_s: mean_of(ms, |m| m.pulse_width_negative),
        rise_s: mean_of(ms, |m| m.rise_time),
        fall_s: mean_of(ms, |m| m.fall_time),
        overshoot_pct: mean_of(ms, |m| m.overshoot_pct.map(f64::from)).map(|v| v as f32),
        preshoot_pct: mean_of(ms, |m| m.preshoot_pct.map(f64::from)).map(|v| v as f32),
    }
}

fn dbv(vrms: f32) -> f32 {
    if vrms > 0.0 {
        (20.0 * vrms.log10()).max(-200.0)
    } else {
        -200.0
    }
}

fn window_of(name: WindowName) -> Window {
    match name {
        WindowName::Rectangular => Window::Rectangular,
        WindowName::Hann => Window::Hann,
        WindowName::Hamming => Window::Hamming,
        WindowName::BlackmanHarris => Window::BlackmanHarris,
        WindowName::FlatTop => Window::FlatTop,
    }
}

/// Classifica il segnale con le regole in ordine: continua, rumore, sinusoide, quadra, PWM, altro.
fn classify(m: &Measurements, thd: Option<f64>) -> SignalKind {
    if m.vac_rms < 0.02 {
        return SignalKind::Dc;
    }
    if m.frequency.is_none() {
        return SignalKind::Noise;
    }
    if thd.is_some_and(|t| t < 5.0) {
        return SignalKind::Sine;
    }
    let fast = match (m.rise_time, m.fall_time, m.period) {
        (Some(r), Some(f), Some(p)) => r + f < 0.1 * p,
        _ => false,
    };
    if !fast {
        return SignalKind::Other;
    }
    let duty = m.duty_positive.map(|d| d * 100.0);
    if duty.is_some_and(|d| (45.0..=55.0).contains(&d)) {
        SignalKind::Square
    } else {
        SignalKind::Pwm
    }
}

/// Numeri con il punto decimale: lingua canonica inglese per MCP.
fn decimal(value: f64, digits: usize) -> String {
    format!("{:.*}", digits, value)
}

fn frequency_label(hz: f64) -> String {
    if hz >= 1000.0 {
        format!("{} kHz", decimal(hz / 1000.0, 2))
    } else {
        format!("{} Hz", decimal(hz, 1))
    }
}

fn describe(kind: SignalKind, m: &Measurements) -> String {
    let name = match kind {
        SignalKind::Dc => "DC level",
        SignalKind::Noise => "Noise",
        SignalKind::Square => "Square wave",
        SignalKind::Pwm => "PWM",
        SignalKind::Sine => "Sine",
        SignalKind::Other => "Signal",
    };
    let mut parts = Vec::new();
    if let Some(f) = m.frequency {
        parts.push(frequency_label(f));
    }
    parts.push(format!(
        "{}–{} V",
        decimal(f64::from(m.vbase), 2),
        decimal(f64::from(m.vtop), 2)
    ));
    if matches!(kind, SignalKind::Square | SignalKind::Pwm)
        && let Some(d) = m.duty_positive
    {
        parts.push(format!("duty {} %", decimal(d * 100.0, 0)));
    }
    format!("{name} {}", parts.join(", "))
}

/// Portata più piccola che contiene il segnale con margine del 10 %, altrimenti 5 V.
fn suggested_range(m: &Measurements, probe: f32) -> f32 {
    let needed = m.vmax.abs().max(m.vmin.abs()) / probe;
    [0.5f32, 1.0, 2.5, 5.0]
        .into_iter()
        .find(|&r| needed <= 0.9 * r)
        .unwrap_or(5.0)
}

fn format_of(name: FormatName) -> Format {
    match name {
        FormatName::Csv => Format::Csv,
        FormatName::Npy => Format::Npy,
        FormatName::Wav => Format::Wav,
    }
}

fn format_name(format: Format) -> FormatName {
    match format {
        Format::Csv => FormatName::Csv,
        Format::Npy => FormatName::Npy,
        Format::Wav => FormatName::Wav,
    }
}

/// Avvia una registrazione in `slot`, condiviso da app e MCP. Una registrazione già finita per
/// limite viene chiusa prima; una ancora attiva dà errore, chiunque l'abbia avviata.
/// Con `remote` (server in LAN) il file resta nella cartella delle registrazioni e nella quota.
pub fn begin_recording(
    slot: &mut Option<Recorder>,
    engine: &EngineHandle,
    params: RecordParams,
    remote: Option<&RemoteAccess>,
) -> Result<RecordingView, ErrorData> {
    if let Some(old) = slot.take() {
        if old.status().running {
            *slot = Some(old);
            return Err(invalid(
                "a recording is already running: call stop_recording first",
            ));
        }
        let _ = old.stop();
    }
    let recorder = start_recorder(engine, params, remote)?;
    let view = recording_view(recorder.status());
    *slot = Some(recorder);
    Ok(view)
}

/// Valida i parametri e avvia una registrazione; la usa `begin_recording`.
pub fn start_recorder(
    engine: &EngineHandle,
    p: RecordParams,
    remote: Option<&RemoteAccess>,
) -> Result<Recorder, ErrorData> {
    if p.max_seconds.is_some_and(|s| !(s > 0.0 && s.is_finite())) {
        return Err(invalid("max_seconds must be positive"));
    }
    let max_bytes = match remote {
        Some(r) => {
            confined(&p.path)?;
            let dir = h6022_record::recordings_dir().map_err(|e| internal(e.to_string()))?;
            Some(access::quota_left(&dir, r.quota_bytes).map_err(invalid)?)
        }
        None => None,
    };
    let (path, format) = recording_target(&p.path, p.format)?;
    let limit = RecordLimit {
        max_frames: p.max_frames,
        max_seconds: p.max_seconds,
        max_bytes,
    };
    Recorder::start(engine, &path, format, limit).map_err(record_error)
}

/// Percorso assoluto del file e formato. Un percorso relativo va in `$HOME/h6022-recordings`.
pub(crate) fn recording_target(
    raw: &str,
    format: Option<FormatName>,
) -> Result<(PathBuf, Format), ErrorData> {
    if raw.trim().is_empty() {
        return Err(invalid("empty path"));
    }
    let mut path = PathBuf::from(raw);
    let explicit = format.map(format_of);
    let format = match (explicit, Format::from_path(&path)) {
        (Some(f), Some(e)) if f != e => {
            return Err(invalid("the path extension does not match the format"));
        }
        (Some(_), None) if path.extension().is_some() => {
            return Err(invalid("the path extension does not match the format"));
        }
        (Some(f), _) => f,
        (None, Some(e)) => e,
        (None, None) => {
            return Err(invalid(
                "unrecognized format: give format or a csv, npy or wav extension",
            ));
        }
    };
    if path.extension().is_none() {
        path.set_extension(format.extension());
    }
    if !path.is_absolute() {
        let dir = h6022_record::recordings_dir().map_err(|e| internal(e.to_string()))?;
        path = dir.join(path);
    }
    Ok((path, format))
}

/// Errore se `raw` esce dalla cartella delle registrazioni (modalità LAN).
pub(crate) fn confined(raw: &str) -> Result<(), ErrorData> {
    access::relative_only(std::path::Path::new(raw)).map_err(invalid)
}

fn record_error(err: std::io::Error) -> ErrorData {
    match err.kind() {
        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::InvalidInput => {
            invalid(err.to_string())
        }
        _ => internal(err.to_string()),
    }
}

pub fn recording_view(status: RecordStatus) -> RecordingView {
    RecordingView {
        path: status.path.to_string_lossy().into_owned(),
        format: format_name(status.format),
        frames: status.frames,
        running: status.running,
        error: status.error,
    }
}

pub fn record_summary_view(summary: RecordSummary) -> RecordSummaryView {
    RecordSummaryView {
        path: summary.path.to_string_lossy().into_owned(),
        format: format_name(summary.format),
        frames: summary.frames,
        channels: summary.channels,
        sample_rate_hz: summary.sample_rate_hz,
        samples_per_channel: summary.samples_per_channel,
    }
}

fn config_view(c: &EngineConfig) -> ConfigView {
    let a: &AcquisitionConfig = &c.acquisition;
    let trigger_slope = match c.trigger.kind {
        TriggerKind::Edge { slope } | TriggerKind::Timeout { slope, .. } => Some(slope_name(slope)),
        _ => None,
    };
    let trigger_kind = match c.trigger.kind {
        TriggerKind::Edge { .. } => "edge",
        TriggerKind::PulseWidth { .. } => "pulse_width",
        TriggerKind::Runt { .. } => "runt",
        TriggerKind::Window { .. } => "window",
        TriggerKind::Timeout { .. } => "timeout",
        TriggerKind::Pattern { .. } => "pattern",
        TriggerKind::Logic { .. } => "logic",
        TriggerKind::Sequence { .. } => "sequence",
    };
    ConfigView {
        sample_rate_hz: f64::from(a.sample_rate.hz()),
        channels: match a.mode {
            ChannelMode::Single => 1,
            ChannelMode::Dual => 2,
        },
        range_v: [a.range[0].half_span_volts(), a.range[1].half_span_volts()],
        coupling: [coupling_name(a.coupling[0]), coupling_name(a.coupling[1])],
        probe: c.probe,
        mode: mode_name(c.mode),
        record_length: c.record_length,
        pretrigger: c.pretrigger,
        trigger_source: match c.trigger.source {
            Channel::Ch1 => 1,
            Channel::Ch2 => 2,
        },
        trigger_kind: trigger_kind.to_string(),
        trigger_slope,
        trigger_logic: match c.trigger.kind {
            TriggerKind::Logic {
                op,
                conds,
                other_level,
            } => Some(LogicTrigger {
                op: match op {
                    LogicOp::And => LogicOpName::And,
                    LogicOp::Or => LogicOpName::Or,
                },
                ch1: cond_name(conds[0]),
                ch2: cond_name(conds[1]),
                other_level_v: other_level,
            }),
            _ => None,
        },
        trigger_sequence: match c.trigger.kind {
            TriggerKind::Sequence {
                slope_a,
                slope_b,
                other_level,
                delay,
            } => Some(SequenceTrigger {
                slope_a: slope_name(slope_a),
                slope_b: slope_name(slope_b),
                other_level_v: other_level,
                delay_s: delay,
            }),
            _ => None,
        },
        trigger_level_v: c.trigger.level,
        trigger_hysteresis_v: c.trigger.hysteresis,
        trigger_holdoff_s: c.trigger.holdoff,
        warning: a.sample_rate.is_segmented(a.mode).then(|| {
            "sopra i 45 MB/s il flusso arriva in segmenti continui di poche migliaia di campioni: \
             un record più lungo di un segmento non produce frame; controlla \
             last_segment_samples in device_status"
                .to_string()
        }),
    }
}

/// Trigger logico validato: livello finito e almeno una condizione diversa da `ignore`.
fn logic_kind(l: LogicTrigger) -> Result<TriggerKind, ErrorData> {
    if !l.other_level_v.is_finite() {
        return Err(invalid("trigger_logic.other_level_v must be finite"));
    }
    if l.ch1 == CondName::Ignore && l.ch2 == CondName::Ignore {
        return Err(invalid(
            "trigger_logic: needs a condition on at least one channel",
        ));
    }
    let op = match l.op {
        LogicOpName::And => LogicOp::And,
        LogicOpName::Or => LogicOp::Or,
    };
    Ok(TriggerKind::Logic {
        op,
        conds: [cond(l.ch1), cond(l.ch2)],
        other_level: l.other_level_v,
    })
}

/// Trigger A → B validato: livello finito, ritardo finito e non negativo.
fn sequence_kind(q: SequenceTrigger) -> Result<TriggerKind, ErrorData> {
    if !q.other_level_v.is_finite() {
        return Err(invalid("trigger_sequence.other_level_v must be finite"));
    }
    if !(q.delay_s.is_finite() && q.delay_s >= 0.0) {
        return Err(invalid(
            "trigger_sequence.delay_s must be finite and not negative",
        ));
    }
    Ok(TriggerKind::Sequence {
        slope_a: slope(q.slope_a),
        slope_b: slope(q.slope_b),
        other_level: q.other_level_v,
        delay: q.delay_s,
    })
}

fn cond(name: CondName) -> LogicCond {
    match name {
        CondName::Rising => LogicCond::Edge(Slope::Rising),
        CondName::Falling => LogicCond::Edge(Slope::Falling),
        CondName::Either => LogicCond::Edge(Slope::Either),
        CondName::High => LogicCond::High,
        CondName::Low => LogicCond::Low,
        CondName::Ignore => LogicCond::Ignore,
    }
}

fn cond_name(c: LogicCond) -> CondName {
    match c {
        LogicCond::Edge(Slope::Rising) => CondName::Rising,
        LogicCond::Edge(Slope::Falling) => CondName::Falling,
        LogicCond::Edge(Slope::Either) => CondName::Either,
        LogicCond::High => CondName::High,
        LogicCond::Low => CondName::Low,
        LogicCond::Ignore => CondName::Ignore,
    }
}

fn coupling(name: CouplingName) -> Coupling {
    match name {
        CouplingName::Dc => Coupling::Dc,
        CouplingName::Ac => Coupling::Ac,
    }
}

fn coupling_name(c: Coupling) -> CouplingName {
    match c {
        Coupling::Dc => CouplingName::Dc,
        Coupling::Ac => CouplingName::Ac,
    }
}

fn trigger_mode(name: ModeName) -> TriggerMode {
    match name {
        ModeName::Auto => TriggerMode::Auto,
        ModeName::Normal => TriggerMode::Normal,
        ModeName::Single => TriggerMode::Single,
        ModeName::Roll => TriggerMode::Roll,
    }
}

fn mode_name(mode: TriggerMode) -> ModeName {
    match mode {
        TriggerMode::Auto => ModeName::Auto,
        TriggerMode::Normal => ModeName::Normal,
        TriggerMode::Single => ModeName::Single,
        TriggerMode::Roll => ModeName::Roll,
    }
}

fn slope(name: SlopeName) -> Slope {
    match name {
        SlopeName::Rising => Slope::Rising,
        SlopeName::Falling => Slope::Falling,
        SlopeName::Either => Slope::Either,
    }
}

fn slope_name(slope: Slope) -> SlopeName {
    match slope {
        Slope::Rising => SlopeName::Rising,
        Slope::Falling => SlopeName::Falling,
        Slope::Either => SlopeName::Either,
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::Mutex;

    use h6022_core::sim::SimulatedSource;
    use h6022_core::{Engine, TriggerConfig};

    use super::*;

    fn test_config() -> EngineConfig {
        EngineConfig {
            acquisition: AcquisitionConfig {
                sample_rate: SampleRate::nearest(1e6),
                mode: ChannelMode::Dual,
                range: [VoltageRange::V5; 2],
                coupling: [Coupling::Dc; 2],
            },
            trigger: TriggerConfig {
                source: Channel::Ch1,
                kind: TriggerKind::Edge {
                    slope: Slope::Rising,
                },
                level: 1.5,
                hysteresis: 0.1,
                holdoff: 0.0,
            },
            mode: TriggerMode::Auto,
            record_length: 2000,
            pretrigger: 0.5,
            probe: [1.0, 1.0],
        }
    }

    fn state() -> AppState {
        let source = Box::new(SimulatedSource::bench_default());
        let engine = Engine::start(source, test_config()).unwrap();
        AppState {
            engine,
            source: "simulator",
            addr: SocketAddr::from(([127, 0, 0, 1], 6022)),
            recorder: Arc::new(Mutex::new(None)),
            remote: None,
        }
    }

    /// Attende il primo frame, così `latest_frame` è popolato.
    fn first_frame(state: &AppState) {
        let rx = state.engine.subscribe();
        rx.recv_timeout(Duration::from_secs(5))
            .expect("nessun frame dal motore simulato");
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn websocket_url_usa_l_host_della_richiesta() {
        let addr = SocketAddr::from(([0, 0, 0, 0], 6022));
        assert_eq!(
            websocket_url(addr, &Extensions::new()),
            "ws://0.0.0.0:6022/ws"
        );
        let (parts, ()) = axum::http::Request::builder()
            .header("host", "192.168.1.49:6022")
            .body(())
            .unwrap()
            .into_parts();
        let mut ext = Extensions::new();
        ext.insert(parts);
        assert_eq!(websocket_url(addr, &ext), "ws://192.168.1.49:6022/ws");
    }

    #[test]
    fn in_lan_la_registrazione_resta_nella_cartella() {
        let st = state();
        let remote = RemoteAccess::new(None);
        let mut slot = None;
        for path in ["/tmp/h6022-fuori.csv", "../fuori.csv"] {
            let params = RecordParams {
                path: path.into(),
                format: None,
                max_frames: Some(1),
                max_seconds: None,
            };
            let err = begin_recording(&mut slot, &st.engine, params, Some(&remote)).unwrap_err();
            assert!(err.message.contains("relative"), "{path}: {}", err.message);
        }
        assert!(slot.is_none());
        let exhausted = RemoteAccess {
            quota_bytes: 0,
            ..RemoteAccess::new(None)
        };
        let params = RecordParams {
            path: "dentro.csv".into(),
            format: None,
            max_frames: Some(1),
            max_seconds: None,
        };
        let err = begin_recording(&mut slot, &st.engine, params, Some(&exhausted)).unwrap_err();
        assert!(err.message.contains("quota"), "{}", err.message);
        st.engine.shutdown().unwrap();
    }

    #[test]
    fn set_config_e_get_config_coincidono() {
        let mcp = H6022Mcp::new(state());
        let patch = ConfigPatch {
            sample_rate_hz: Some(2e6),
            range1_v: Some(1.0),
            ..Default::default()
        };
        let set = block_on(mcp.set_config(Parameters(patch))).unwrap().0;
        assert_eq!(set.range_v[0], 1.0);
        assert_eq!(set.sample_rate_hz, 2e6);
        let got = block_on(mcp.get_config()).unwrap().0;
        assert_eq!(got, set);
    }

    #[test]
    fn set_config_avvisa_sopra_45_mb_al_secondo() {
        let mcp = H6022Mcp::new(state());
        let patch = ConfigPatch {
            sample_rate_hz: Some(24e6),
            channels: Some(2),
            ..Default::default()
        };
        let set = block_on(mcp.set_config(Parameters(patch))).unwrap().0;
        assert!(set.warning.is_some());
        let patch = ConfigPatch {
            sample_rate_hz: Some(16e6),
            ..Default::default()
        };
        let set = block_on(mcp.set_config(Parameters(patch))).unwrap().0;
        assert_eq!(set.warning, None);
    }

    fn logic(ch1: CondName, ch2: CondName, other_level_v: f32) -> LogicTrigger {
        LogicTrigger {
            op: LogicOpName::And,
            ch1,
            ch2,
            other_level_v,
        }
    }

    fn sequence(delay_s: f64) -> SequenceTrigger {
        SequenceTrigger {
            slope_a: SlopeName::Rising,
            slope_b: SlopeName::Falling,
            other_level_v: 2.0,
            delay_s,
        }
    }

    #[test]
    fn set_config_imposta_trigger_logico_e_sequenza() {
        let mcp = H6022Mcp::new(state());
        let l = logic(CondName::Rising, CondName::High, 2.5);
        let set = block_on(mcp.set_config(Parameters(ConfigPatch {
            trigger_logic: Some(l),
            ..Default::default()
        })))
        .unwrap()
        .0;
        assert_eq!(set.trigger_kind, "logic");
        assert_eq!(set.trigger_logic, Some(l));
        assert_eq!(set.trigger_sequence, None);

        let q = sequence(1e-6);
        let set = block_on(mcp.set_config(Parameters(ConfigPatch {
            trigger_sequence: Some(q),
            ..Default::default()
        })))
        .unwrap()
        .0;
        assert_eq!(set.trigger_kind, "sequence");
        assert_eq!(set.trigger_sequence, Some(q));
        assert_eq!(set.trigger_logic, None);
        assert_eq!(block_on(mcp.get_config()).unwrap().0, set);
    }

    #[test]
    fn set_config_rifiuta_trigger_non_validi_senza_cambiare_config() {
        let mcp = H6022Mcp::new(state());
        let prima = block_on(mcp.get_config()).unwrap().0;
        let casi = [
            ConfigPatch {
                trigger_logic: Some(logic(CondName::Ignore, CondName::Ignore, 1.0)),
                ..Default::default()
            },
            ConfigPatch {
                trigger_logic: Some(logic(CondName::High, CondName::Rising, f32::NAN)),
                ..Default::default()
            },
            ConfigPatch {
                trigger_sequence: Some(sequence(-1e-6)),
                ..Default::default()
            },
            ConfigPatch {
                trigger_sequence: Some(sequence(f64::INFINITY)),
                ..Default::default()
            },
            ConfigPatch {
                trigger_slope: Some(SlopeName::Rising),
                trigger_sequence: Some(sequence(0.0)),
                ..Default::default()
            },
            ConfigPatch {
                channels: Some(1),
                trigger_sequence: Some(sequence(0.0)),
                ..Default::default()
            },
        ];
        for patch in casi {
            assert!(
                block_on(mcp.set_config(Parameters(patch.clone()))).is_err(),
                "{patch:?}"
            );
            assert_eq!(block_on(mcp.get_config()).unwrap().0, prima);
        }
    }

    #[test]
    fn snapshot_con_100_punti() {
        let st = state();
        first_frame(&st);
        let mcp = H6022Mcp::new(st);
        let view = block_on(mcp.snapshot(Parameters(SnapshotParams { points: Some(100) })))
            .unwrap()
            .0;
        assert_eq!(view.points, 100);
        assert_eq!(view.channels[0].min_v.len(), 100);
        assert!(view.t_end_s > view.t_start_s);
    }

    #[test]
    fn measure_su_due_frame() {
        let st = state();
        first_frame(&st);
        let mcp = H6022Mcp::new(st);
        let view = block_on(mcp.measure(Parameters(MeasureParams {
            frames: Some(2),
            timeout_s: None,
        })))
        .unwrap()
        .0;
        assert_eq!(view.frames, 2);
        assert_eq!(view.channels[0].channel, 1);
        assert!(view.channels[0].vpp > 2.0);
    }

    #[test]
    fn analyze_riconosce_l_onda_quadra_simulata() {
        let st = state();
        first_frame(&st);
        let mcp = H6022Mcp::new(st);
        let view = block_on(mcp.analyze_signal(Parameters(AnalyzeParams { channel: 1 })))
            .unwrap()
            .0;
        assert_eq!(view.kind, SignalKind::Square);
        assert!(view.summary.contains("kHz"));
    }

    #[test]
    fn stop_recording_senza_registrazione_e_errore() {
        let mcp = H6022Mcp::new(state());
        assert!(block_on(mcp.stop_recording()).is_err());
    }

    #[test]
    fn start_e_stop_recording_in_cartella_temporanea() {
        let dir = std::env::temp_dir().join(format!("h6022-mcp-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let st = state();
        first_frame(&st);
        let mcp = H6022Mcp::new(st);
        let path = dir.join("rec.csv").to_string_lossy().into_owned();
        let started = block_on(mcp.start_recording(Parameters(RecordParams {
            path,
            format: None,
            max_frames: Some(2),
            max_seconds: None,
        })))
        .unwrap()
        .0;
        assert_eq!(started.format, FormatName::Csv);
        let summary = block_on(mcp.stop_recording()).unwrap().0;
        assert_eq!(summary.format, FormatName::Csv);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
