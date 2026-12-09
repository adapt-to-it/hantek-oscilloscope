//! Endpoint WebSocket `/link` (protocollo in `link_proto`).

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::Extension;
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{ConnectInfo, State, WebSocketUpgrade};
use axum::response::Response;
use h6022_core::{ChannelSamples, Frame};
use h6022_dsp::Waveform;
use h6022_record::{Recorder, dir_size, recordings_dir};
use h6022_usb::CodeScale;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};
use tokio_util::sync::CancellationToken;

use crate::access::RemoteAccess;
use crate::link_proto::{
    ClientMsg, FrameMeta, LINK_PROTOCOL, LinkStatus, Quota, RecordStopResult, ServerMsg,
};
use crate::recordings::file_sha256;
use crate::tools::{begin_recording, record_summary_view, recording_view};
use crate::ws::{HEADER_LEN, MAGIC, MAGIC_U8, encode_frame_u8};
use crate::{AppState, RecorderSlot};

/// Intervallo con cui si costruisce lo stato per decidere se mandare `Status`.
const STATUS_TICK: Duration = Duration::from_millis(100);
/// Uno `Status` almeno ogni 250 ms, anche senza cambiamenti: il client ricava i frame/s dalle
/// statistiche e le interroga ogni 500 ms.
const STATUS_EVERY: Duration = Duration::from_millis(250);
/// Al massimo 60 frame al secondo.
const FRAME_TICK: Duration = Duration::from_micros(16_667);
/// Frame mandati e non ancora confermati, al massimo, per un client che manda `FrameAck`.
/// Due tengono il collegamento occupato mentre la conferma del primo torna indietro.
const FRAMES_UNACKED: usize = 2;

/// Frame mandati e non ancora confermati. Il limite vale dal primo `FrameAck`: un client che
/// non conferma riceve i frame come prima, e i frame restano nel buffer TCP del kernel.
#[derive(Debug, Default)]
struct AckWindow {
    active: bool,
    unacked: VecDeque<u64>,
}

impl AckWindow {
    /// Vero se si può mandare un altro frame.
    fn has_room(&self) -> bool {
        !self.active || self.unacked.len() < FRAMES_UNACKED
    }

    fn sent(&mut self, sequence: u64) {
        self.unacked.push_back(sequence);
        // Prima del primo ack servono solo gli ultimi: i più vecchi sono già arrivati o persi.
        if !self.active && self.unacked.len() > FRAMES_UNACKED {
            self.unacked.pop_front();
        }
    }

    /// Conferma `sequence` e tutti i frame precedenti.
    fn acked(&mut self, sequence: u64) {
        self.active = true;
        self.unacked.retain(|&seq| seq > sequence);
    }
}

/// Frame per il link: `[meta_len u32 LE][FrameMeta JSON][encode_frame_u8]`.
pub fn encode_link_frame(frame: &Frame) -> Vec<u8> {
    let meta = FrameMeta {
        sequence: frame.sequence,
        triggered: frame.triggered,
        trigger_sample: frame.trigger_sample,
        config: frame.config,
    };
    let meta_json = serde_json::to_vec(&meta).expect("FrameMeta serializza sempre");
    let mut out = Vec::with_capacity(4 + meta_json.len() + HEADER_LEN);
    out.extend_from_slice(&(meta_json.len() as u32).to_le_bytes());
    out.extend_from_slice(&meta_json);
    out.extend_from_slice(&encode_frame_u8(frame));
    out
}

/// Inverso di `encode_link_frame`; accetta campioni `H6022WS2` e `H6022WS1`.
pub fn decode_link_frame(bytes: &[u8]) -> Result<Frame, String> {
    let (len, rest) = bytes.split_first_chunk::<4>().ok_or("frame too short")?;
    let meta_len = u32::from_le_bytes(*len) as usize;
    let meta_bytes = rest.get(..meta_len).ok_or("metadata truncated")?;
    let meta: FrameMeta =
        serde_json::from_slice(meta_bytes).map_err(|e| format!("invalid metadata: {e}"))?;
    let mut channels = decode_channels(&rest[meta_len..])?.into_iter();
    let ch1 = channels.next().ok_or("no channel")?;
    let ch2 = channels.next();
    Ok(Frame {
        sequence: meta.sequence,
        ch1,
        ch2,
        triggered: meta.triggered,
        trigger_sample: meta.trigger_sample,
        config: meta.config,
    })
}

/// Decodifica intestazione e campioni di `encode_frame_u8` o `encode_frame`.
fn decode_channels(bytes: &[u8]) -> Result<Vec<ChannelSamples>, String> {
    if bytes.len() < HEADER_LEN {
        return Err("frame header truncated".into());
    }
    let magic = &bytes[..8];
    let wide = if magic == MAGIC_U8.as_slice() {
        true
    } else if magic == MAGIC.as_slice() {
        false
    } else {
        return Err("unknown frame magic".into());
    };
    let sample_rate = f64::from_le_bytes(read(bytes, 16)?);
    let t0 = f64::from_le_bytes(read(bytes, 24)?);
    let len = u32::from_le_bytes(read(bytes, 32)?) as usize;
    let count: usize = match bytes[36] {
        1 => 1,
        2 => 2,
        _ => return Err("invalid number of channels".into()),
    };
    // WS2: scala di 8 byte per canale, poi i codici. WS1: `len` f32 per canale.
    let per_channel = if wide {
        len.checked_add(8)
    } else {
        len.checked_mul(4)
    }
    .ok_or("frame too large")?;
    let body = &bytes[HEADER_LEN..];
    let expected = count.checked_mul(per_channel).ok_or("frame too large")?;
    if body.len() != expected {
        return Err("frame length does not match the header".into());
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let channel = if wide {
            let zero = f32::from_le_bytes(read(body, i * 8)?);
            let volts_per_code = f32::from_le_bytes(read(body, i * 8 + 4)?);
            let start = count * 8 + i * len;
            let codes = body[start..start + len].to_vec();
            let scale = CodeScale {
                zero,
                volts_per_code,
            };
            ChannelSamples::from_codes(codes, scale, sample_rate, t0)
        } else {
            let start = i * per_channel;
            let samples = body[start..start + per_channel]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect();
            ChannelSamples::from_volts(Waveform {
                samples,
                sample_rate,
                t0,
            })
        };
        out.push(channel);
    }
    Ok(out)
}

fn read<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], String> {
    bytes
        .get(at..at + N)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "frame header truncated".to_string())
}

/// Handler di `/link`.
pub async fn upgrade(
    State(state): State<AppState>,
    Extension(stop): Extension<CancellationToken>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    ws: WebSocketUpgrade,
) -> Response {
    // Come in `access`: senza ConnectInfo il client conta come remoto.
    let local = peer.is_some_and(|Extension(ConnectInfo(addr))| addr.ip().is_loopback());
    let remote = if local { None } else { state.remote.clone() };
    // I comandi sono JSON brevi e i frame vanno solo dal server al client: 1 MiB basta.
    ws.max_message_size(1 << 20)
        .on_upgrade(move |socket| session(socket, state, remote, stop))
}

async fn session(
    mut socket: WebSocket,
    state: AppState,
    remote: Option<Arc<RemoteAccess>>,
    stop: CancellationToken,
) {
    // Lo stato del saluto dice ancora se il server era inattivo: l'app mostra il risveglio.
    let mut sent = link_status(&state).await;
    let _awake = state.engine.hold();
    let hello = ServerMsg::Hello {
        version: env!("CARGO_PKG_VERSION").to_string(),
        protocol: LINK_PROTOCOL,
        source: state.source.to_string(),
        status: sent.clone(),
    };
    if !send(&mut socket, &hello).await {
        return;
    }
    let mut sent_at = Instant::now();
    let mut status_tick = interval(STATUS_TICK);
    status_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut frame_tick = interval(FRAME_TICK);
    frame_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    // Un solo frame alla volta in codifica: i frame intermedi non si accodano.
    let (done_tx, mut done_rx) = mpsc::channel::<(u64, Vec<u8>)>(1);
    let mut in_flight = false;
    let mut last_seq: Option<u64> = None;
    let mut window = AckWindow::default();
    // Le risposte di SetConfig, RecordStart e RecordStop arrivano da task separati: il loop
    // continua a mandare frame e stato mentre il comando lavora.
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<ServerMsg>();

    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = status_tick.tick() => {
                let current = link_status(&state).await;
                let changed = current.config != sent.config
                    || current.state != sent.state
                    || current.recording != sent.recording
                    || current.quota != sent.quota
                    || current.idle != sent.idle
                    || current.device != sent.device;
                if changed || sent_at.elapsed() >= STATUS_EVERY {
                    if !send(&mut socket, &ServerMsg::Status { status: current.clone() }).await {
                        break;
                    }
                    sent = current;
                    sent_at = Instant::now();
                }
            }
            _ = frame_tick.tick(), if !in_flight && window.has_room() => {
                let newer = |f: &Arc<Frame>| last_seq.is_none_or(|seq| f.sequence > seq);
                if let Some(frame) = state.engine.latest_frame().filter(newer) {
                    in_flight = true;
                    let seq = frame.sequence;
                    let tx = done_tx.clone();
                    tokio::task::spawn_blocking(move || {
                        // Il ricevitore può essere già chiuso se la sessione è finita.
                        let _ = tx.blocking_send((seq, encode_link_frame(&frame)));
                    });
                }
            }
            Some((seq, bytes)) = done_rx.recv() => {
                in_flight = false;
                last_seq = Some(seq);
                window.sent(seq);
                if socket.send(Message::Binary(bytes.into())).await.is_err() {
                    break;
                }
            }
            Some(reply) = reply_rx.recv() => {
                if !send(&mut socket, &reply).await {
                    break;
                }
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(text))) => {
                    let Ok(cmd) = serde_json::from_str::<ClientMsg>(&text) else {
                        continue;
                    };
                    match cmd {
                        // Istantanei e senza risposta: restano in ordine nel loop.
                        ClientMsg::Run => state.engine.run(),
                        ClientMsg::Pause => state.engine.pause(),
                        ClientMsg::FrameAck { sequence } => window.acked(sequence),
                        cmd => {
                            let state = state.clone();
                            let remote = remote.clone();
                            let tx = reply_tx.clone();
                            tokio::spawn(async move {
                                if let Some(reply) = command(cmd, &state, remote).await {
                                    // Il loop può essere finito: la risposta non serve più.
                                    let _ = tx.send(reply);
                                }
                            });
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}

/// Esegue un comando del client. `None` per i comandi senza risposta.
async fn command(
    cmd: ClientMsg,
    state: &AppState,
    remote: Option<Arc<RemoteAccess>>,
) -> Option<ServerMsg> {
    let (id, res) = match cmd {
        ClientMsg::Run => {
            state.engine.run();
            return None;
        }
        ClientMsg::Pause => {
            state.engine.pause();
            return None;
        }
        // Gestito nel loop della sessione.
        ClientMsg::FrameAck { .. } => return None,
        ClientMsg::SetConfig { id, config } => {
            let engine = state.engine.clone();
            let res = offload(move || {
                engine
                    .set_config(config)
                    .map(|()| Value::Null)
                    .map_err(|e| e.to_string())
            })
            .await;
            (id, res)
        }
        ClientMsg::RecordStart { id, params } => {
            let engine = state.engine.clone();
            let slot = state.recorder.clone();
            let res = offload(move || {
                let mut guard = lock_slot(&slot);
                let view = begin_recording(&mut guard, &engine, params, remote.as_deref())
                    .map_err(|e| e.message.to_string())?;
                serde_json::to_value(view).map_err(|e| e.to_string())
            })
            .await;
            (id, res)
        }
        ClientMsg::RecordStop { id } => {
            let slot = state.recorder.clone();
            let res = offload(move || {
                let recorder = lock_slot(&slot)
                    .take()
                    .ok_or_else(|| "no recording is active".to_string())?;
                // Lo stop aspetta il thread di scrittura e svuota i buffer su disco.
                let summary = recorder.stop().map_err(|e| e.to_string())?;
                let dir = recordings_dir().map_err(|e| e.to_string())?;
                let name = summary
                    .path
                    .strip_prefix(&dir)
                    .map_err(|_| "recording outside the folder".to_string())?
                    .to_string_lossy()
                    .into_owned();
                let bytes = std::fs::metadata(&summary.path)
                    .map_err(|e| e.to_string())?
                    .len();
                let sha256 = file_sha256(&summary.path).map_err(|e| e.to_string())?;
                let result = RecordStopResult {
                    summary: record_summary_view(summary),
                    name,
                    bytes,
                    sha256,
                };
                serde_json::to_value(result).map_err(|e| e.to_string())
            })
            .await;
            (id, res)
        }
    };
    let (error, result) = match res {
        Ok(value) => (None, value),
        Err(e) => (Some(e), Value::Null),
    };
    Some(ServerMsg::Reply { id, error, result })
}

async fn link_status(state: &AppState) -> LinkStatus {
    let recording = lock_slot(&state.recorder)
        .as_ref()
        .map(|r| recording_view(r.status()));
    LinkStatus {
        config: state.engine.config(),
        state: state.engine.state(),
        stats: state.engine.stats(),
        recording,
        quota: quota(state).await,
        idle: state.engine.is_idle(),
        device: state.engine.device_state(),
    }
}

/// Quota solo in modalità LAN: byte usati nella cartella delle registrazioni e limite.
async fn quota(state: &AppState) -> Option<Quota> {
    let total_bytes = state.remote.as_ref()?.quota_bytes;
    let used_bytes = tokio::task::spawn_blocking(|| recordings_dir().and_then(|d| dir_size(&d)))
        .await
        .ok()?
        .ok()?;
    Some(Quota {
        used_bytes,
        total_bytes,
    })
}

fn lock_slot(slot: &RecorderSlot) -> MutexGuard<'_, Option<Recorder>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Esegue `f` fuori dal thread tokio, perché codifica, hash e stop di file sono bloccanti.
async fn offload<F>(f: F) -> Result<Value, String>
where
    F: FnOnce() -> Result<Value, String> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

async fn send(socket: &mut WebSocket, msg: &ServerMsg) -> bool {
    match serde_json::to_string(msg) {
        Ok(text) => socket.send(Message::Text(text.into())).await.is_ok(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::time::Duration;

    use futures_util::{SinkExt, StreamExt};
    use h6022_core::sim::SimulatedSource;
    use h6022_core::{Engine, EngineConfig, Slope, TriggerConfig, TriggerKind, TriggerMode};
    use h6022_usb::{AcquisitionConfig, Channel, ChannelMode, Coupling, SampleRate, VoltageRange};
    use tokio_tungstenite::MaybeTlsStream;
    use tokio_tungstenite::tungstenite::Message as ClientFrame;

    use super::*;
    use crate::{ServerConfig, spawn};

    type Client = tokio_tungstenite::WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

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
                hysteresis: 0.1,
                holdoff: 0.0,
            },
            mode: TriggerMode::Auto,
            record_length: 1000,
            pretrigger: 0.25,
            probe: [1.0, 1.0],
        }
    }

    #[test]
    fn round_trip_u8_con_meta() {
        let frame = Frame {
            sequence: 42,
            ch1: ChannelSamples::from_codes(
                vec![0, 127, 255, 3],
                CodeScale {
                    zero: 127.5,
                    volts_per_code: 0.02,
                },
                1e6,
                -0.001,
            ),
            ch2: Some(ChannelSamples::from_codes(
                vec![1, 2, 3, 4],
                CodeScale {
                    zero: 128.0,
                    volts_per_code: 0.04,
                },
                1e6,
                -0.001,
            )),
            triggered: true,
            trigger_sample: Some(99),
            config: config(),
        };
        let back = decode_link_frame(&encode_link_frame(&frame)).unwrap();
        assert_eq!(back, frame);
        assert!(back.ch1.codes().is_some());
    }

    #[test]
    fn round_trip_f32_con_meta() {
        let frame = Frame {
            sequence: 7,
            ch1: ChannelSamples::from_volts(Waveform {
                samples: vec![0.0, 1.5, -2.25],
                sample_rate: 1e6,
                t0: -0.001,
            }),
            ch2: None,
            triggered: false,
            trigger_sample: None,
            config: config(),
        };
        let back = decode_link_frame(&encode_link_frame(&frame)).unwrap();
        assert_eq!(back, frame);
        assert!(back.ch1.codes().is_none());
    }

    #[test]
    fn decode_rifiuta_input_corrotto() {
        assert!(decode_link_frame(&[1, 2]).is_err());
        let frame = Frame {
            sequence: 1,
            ch1: ChannelSamples::from_codes(
                vec![1, 2, 3],
                CodeScale {
                    zero: 128.0,
                    volts_per_code: 0.04,
                },
                1e6,
                0.0,
            ),
            ch2: None,
            triggered: false,
            trigger_sample: None,
            config: config(),
        };
        let bytes = encode_link_frame(&frame);
        assert!(decode_link_frame(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn finestra_senza_ack_non_limita() {
        let mut window = AckWindow::default();
        for seq in 1..=10 {
            assert!(window.has_room());
            window.sent(seq);
        }
        assert_eq!(window.unacked.len(), FRAMES_UNACKED);
    }

    #[test]
    fn finestra_con_ack_tiene_due_frame_in_viaggio() {
        let mut window = AckWindow::default();
        window.sent(1);
        window.sent(4);
        window.sent(9);
        window.acked(4);
        // Resta il 9: c'è posto per un altro.
        assert!(window.has_room());
        window.sent(12);
        assert!(!window.has_room());
        // Un ack cumulativo libera tutti i precedenti, anche quelli mai confermati uno per uno.
        window.acked(12);
        assert!(window.has_room());
        assert!(window.unacked.is_empty());
    }

    async fn next_frame(ws: &mut Client) -> Frame {
        loop {
            let msg = ws
                .next()
                .await
                .expect("connessione chiusa")
                .expect("errore WebSocket");
            if let ClientFrame::Binary(bytes) = msg {
                return decode_link_frame(&bytes).expect("frame decodificabile");
            }
        }
    }

    #[tokio::test]
    async fn sessione_con_ack_si_ferma_a_due_frame_non_confermati() {
        let engine = Engine::start(Box::new(SimulatedSource::bench_default()), config()).unwrap();
        let addr = SocketAddr::from(([127, 0, 0, 1], 0));
        let server = spawn(
            engine.clone(),
            "simulator",
            ServerConfig { addr, remote: None },
        )
        .unwrap();
        let url = format!("ws://{}/link", server.addr());
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let wait = Duration::from_secs(5);
        let ack = |sequence| {
            ClientFrame::Text(
                serde_json::to_string(&ClientMsg::FrameAck { sequence })
                    .unwrap()
                    .into(),
            )
        };

        let first = tokio::time::timeout(wait, next_frame(&mut ws))
            .await
            .expect("frame");
        ws.send(ack(first.sequence)).await.unwrap();
        // Prima che l'ack arrivi il server non ha limiti e può aver mandato qualche frame in più;
        // dopo ne manda al massimo `FRAMES_UNACKED` e si ferma, perché il test non conferma.
        let mut last = first.sequence;
        let mut seen = 0;
        while let Ok(frame) =
            tokio::time::timeout(Duration::from_millis(500), next_frame(&mut ws)).await
        {
            assert!(frame.sequence > last);
            last = frame.sequence;
            seen += 1;
            assert!(seen <= 2 * FRAMES_UNACKED, "il server non si ferma");
        }
        assert!(seen >= 1, "nessun frame dopo l'ack");

        // Confermato l'ultimo, i frame ripartono.
        ws.send(ack(last)).await.unwrap();
        let next = tokio::time::timeout(wait, next_frame(&mut ws))
            .await
            .expect("frame dopo l'ack");
        assert!(next.sequence > last);

        drop(ws);
        tokio::task::spawn_blocking(move || server.shutdown())
            .await
            .unwrap();
    }

    async fn until(ws: &mut Client, mut want: impl FnMut(&ServerMsg) -> bool) -> ServerMsg {
        loop {
            let frame = ws
                .next()
                .await
                .expect("connessione chiusa")
                .expect("errore WebSocket");
            if let ClientFrame::Text(text) = frame {
                let msg: ServerMsg = serde_json::from_str(&text).expect("ServerMsg valido");
                if want(&msg) {
                    return msg;
                }
            }
        }
    }

    #[tokio::test]
    async fn sessione_hello_frame_e_setconfig() {
        let engine = Engine::start(Box::new(SimulatedSource::bench_default()), config()).unwrap();
        let addr = SocketAddr::from(([127, 0, 0, 1], 0));
        let server = spawn(
            engine.clone(),
            "simulator",
            ServerConfig { addr, remote: None },
        )
        .unwrap();
        let url = format!("ws://{}/link", server.addr());
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let wait = Duration::from_secs(5);

        let hello = tokio::time::timeout(
            wait,
            until(&mut ws, |m| matches!(m, ServerMsg::Hello { .. })),
        )
        .await
        .expect("Hello");
        assert!(matches!(
            hello,
            ServerMsg::Hello {
                protocol: LINK_PROTOCOL,
                ..
            }
        ));

        let bin = tokio::time::timeout(wait, async {
            loop {
                if let Some(bytes) = ws.next().await.and_then(|m| m.ok()).and_then(|m| match m {
                    ClientFrame::Binary(b) => Some(b),
                    _ => None,
                }) {
                    return bytes;
                }
            }
        })
        .await
        .expect("frame binario");
        decode_link_frame(&bin).expect("frame decodificabile");

        let mut next = config();
        next.record_length = 2000;
        let cmd = serde_json::to_string(&ClientMsg::SetConfig {
            id: 7,
            config: next,
        })
        .unwrap();
        ws.send(ClientFrame::Text(cmd.into())).await.unwrap();
        let reply = tokio::time::timeout(
            wait,
            until(&mut ws, |m| matches!(m, ServerMsg::Reply { id: 7, .. })),
        )
        .await
        .expect("Reply");
        match reply {
            ServerMsg::Reply { error, .. } => assert!(error.is_none(), "{error:?}"),
            other => panic!("risposta inattesa: {other:?}"),
        }

        let status = tokio::time::timeout(
            wait,
            until(&mut ws, |m| {
                matches!(m, ServerMsg::Status { status } if status.config.record_length == 2000)
            }),
        )
        .await
        .expect("Status con la nuova configurazione");
        assert!(matches!(status, ServerMsg::Status { .. }));

        drop(ws);
        tokio::task::spawn_blocking(move || server.shutdown())
            .await
            .unwrap();
    }
}
