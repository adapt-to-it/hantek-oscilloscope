//! WebSocket binario `/ws`: un messaggio binario per frame.
//!
//! Intestazione little-endian di `HEADER_LEN` byte:
//! - 0..8   magia `b"H6022WS1"`
//! - 8..16  sequence u64
//! - 16..24 sample_rate_hz f64
//! - 24..32 t0_s f64 (tempo del primo campione rispetto al trigger)
//! - 32..36 campioni per canale u32
//! - 36     canali u8 (1 o 2)
//! - 37     triggered u8 (0 o 1)
//! - 38..40 riservati, zero
//!
//! Seguono i campioni f32 di CH1, poi quelli di CH2 se presente.
//!
//! Con `?format=u8` la magia è `b"H6022WS2"` e l'intestazione è la stessa. Seguono, per ogni
//! canale, `zero` f32 e `volts_per_code` f32, poi i codici ADC u8 di CH1 e di CH2:
//! `volt = (codice - zero) * volts_per_code`, sonda compresa. Senza perdita e 4 volte più piccolo.
//!
//! Query `?max_fps=N` (1..=120, predefinito 30): i frame in eccesso vengono saltati.
//! Quando l'Hantek manca il server manda il messaggio di testo `{"device":"missing"}`, appena
//! aperta la connessione o quando viene scollegato, e `{"device":"connected"}` quando torna.
//! Senza dispositivo non arrivano frame. Con l'Hantek collegato dall'inizio non arriva nessun
//! messaggio di testo, come nei server precedenti.
//! I messaggi del client vengono ignorati; un Close chiude la connessione.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use axum::Extension;
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Query, State, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use h6022_core::{ChannelSamples, DeviceState, Frame};
use serde::Deserialize;
use tokio::sync::mpsc::{self, error::TrySendError};
use tokio_util::sync::CancellationToken;

use crate::AppState;

pub const MAGIC: &[u8; 8] = b"H6022WS1";
pub const MAGIC_U8: &[u8; 8] = b"H6022WS2";
pub const HEADER_LEN: usize = 40;

const DEFAULT_MAX_FPS: u32 = 30;
const MAX_FPS_LIMIT: u32 = 120;
/// Coda tra il thread di lettura e il task WebSocket: se è piena il frame si scarta.
const QUEUE: usize = 2;
/// Intervallo con cui il thread di lettura controlla se la connessione è ancora aperta.
const POLL: Duration = Duration::from_millis(200);

/// Formato dei campioni nei messaggi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SampleFormat {
    /// Volt f32, `H6022WS1`.
    #[default]
    F32,
    /// Codici ADC con la scala per canale, `H6022WS2`.
    U8,
}

#[derive(Deserialize)]
pub struct WsQuery {
    pub max_fps: Option<u32>,
    #[serde(default)]
    pub format: SampleFormat,
}

/// Messaggio in volt f32 (`H6022WS1`).
pub fn encode_frame(frame: &Frame) -> Vec<u8> {
    let channels = channels_of(frame);
    let mut out = Vec::with_capacity(HEADER_LEN + 4 * frame.ch1.len() * channels.len());
    write_header(&mut out, MAGIC, frame);
    for ch in &channels {
        // Dai codici direttamente ai byte, senza un vettore di volt intermedio.
        match ch.codes() {
            Some((codes, scale)) => {
                for &c in codes {
                    out.extend_from_slice(&scale.volts(c).to_le_bytes());
                }
            }
            None => {
                for s in &ch.volts().samples {
                    out.extend_from_slice(&s.to_le_bytes());
                }
            }
        }
    }
    out
}

/// Messaggio in codici ADC (`H6022WS2`). Un frame senza codici, nato in volt, va in f32.
pub fn encode_frame_u8(frame: &Frame) -> Vec<u8> {
    let channels = channels_of(frame);
    let Some(coded) = channels
        .iter()
        .map(|ch| ch.codes())
        .collect::<Option<Vec<_>>>()
    else {
        return encode_frame(frame);
    };
    let mut out = Vec::with_capacity(HEADER_LEN + coded.len() * (8 + frame.ch1.len()));
    write_header(&mut out, MAGIC_U8, frame);
    for (_, scale) in &coded {
        out.extend_from_slice(&scale.zero.to_le_bytes());
        out.extend_from_slice(&scale.volts_per_code.to_le_bytes());
    }
    for (codes, _) in &coded {
        out.extend_from_slice(codes);
    }
    out
}

fn channels_of(frame: &Frame) -> Vec<&ChannelSamples> {
    std::iter::once(&frame.ch1)
        .chain(frame.ch2.as_ref())
        .collect()
}

fn write_header(out: &mut Vec<u8>, magic: &[u8; 8], frame: &Frame) {
    let channels: u8 = if frame.ch2.is_some() { 2 } else { 1 };
    out.extend_from_slice(magic);
    out.extend_from_slice(&frame.sequence.to_le_bytes());
    out.extend_from_slice(&frame.ch1.sample_rate().to_le_bytes());
    out.extend_from_slice(&frame.ch1.t0().to_le_bytes());
    out.extend_from_slice(&(frame.ch1.len() as u32).to_le_bytes());
    out.push(channels);
    out.push(u8::from(frame.triggered));
    out.extend_from_slice(&[0, 0]);
}

/// Handler di `/ws`: valida `max_fps` prima dell'upgrade, così un valore errato risponde 400.
pub async fn upgrade(
    State(state): State<AppState>,
    Extension(stop): Extension<CancellationToken>,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let max_fps = query.max_fps.unwrap_or(DEFAULT_MAX_FPS);
    if !(1..=MAX_FPS_LIMIT).contains(&max_fps) {
        return (StatusCode::BAD_REQUEST, "max_fps must be between 1 and 120").into_response();
    }
    let format = query.format;
    ws.on_upgrade(move |socket| session(socket, state, max_fps, format, stop))
}

async fn session(
    mut socket: WebSocket,
    state: AppState,
    max_fps: u32,
    format: SampleFormat,
    stop: CancellationToken,
) {
    let encode = match format {
        SampleFormat::F32 => encode_frame,
        SampleFormat::U8 => encode_frame_u8,
    };
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(QUEUE);
    let _awake = state.engine.hold();
    let frames = state.engine.subscribe();
    let min_gap = Duration::from_secs_f64(1.0 / f64::from(max_fps));
    thread::spawn(move || pump(frames, tx, min_gap, encode));

    // Si parte da `Connected`: un client che non conosce i messaggi di testo li riceve solo se
    // l'Hantek manca.
    let mut device = DeviceState::Connected;
    let mut device_check = tokio::time::interval(POLL);
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = device_check.tick() => {
                let now = state.engine.device_state();
                if device != now {
                    device = now;
                    if socket.send(Message::Text(device_message(now).into())).await.is_err() {
                        break;
                    }
                }
            }
            bytes = rx.recv() => {
                let Some(bytes) = bytes else { break };
                if socket.send(Message::Binary(bytes.into())).await.is_err() {
                    break;
                }
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}

/// Messaggio di testo con lo stato del dispositivo.
pub fn device_message(device: DeviceState) -> String {
    format!(r#"{{"device":"{}"}}"#, device.as_str())
}

/// Limita i frame a uno ogni `min_gap`, li codifica e li passa alla coda async senza
/// bloccarsi. La codifica sta qui e non nel task tokio: con record lunghi converte decine di
/// milioni di campioni. Esce quando il canale si chiude.
fn pump(
    frames: Receiver<Arc<Frame>>,
    tx: mpsc::Sender<Vec<u8>>,
    min_gap: Duration,
    encode: fn(&Frame) -> Vec<u8>,
) {
    let mut gate = FpsGate::new(min_gap);
    loop {
        match frames.recv_timeout(POLL) {
            Ok(frame) => {
                let now = Instant::now();
                if !gate.open(now) {
                    continue;
                }
                // Coda piena: il client è lento, il frame si salta senza codificarlo.
                let permit = match tx.try_reserve() {
                    Ok(permit) => permit,
                    Err(TrySendError::Full(())) => continue,
                    Err(TrySendError::Closed(())) => break,
                };
                gate.sent(now);
                permit.send(encode(&frame));
            }
            Err(RecvTimeoutError::Timeout) => {
                if tx.is_closed() {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Limite di frame al secondo con una scadenza che avanza di `gap` a ogni invio.
///
/// Confrontare con l'ultimo invio farebbe perdere i frame che arrivano poco prima di `gap`
/// per il jitter del motore: a 60 fps pubblicati e 30 richiesti ne passerebbero circa 22.
struct FpsGate {
    gap: Duration,
    next: Option<Instant>,
}

impl FpsGate {
    fn new(gap: Duration) -> Self {
        FpsGate { gap, next: None }
    }

    /// Vero se un frame arrivato in `now` può partire: tollera un quarto di intervallo di anticipo.
    fn open(&self, now: Instant) -> bool {
        self.next.is_none_or(|next| now + self.gap / 4 >= next)
    }

    fn sent(&mut self, now: Instant) {
        // Dopo una pausa riparte da `now`: niente raffica per recuperare i frame persi.
        let base = match self.next {
            Some(next) if now < next + self.gap => next,
            _ => now,
        };
        self.next = Some(base + self.gap);
    }
}

#[cfg(test)]
mod tests {
    use h6022_core::{EngineConfig, Frame, Slope, TriggerConfig, TriggerKind, TriggerMode};
    use h6022_dsp::Waveform;
    use h6022_usb::{AcquisitionConfig, Channel, ChannelMode, Coupling, SampleRate, VoltageRange};

    use super::*;

    /// Frame ogni 16,7 ms con jitter di ±1 ms: con 30 fps richiesti ne passa uno su due.
    #[test]
    fn fps_gate_keeps_the_requested_rate_with_jitter() {
        let start = Instant::now();
        let mut gate = FpsGate::new(Duration::from_secs_f64(1.0 / 30.0));
        let mut sent = 0;
        for i in 0..600u32 {
            let jitter = if i % 2 == 0 { 0.001 } else { -0.001 };
            let now = start + Duration::from_secs_f64(f64::from(i) / 60.0 + 0.002 + jitter);
            if gate.open(now) {
                gate.sent(now);
                sent += 1;
            }
        }
        // 10 s di frame: 300 attesi.
        assert!((295..=301).contains(&sent), "{sent} frame");
    }

    #[test]
    fn device_message_is_json_with_the_state() {
        assert_eq!(
            device_message(DeviceState::Missing),
            r#"{"device":"missing"}"#
        );
        assert_eq!(
            device_message(DeviceState::Connected),
            r#"{"device":"connected"}"#
        );
    }

    #[test]
    fn fps_gate_never_exceeds_the_rate() {
        let start = Instant::now();
        let mut gate = FpsGate::new(Duration::from_millis(100));
        let mut sent = 0;
        for i in 0..1000u64 {
            let now = start + Duration::from_millis(i);
            if gate.open(now) {
                gate.sent(now);
                sent += 1;
            }
        }
        assert!((10..=11).contains(&sent), "{sent} frame in 1 s");
    }

    fn config() -> EngineConfig {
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
                hysteresis: 0.0,
                holdoff: 0.0,
            },
            mode: TriggerMode::Normal,
            record_length: 3,
            pretrigger: 0.0,
            probe: [1.0, 1.0],
        }
    }

    fn wave(samples: Vec<f32>) -> Waveform {
        Waveform {
            samples,
            sample_rate: 1e6,
            t0: -0.000_25,
        }
    }

    fn frame(ch2: Option<Vec<f32>>) -> Frame {
        Frame {
            sequence: 7,
            ch1: wave(vec![1.0, 2.0, 3.0]).into(),
            ch2: ch2.map(|s| wave(s).into()),
            triggered: true,
            trigger_sample: Some(10),
            config: config(),
        }
    }

    fn le_u64(b: &[u8]) -> u64 {
        u64::from_le_bytes(b.try_into().unwrap())
    }

    fn le_f64(b: &[u8]) -> f64 {
        f64::from_le_bytes(b.try_into().unwrap())
    }

    fn le_f32(b: &[u8]) -> f32 {
        f32::from_le_bytes(b.try_into().unwrap())
    }

    #[test]
    fn frame_a_due_canali() {
        let bytes = encode_frame(&frame(Some(vec![4.0, 5.0, 6.0])));
        assert_eq!(bytes.len(), HEADER_LEN + 4 * 3 * 2);
        assert_eq!(&bytes[0..8], MAGIC);
        assert_eq!(le_u64(&bytes[8..16]), 7);
        assert_eq!(le_f64(&bytes[16..24]), 1e6);
        assert_eq!(le_f64(&bytes[24..32]), -0.000_25);
        assert_eq!(u32::from_le_bytes(bytes[32..36].try_into().unwrap()), 3);
        assert_eq!(bytes[36], 2);
        assert_eq!(bytes[37], 1);
        assert_eq!(&bytes[38..40], &[0, 0]);
        assert_eq!(le_f32(&bytes[HEADER_LEN..HEADER_LEN + 4]), 1.0);
        assert_eq!(le_f32(&bytes[HEADER_LEN + 12..HEADER_LEN + 16]), 4.0);
    }

    #[test]
    fn frame_a_un_canale() {
        let mut f = frame(None);
        f.triggered = false;
        let bytes = encode_frame(&f);
        assert_eq!(bytes.len(), HEADER_LEN + 4 * 3);
        assert_eq!(&bytes[0..8], MAGIC);
        assert_eq!(bytes[36], 1);
        assert_eq!(bytes[37], 0);
        assert_eq!(le_f32(&bytes[HEADER_LEN + 8..HEADER_LEN + 12]), 3.0);
    }

    #[test]
    fn frame_in_codici() {
        let scale = h6022_usb::CodeScale {
            zero: 128.0,
            volts_per_code: 0.04,
        };
        let mut f = frame(None);
        f.ch1 = ChannelSamples::from_codes(vec![128, 153, 3], scale, 1e6, -0.000_25);
        f.ch2 = Some(ChannelSamples::from_codes(
            vec![0, 255, 7],
            scale,
            1e6,
            -0.000_25,
        ));
        let bytes = encode_frame_u8(&f);
        assert_eq!(bytes.len(), HEADER_LEN + 2 * 8 + 2 * 3);
        assert_eq!(&bytes[0..8], MAGIC_U8);
        assert_eq!(le_u64(&bytes[8..16]), 7);
        assert_eq!(u32::from_le_bytes(bytes[32..36].try_into().unwrap()), 3);
        assert_eq!(bytes[36], 2);
        assert_eq!(le_f32(&bytes[HEADER_LEN..HEADER_LEN + 4]), 128.0);
        assert_eq!(le_f32(&bytes[HEADER_LEN + 4..HEADER_LEN + 8]), 0.04);
        assert_eq!(&bytes[HEADER_LEN + 16..], &[128, 153, 3, 0, 255, 7]);
        // Lo stesso frame in f32 porta gli stessi volt.
        let volts = encode_frame(&f);
        assert_eq!(
            le_f32(&volts[HEADER_LEN + 4..HEADER_LEN + 8]),
            scale.volts(153)
        );
    }

    #[test]
    fn frame_in_volt_resta_f32_anche_con_u8() {
        assert_eq!(&encode_frame_u8(&frame(None))[0..8], MAGIC);
    }

    #[test]
    fn query_del_formato() {
        let parse = |q: &str| {
            let uri: axum::http::Uri = format!("http://h/ws?{q}").parse().unwrap();
            Query::<WsQuery>::try_from_uri(&uri).map(|Query(q)| q.format)
        };
        assert_eq!(parse("").unwrap(), SampleFormat::F32);
        assert_eq!(parse("format=f32").unwrap(), SampleFormat::F32);
        assert_eq!(parse("format=u8&max_fps=10").unwrap(), SampleFormat::U8);
        assert!(parse("format=xyz").is_err());
    }

    #[test]
    fn f32_dai_codici_uguale_a_volts() {
        let scale = h6022_usb::CodeScale {
            zero: 127.6,
            volts_per_code: 0.0391,
        };
        let mut f = frame(None);
        f.ch1 = ChannelSamples::from_codes((0..=255).collect(), scale, 1e6, 0.0);
        let bytes = encode_frame(&f);
        let decoded: Vec<f32> = bytes[HEADER_LEN..].chunks(4).map(le_f32).collect();
        assert_eq!(decoded, f.ch1.volts().samples);
    }
}
