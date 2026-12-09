//! Client di un server h6022 in LAN: motore remoto via `/link`, file via `/recordings`.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use futures_util::{FutureExt, SinkExt, StreamExt};
use h6022_core::{
    CoreError, CoreResult, DeviceState, DriverCommand, Engine, EngineDriver, EngineHandle,
};
use h6022_server::api::{RecordParams, RecordingView};
use h6022_server::link::decode_link_frame;
use h6022_server::link_proto::{
    ClientMsg, LINK_PROTOCOL, LinkStatus, Quota, RecordStopResult, RemoteRecording, ServerMsg,
};
use reqwest::header::{CONTENT_RANGE, RANGE};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{AUTHORIZATION, HeaderValue};
use tokio_tungstenite::tungstenite::{self, Message as WsMessage};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

/// Attesa massima per `/health` e per l'apertura di `/link`.
const HEALTH_WAIT: Duration = Duration::from_secs(2);
/// Attesa massima per il messaggio `Hello`.
const HELLO_WAIT: Duration = Duration::from_secs(5);
/// Attesa massima per la `Reply` di `RecordStart` e delle altre richieste.
const REPLY_WAIT: Duration = Duration::from_secs(10);
/// Attesa massima per la `Reply` di `RecordStop`: il server calcola lo SHA-256 del file.
const STOP_WAIT: Duration = Duration::from_secs(300);
/// Intervallo tra due tentativi di riconnessione.
const RETRY_EVERY: Duration = Duration::from_secs(2);
/// Ogni quanto il thread del link controlla comandi, messaggi e riconnessione.
const TICK: Duration = Duration::from_millis(10);
pub(crate) const UNREACHABLE: &str = "server unreachable";
const BAD_TOKEN: &str = "token missing or wrong";

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Indirizzo e token di un server remoto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTarget {
    pub host: String,
    pub port: u16,
    pub token: Option<String>,
}

/// Stato del collegamento letto dai comandi.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkState {
    /// Falso mentre il client si riconnette.
    pub connected: bool,
    /// "hardware" o "simulator" sul server.
    pub source: String,
    pub version: String,
    pub recording: Option<RecordingView>,
    pub quota: Option<Quota>,
    /// Il server era inattivo senza client e sta riavviando lo stream USB.
    pub waking: bool,
    /// L'Hantek del server non è collegato.
    pub device: DeviceState,
}

/// Collegamento attivo. Si riconnette da solo finché non viene chiuso.
pub struct RemoteLink {
    target: RemoteTarget,
    engine: EngineHandle,
    state: Arc<Mutex<LinkState>>,
    commands: Sender<Command>,
    thread: Mutex<Option<thread::JoinHandle<()>>>,
}

/// Richieste dal `RemoteLink` al thread del link.
enum Command {
    Record(RecordCmd, Sender<Result<Value, String>>),
    Close,
}

enum RecordCmd {
    Start(RecordParams),
    Stop,
}

impl RecordCmd {
    /// Attesa della `Reply`: lo `RecordStop` può richiedere minuti.
    fn wait(&self) -> Duration {
        match self {
            RecordCmd::Start(_) => REPLY_WAIT,
            RecordCmd::Stop => STOP_WAIT,
        }
    }
}

/// Chi attende la `Reply` di un messaggio con `id`.
enum Waiter {
    Config(Sender<CoreResult<()>>),
    Record(Sender<Result<Value, String>>),
}

impl Waiter {
    /// Fallisce la richiesta. Un `set_config` in attesa riceve `CoreError::Stopped`.
    fn fail(self, reason: &str) {
        match self {
            Waiter::Config(reply) => {
                let _ = reply.send(Err(CoreError::Stopped));
            }
            Waiter::Record(reply) => {
                let _ = reply.send(Err(reason.to_string()));
            }
        }
    }
}

/// Collegamento aperto: socket, `Hello` e stato iniziale del server.
struct Opened {
    ws: Ws,
    version: String,
    source: String,
    status: LinkStatus,
}

/// Stato del thread del link: possiede il driver e il socket.
struct Link {
    target: RemoteTarget,
    driver: EngineDriver,
    state: Arc<Mutex<LinkState>>,
    ws: Option<Ws>,
    next_id: u64,
    next_retry: Instant,
    /// Richiesta, attesa massima e chi attende la risposta.
    pending: HashMap<u64, (Instant, Duration, Waiter)>,
    /// Ultimo frame ricevuto e non ancora confermato con `FrameAck`.
    unacked: Option<u64>,
}

/// Verifica `/health` (token, versione), apre `/link`, attende `Hello` e avvia il thread del link.
pub fn connect(target: &RemoteTarget) -> Result<RemoteLink, String> {
    // Runtime creato e, se l'handshake fallisce, distrutto fuori dal runtime del comando:
    // distruggerlo in un contesto async manda tokio in panico.
    let (runtime, opened) = off_runtime(|| {
        let runtime = new_runtime()?;
        let opened = runtime.block_on(handshake(target))?;
        Ok::<_, String>((runtime, opened))
    })?;
    let (engine, driver) = Engine::driven(opened.status.config);
    let state = Arc::new(Mutex::new(LinkState {
        connected: true,
        source: opened.source.clone(),
        version: opened.version.clone(),
        recording: opened.status.recording.clone(),
        quota: opened.status.quota,
        waking: opened.status.idle,
        device: opened.status.device,
    }));
    let (commands, inbox) = mpsc::channel();
    let link = Link {
        target: target.clone(),
        driver,
        state: Arc::clone(&state),
        ws: Some(opened.ws),
        next_id: 0,
        next_retry: Instant::now(),
        pending: HashMap::new(),
        unacked: None,
    };
    // Il socket è stato aperto nel runtime che ora gira nel thread: il runtime si sposta con lui.
    let thread = thread::Builder::new()
        .name("h6022-link".into())
        .spawn(move || runtime.block_on(link.run(inbox)))
        .map_err(|e| format!("link thread: {e}"))?;
    Ok(RemoteLink {
        target: target.clone(),
        engine,
        state,
        commands,
        thread: Mutex::new(Some(thread)),
    })
}

impl RemoteLink {
    pub fn target(&self) -> &RemoteTarget {
        &self.target
    }

    /// Handle pilotato dal link: lo stesso per tutta la vita del collegamento.
    pub fn engine(&self) -> EngineHandle {
        self.engine.clone()
    }

    pub fn state(&self) -> LinkState {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.clone()
    }

    pub fn record_start(&self, params: RecordParams) -> Result<RecordingView, String> {
        let value = self.request(RecordCmd::Start(params))?;
        serde_json::from_value(value).map_err(|e| format!("invalid response: {e}"))
    }

    pub fn record_stop(&self) -> Result<RecordStopResult, String> {
        let value = self.request(RecordCmd::Stop)?;
        serde_json::from_value(value).map_err(|e| format!("invalid response: {e}"))
    }

    fn request(&self, cmd: RecordCmd) -> Result<Value, String> {
        let wait = cmd.wait();
        let (reply, answer) = mpsc::channel();
        self.commands
            .send(Command::Record(cmd, reply))
            .map_err(|_| "link closed".to_string())?;
        answer
            .recv_timeout(wait)
            .map_err(|_| "no response from the server".to_string())?
    }

    /// Chiude il link e il motore. Si chiama anche sul `RemoteLink` condiviso: il thread si ferma da solo.
    pub fn close(&self) {
        let _ = self.commands.send(Command::Close);
        let thread = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

impl Link {
    /// Ciclo del thread: comandi dal driver, richieste dal `RemoteLink`, messaggi del server.
    async fn run(mut self, inbox: Receiver<Command>) {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tick.tick().await;
            while let Some(command) = self.driver.recv_timeout(Duration::ZERO) {
                match command {
                    DriverCommand::SetConfig(config, reply) => {
                        let id = self.new_id();
                        if self.send(&ClientMsg::SetConfig { id, config }).await {
                            self.pending
                                .insert(id, (Instant::now(), REPLY_WAIT, Waiter::Config(reply)));
                        } else {
                            let _ = reply.send(Err(CoreError::Stopped));
                        }
                    }
                    DriverCommand::Run => {
                        self.send(&ClientMsg::Run).await;
                    }
                    DriverCommand::Pause => {
                        self.send(&ClientMsg::Pause).await;
                    }
                    DriverCommand::Shutdown => {
                        self.finish();
                        return;
                    }
                }
            }
            loop {
                match inbox.try_recv() {
                    Ok(Command::Record(cmd, reply)) => self.record(cmd, reply).await,
                    Ok(Command::Close) | Err(TryRecvError::Disconnected) => {
                        self.finish();
                        return;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            self.receive();
            // Un ack per tutti i frame letti in questo giro: conferma anche i precedenti.
            if let Some(sequence) = self.unacked.take() {
                self.send(&ClientMsg::FrameAck { sequence }).await;
            }
            self.expire();
            if self.ws.is_none() {
                self.reconnect().await;
            }
        }
    }

    async fn record(&mut self, cmd: RecordCmd, reply: Sender<Result<Value, String>>) {
        let id = self.new_id();
        let wait = cmd.wait();
        let msg = match cmd {
            RecordCmd::Start(params) => ClientMsg::RecordStart { id, params },
            RecordCmd::Stop => ClientMsg::RecordStop { id },
        };
        if self.send(&msg).await {
            self.pending
                .insert(id, (Instant::now(), wait, Waiter::Record(reply)));
        } else {
            let _ = reply.send(Err("link not active".to_string()));
        }
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Manda un messaggio di testo. Falso se non c'è socket o l'invio fallisce.
    async fn send(&mut self, msg: &ClientMsg) -> bool {
        let Some(ws) = self.ws.as_mut() else {
            return false;
        };
        let text = serde_json::to_string(msg).expect("ClientMsg serializza sempre");
        if ws.send(WsMessage::Text(text.into())).await.is_ok() {
            return true;
        }
        self.lost();
        false
    }

    /// Legge i messaggi già arrivati senza attendere.
    fn receive(&mut self) {
        loop {
            let Some(ws) = self.ws.as_mut() else {
                return;
            };
            match ws.next().now_or_never() {
                None => return,
                Some(Some(Ok(msg))) => {
                    if !self.handle(msg) {
                        self.lost();
                        return;
                    }
                }
                Some(_) => {
                    self.lost();
                    return;
                }
            }
        }
    }

    /// Smista un messaggio del server. Falso se il server ha chiuso il collegamento.
    fn handle(&mut self, msg: WsMessage) -> bool {
        match msg {
            WsMessage::Text(text) => match serde_json::from_str::<ServerMsg>(&text) {
                Ok(ServerMsg::Status { status }) => self.apply(status),
                Ok(ServerMsg::Reply { id, error, result }) => self.resolve(id, error, result),
                Ok(ServerMsg::Hello { .. }) => {}
                Err(e) => eprintln!("link: invalid message: {e}"),
            },
            WsMessage::Binary(bytes) => match decode_link_frame(&bytes) {
                Ok(frame) => {
                    self.unacked = Some(frame.sequence);
                    self.driver.publish(frame);
                }
                Err(e) => eprintln!("link: invalid frame: {e}"),
            },
            WsMessage::Close(_) => return false,
            _ => {}
        }
        true
    }

    fn apply(&self, status: LinkStatus) {
        self.driver
            .update(status.config, status.state, status.device, status.stats);
        self.set_state(|s| {
            s.recording = status.recording;
            s.quota = status.quota;
            s.waking = status.idle;
            s.device = status.device;
        });
    }

    fn resolve(&mut self, id: u64, error: Option<String>, result: Value) {
        let Some((_, _, waiter)) = self.pending.remove(&id) else {
            return;
        };
        match waiter {
            Waiter::Config(reply) => {
                let outcome = match error {
                    Some(e) => Err(CoreError::InvalidConfig(e)),
                    None => Ok(()),
                };
                let _ = reply.send(outcome);
            }
            Waiter::Record(reply) => {
                let _ = reply.send(error.map_or(Ok(result), Err));
            }
        }
    }

    /// Fallisce le richieste in attesa e programma la riconnessione.
    fn lost(&mut self) {
        self.ws = None;
        self.next_retry = Instant::now() + RETRY_EVERY;
        self.set_state(|s| s.connected = false);
        for (_, (_, _, waiter)) in self.pending.drain() {
            waiter.fail("link lost");
        }
    }

    /// Richieste senza risposta entro il loro tempo massimo.
    fn expire(&mut self) {
        let late: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, (at, wait, _))| at.elapsed() >= *wait)
            .map(|(id, _)| *id)
            .collect();
        for id in late {
            if let Some((_, _, waiter)) = self.pending.remove(&id) {
                waiter.fail("no response from the server");
            }
        }
    }

    async fn reconnect(&mut self) {
        if Instant::now() < self.next_retry {
            return;
        }
        match open_socket(&self.target).await {
            Ok(opened) => {
                self.set_state(|s| {
                    s.connected = true;
                    s.source = opened.source.clone();
                    s.version = opened.version.clone();
                });
                self.apply(opened.status);
                self.ws = Some(opened.ws);
            }
            Err(_) => self.next_retry = Instant::now() + RETRY_EVERY,
        }
    }

    /// Chiude il collegamento e il motore.
    fn finish(&mut self) {
        self.lost();
        self.driver.close();
    }

    fn set_state(&self, change: impl FnOnce(&mut LinkState)) {
        change(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

/// `/health` poi `/link`: il primo errore è quello da mostrare.
async fn handshake(target: &RemoteTarget) -> Result<Opened, String> {
    check_health(target).await?;
    open_socket(target).await
}

async fn check_health(target: &RemoteTarget) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(HEALTH_WAIT)
        .build()
        .map_err(|e| format!("client HTTP: {e}"))?;
    let res = authorized(target, client.get(base_url(target, "/health")))
        .send()
        .await
        .map_err(|_| UNREACHABLE.to_string())?;
    check(res).await.map(|_| ())
}

/// Apre `/link` con il token e attende `Hello`, entro `HELLO_WAIT`.
async fn open_socket(target: &RemoteTarget) -> Result<Opened, String> {
    let mut request = format!("ws://{}:{}/link", target.host, target.port)
        .into_client_request()
        .map_err(|e| format!("invalid address: {e}"))?;
    if let Some(token) = &target.token {
        let value = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|e| format!("invalid token: {e}"))?;
        request.headers_mut().insert(AUTHORIZATION, value);
    }
    let (mut ws, _) = tokio::time::timeout(HELLO_WAIT, connect_async(request))
        .await
        .map_err(|_| UNREACHABLE.to_string())?
        .map_err(connect_error)?;
    let (version, protocol, source, status) = tokio::time::timeout(HELLO_WAIT, read_hello(&mut ws))
        .await
        .map_err(|_| "Hello not received within 5 seconds".to_string())??;
    if protocol != LINK_PROTOCOL {
        return Err(format!(
            "protocol {protocol} not supported: {LINK_PROTOCOL} is required"
        ));
    }
    Ok(Opened {
        ws,
        version,
        source,
        status,
    })
}

async fn read_hello(ws: &mut Ws) -> Result<(String, u32, String, LinkStatus), String> {
    while let Some(msg) = ws.next().await {
        if let WsMessage::Text(text) = msg.map_err(|e| e.to_string())?
            && let Ok(ServerMsg::Hello {
                version,
                protocol,
                source,
                status,
            }) = serde_json::from_str(&text)
        {
            return Ok((version, protocol, source, status));
        }
    }
    Err("connection closed before Hello".to_string())
}

fn connect_error(err: tungstenite::Error) -> String {
    match err {
        tungstenite::Error::Http(res) if res.status().as_u16() == 401 => BAD_TOKEN.to_string(),
        other => format!("/link connection failed: {other}"),
    }
}

pub fn list_recordings(target: &RemoteTarget) -> Result<Vec<RemoteRecording>, String> {
    off_runtime(|| new_runtime()?.block_on(list_async(target)))
}

async fn list_async(target: &RemoteTarget) -> Result<Vec<RemoteRecording>, String> {
    let res = authorized(target, client()?.get(base_url(target, "/recordings")))
        .send()
        .await
        .map_err(|_| UNREACHABLE.to_string())?;
    let body = check(res).await?.bytes().await.map_err(|e| e.to_string())?;
    serde_json::from_slice(&body).map_err(|e| format!("invalid list: {e}"))
}

/// Tentativi per uno scaricamento: dopo un'interruzione si riprende dal `.part`.
pub const DOWNLOAD_ATTEMPTS: u32 = 10;

/// Senza byte in arrivo per questo tempo la connessione è data per caduta e si riprende.
const READ_STALL: Duration = Duration::from_secs(30);

/// Scarica `name` in `dest`, riprendendo da `dest` + ".part" se esiste. Se la connessione cade
/// riprende dal `.part`, fino a `DOWNLOAD_ATTEMPTS` tentativi. Controlla lo SHA-256 se indicato:
/// se un file ripreso non lo rispetta, riscarica una volta da zero.
/// `progress(scaricati, totali, tentativo)`, con il tentativo da 1. Restituisce i byte del file.
pub fn download(
    target: &RemoteTarget,
    name: &str,
    dest: &Path,
    sha256: Option<&str>,
    progress: &(dyn Fn(u64, u64, u32) + Sync),
) -> Result<u64, String> {
    check_name(name)?;
    off_runtime(|| download_here(target, name, dest, sha256, progress, retry_wait))
}

/// Attesa prima del tentativo `attempt` (da 2): 1, 2, 4, 8 s, poi 15 s.
fn retry_wait(attempt: u32) -> Duration {
    Duration::from_secs((1u64 << (attempt - 2).min(4)).min(15))
}

fn download_here(
    target: &RemoteTarget,
    name: &str,
    dest: &Path,
    sha256: Option<&str>,
    progress: &(dyn Fn(u64, u64, u32) + Sync),
    wait: fn(u32) -> Duration,
) -> Result<u64, String> {
    let part = part_path(dest);
    let runtime = new_runtime()?;
    let started_from_part = fs::metadata(&part).map(|m| m.len() > 0).unwrap_or(false);
    let resumed = fetch_retrying(&runtime, target, name, &part, progress, wait)?;
    let mut checked = verify(&part, sha256);
    if checked.is_err() && (started_from_part || resumed) {
        // Il file ripreso non torna: si riparte da zero, una sola volta.
        let _ = fs::remove_file(&part);
        fetch_retrying(&runtime, target, name, &part, progress, wait)?;
        checked = verify(&part, sha256);
    }
    if let Err(e) = checked {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    let bytes = fs::metadata(&part)
        .map(|m| m.len())
        .map_err(|e| format!("read {}: {e}", part.display()))?;
    fs::rename(&part, dest).map_err(|e| format!("move to {}: {e}", dest.display()))?;
    Ok(bytes)
}

fn verify(part: &Path, sha256: Option<&str>) -> Result<(), String> {
    let Some(expected) = sha256 else {
        return Ok(());
    };
    let actual = file_sha256(part)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "SHA-256 mismatch: expected {expected}, got {actual}"
        ))
    }
}

/// Esito di un tentativo fallito: `Retry` per una connessione caduta o un server momentaneamente
/// irraggiungibile, `Stop` per gli errori che un nuovo tentativo non cambia (token, file assente).
#[derive(Debug)]
enum FetchError {
    Retry(String),
    Stop(String),
}

/// Scarica in `part` riprendendo da quanto già scritto, fino a `DOWNLOAD_ATTEMPTS` tentativi con
/// l'attesa `wait(tentativo)` tra uno e l'altro. Vero se almeno un tentativo è ripartito da un
/// `.part` scritto in questa chiamata.
fn fetch_retrying(
    runtime: &tokio::runtime::Runtime,
    target: &RemoteTarget,
    name: &str,
    part: &Path,
    progress: &(dyn Fn(u64, u64, u32) + Sync),
    wait: fn(u32) -> Duration,
) -> Result<bool, String> {
    let mut resumed = false;
    for attempt in 1..=DOWNLOAD_ATTEMPTS {
        if attempt > 1 {
            std::thread::sleep(wait(attempt));
        }
        let have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
        resumed |= attempt > 1 && have > 0;
        let step = |done, total| progress(done, total, attempt);
        match runtime.block_on(fetch(target, name, part, have, &step)) {
            Ok(()) => return Ok(resumed),
            Err(FetchError::Retry(e)) if attempt < DOWNLOAD_ATTEMPTS => {
                eprintln!("h6022: download {name}, attempt {attempt}/{DOWNLOAD_ATTEMPTS}: {e}");
            }
            Err(FetchError::Retry(e)) => {
                return Err(format!("{e} (after {DOWNLOAD_ATTEMPTS} attempts)"));
            }
            Err(FetchError::Stop(e)) => return Err(e),
        }
    }
    unreachable!("the last attempt returns")
}

/// Scrive in `part` dal byte `have`, o da zero se il server non riprende. Con `have` pari alla
/// lunghezza del file sul server (416) non scrive nulla: il `.part` è già completo.
async fn fetch(
    target: &RemoteTarget,
    name: &str,
    part: &Path,
    have: u64,
    progress: &dyn Fn(u64, u64),
) -> Result<(), FetchError> {
    let mut res = get(target, name, have).await.map_err(FetchError::Retry)?;
    if res.status().as_u16() == 416 {
        if have > 0 && content_range_total(&res) == Some(have) {
            return Ok(());
        }
        // Il .part è oltre la fine del file sul server: si riparte da zero al prossimo tentativo.
        let _ = fs::remove_file(part);
        return Err(FetchError::Retry("invalid resume: retry the download".to_string()));
    }
    let mut resumed = have > 0 && res.status().as_u16() == 206;
    if resumed && content_range_start(&res) != Some(have) {
        // Il server riparte da un altro byte: si riscarica tutto da zero.
        res = get(target, name, 0).await.map_err(FetchError::Retry)?;
        resumed = false;
    }
    // Un 5xx è del server, forse momentaneo: si riprova. Gli altri codici non cambiano riprovando.
    let server_side = res.status().is_server_error();
    let res = check(res).await.map_err(|e| {
        if server_side {
            FetchError::Retry(e)
        } else {
            FetchError::Stop(e)
        }
    })?;
    let base = if resumed { have } else { 0 };
    let total = base + res.content_length().unwrap_or(0);
    let opened = if resumed {
        OpenOptions::new().append(true).open(part)
    } else {
        File::create(part)
    };
    let mut file = opened.map_err(|e| FetchError::Stop(format!("file {}: {e}", part.display())))?;
    let write_error = |e: std::io::Error| FetchError::Stop(format!("write {}: {e}", part.display()));
    let mut done = base;
    progress(done, total);
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| FetchError::Retry(format!("download interrupted: {e}")))?;
        file.write_all(&chunk).map_err(write_error)?;
        done += chunk.len() as u64;
        progress(done, total);
    }
    file.flush().map_err(write_error)?;
    // Meno byte di quelli annunciati: la connessione si è chiusa prima della fine.
    if done < total {
        return Err(FetchError::Retry(format!(
            "download interrupted: {done} of {total} bytes"
        )));
    }
    Ok(())
}

/// GET di `name`, da `have` se è maggiore di zero.
async fn get(target: &RemoteTarget, name: &str, have: u64) -> Result<reqwest::Response, String> {
    let mut request = authorized(
        target,
        client()?.get(base_url(target, &format!("/recordings/{name}"))),
    );
    if have > 0 {
        request = request.header(RANGE, format!("bytes={have}-"));
    }
    request.send().await.map_err(|_| UNREACHABLE.to_string())
}

/// Byte iniziale di un `Content-Range: bytes inizio-fine/totale` (206).
fn content_range_start(res: &reqwest::Response) -> Option<u64> {
    let value = res.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    value
        .strip_prefix("bytes ")?
        .split('-')
        .next()?
        .parse()
        .ok()
}

/// Lunghezza totale da `Content-Range`: `bytes */totale` (416) o `bytes inizio-fine/totale` (206).
fn content_range_total(res: &reqwest::Response) -> Option<u64> {
    let value = res.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    value.rsplit('/').next()?.parse().ok()
}

pub fn delete_recording(target: &RemoteTarget, name: &str) -> Result<(), String> {
    check_name(name)?;
    off_runtime(|| new_runtime()?.block_on(delete_async(target, name)))
}

async fn delete_async(target: &RemoteTarget, name: &str) -> Result<(), String> {
    let res = authorized(
        target,
        client()?.delete(base_url(target, &format!("/recordings/{name}"))),
    )
    .send()
    .await
    .map_err(|_| UNREACHABLE.to_string())?;
    check(res).await.map(|_| ())
}

/// Runtime piccolo per le chiamate HTTP bloccanti dei comandi.
/// Esegue `f` su un thread senza runtime tokio: i comandi Tauri `async` girano dentro il runtime
/// di Tauri, dove `block_on` su un runtime nuovo va in panic.
fn off_runtime<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        scope
            .spawn(f)
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

fn new_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("runtime: {e}"))
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .read_timeout(READ_STALL)
        .build()
        .map_err(|e| format!("client HTTP: {e}"))
}

fn base_url(target: &RemoteTarget, path: &str) -> String {
    format!("http://{}:{}{}", target.host, target.port, path)
}

fn authorized(target: &RemoteTarget, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    match &target.token {
        Some(token) => request.bearer_auth(token),
        None => request,
    }
}

/// Esito HTTP: 2xx passa, 401 è il token, il resto riporta il corpo della risposta.
async fn check(res: reqwest::Response) -> Result<reqwest::Response, String> {
    let status = res.status();
    if status.is_success() {
        return Ok(res);
    }
    if status.as_u16() == 401 {
        return Err(BAD_TOKEN.to_string());
    }
    let body = res.bytes().await.unwrap_or_default();
    Err(format!(
        "{status}: {}",
        String::from_utf8_lossy(&body).trim()
    ))
}

/// Il nome è un solo componente del percorso: niente separatori, `?`, `#`, `%` o controlli.
fn check_name(name: &str) -> Result<(), String> {
    let bad = name.is_empty()
        || name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '?' | '#' | '%') || c.is_control());
    if bad {
        Err(format!("invalid recording name: {name:?}"))
    } else {
        Ok(())
    }
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(|e| format!("read {}: {e}", path.display()))?;
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    use h6022_core::sim::SimulatedSource;
    use h6022_server::{ServerConfig, spawn};
    use h6022_view::settings::ViewSettings;

    use super::*;

    #[test]
    fn server_che_accetta_ma_non_risponde_fallisce_entro_pochi_secondi() {
        // Accetta il TCP e tiene aperte le connessioni senza rispondere, come un firewall in attesa.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming() {
                held.push(stream);
            }
        });
        let target = RemoteTarget {
            host: "127.0.0.1".into(),
            port,
            token: Some("x".into()),
        };
        let start = Instant::now();
        let err = connect(&target).err().expect("deve fallire");
        assert_eq!(err, UNREACHABLE);
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn collegamento_fallito_dentro_un_runtime_restituisce_errore_senza_panico() {
        // I comandi Tauri `async` girano dentro un runtime tokio: lì il runtime del link
        // non va distrutto, altrimenti tokio va in panico e la Promise della UI resta appesa.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let target = RemoteTarget {
            host: "127.0.0.1".into(),
            port,
            token: None,
        };
        let outer = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = outer.block_on(async { connect(&target).map(|_| ()) });
        assert_eq!(result, Err(UNREACHABLE.to_string()));
    }

    fn wait_for(mut cond: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(5);
        while !cond() {
            assert!(Instant::now() < until, "condizione non raggiunta in 5 s");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn sha_of(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Server di prova su una porta libera, con un motore simulato.
    fn test_server() -> (EngineHandle, h6022_server::ServerHandle, RemoteTarget) {
        let engine = Engine::start(
            Box::new(SimulatedSource::bench_default()),
            ViewSettings::default().initial_config(),
        )
        .unwrap();
        let server = spawn(
            engine.clone(),
            "simulator",
            ServerConfig {
                addr: SocketAddr::from(([127, 0, 0, 1], 0)),
                remote: None,
            },
        )
        .unwrap();
        let target = RemoteTarget {
            host: "127.0.0.1".into(),
            port: server.addr().port(),
            token: None,
        };
        (engine, server, target)
    }

    #[test]
    fn collegamento_frame_e_set_config() {
        let engine = Engine::start(
            Box::new(SimulatedSource::bench_default()),
            ViewSettings::default().initial_config(),
        )
        .unwrap();
        let server = spawn(
            engine.clone(),
            "simulator",
            ServerConfig {
                addr: SocketAddr::from(([127, 0, 0, 1], 0)),
                remote: None,
            },
        )
        .unwrap();
        let target = RemoteTarget {
            host: "127.0.0.1".into(),
            port: server.addr().port(),
            token: None,
        };

        let link = connect(&target).unwrap();
        assert!(link.state().connected);
        assert_eq!(link.state().source, "simulator");
        let remote = link.engine();
        wait_for(|| remote.latest_frame().is_some());

        let mut next = remote.config();
        next.record_length = 2000;
        remote.set_config(next).unwrap();
        wait_for(|| remote.config().record_length == 2000);

        link.close();
        server.shutdown();
    }

    #[test]
    fn elenco_download_ripresa_e_cancellazione() {
        let engine = Engine::start(
            Box::new(SimulatedSource::bench_default()),
            ViewSettings::default().initial_config(),
        )
        .unwrap();
        let server = spawn(
            engine.clone(),
            "simulator",
            ServerConfig {
                addr: SocketAddr::from(([127, 0, 0, 1], 0)),
                remote: None,
            },
        )
        .unwrap();
        let target = RemoteTarget {
            host: "127.0.0.1".into(),
            port: server.addr().port(),
            token: None,
        };

        // File di prova nella cartella delle registrazioni del server (la stessa di `recordings_dir`).
        let dir = h6022_record::recordings_dir().unwrap();
        let name = format!("h6022-test-remote-{}.bin", std::process::id());
        let source: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        fs::write(dir.join(&name), &source).unwrap();
        let sha = sha_of(&source);
        let tmp = std::env::temp_dir();
        let fresh = tmp.join(format!("h6022-test-{}-fresco.bin", std::process::id()));
        let resumed = tmp.join(format!("h6022-test-{}-ripresa.bin", std::process::id()));
        let bad = tmp.join(format!("h6022-test-{}-sha.bin", std::process::id()));

        let listed = list_recordings(&target).unwrap();
        assert!(listed.iter().any(|r| r.name == name && r.bytes == 1000));

        assert_eq!(
            download(&target, &name, &fresh, Some(&sha), &|_, _, _| {}).unwrap(),
            1000
        );
        assert_eq!(fs::read(&fresh).unwrap(), source);

        // Scaricamento interrotto a 300 byte: il resto arriva con `Range`.
        fs::write(part_path(&resumed), &source[..300]).unwrap();
        let last = AtomicU64::new(0);
        let bytes = download(&target, &name, &resumed, Some(&sha), &|done, total, _| {
            assert_eq!(total, 1000);
            last.store(done, Ordering::Relaxed);
        })
        .unwrap();
        assert_eq!(bytes, 1000);
        assert_eq!(last.load(Ordering::Relaxed), 1000);
        assert_eq!(fs::read(&resumed).unwrap(), source);
        assert!(!part_path(&resumed).exists());

        let err = download(&target, &name, &bad, Some("00"), &|_, _, _| {}).unwrap_err();
        assert!(err.contains("SHA-256"), "{err}");
        assert!(!part_path(&bad).exists());
        assert!(!bad.exists());

        delete_recording(&target, &name).unwrap();
        assert!(!dir.join(&name).exists());
        assert!(
            !list_recordings(&target)
                .unwrap()
                .iter()
                .any(|r| r.name == name)
        );

        let _ = fs::remove_file(&fresh);
        let _ = fs::remove_file(&resumed);
        server.shutdown();
    }

    #[test]
    fn ripresa_errata_o_gia_completa() {
        let (_engine, server, target) = test_server();
        let dir = h6022_record::recordings_dir().unwrap();
        let name = format!("h6022-test-remote-fix-{}.bin", std::process::id());
        let source: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        fs::write(dir.join(&name), &source).unwrap();
        let sha = sha_of(&source);
        let tmp = std::env::temp_dir();
        let wrong = tmp.join(format!("h6022-test-{}-errata.bin", std::process::id()));
        let full = tmp.join(format!("h6022-test-{}-completa.bin", std::process::id()));

        // Il .part ha 300 byte sbagliati: lo SHA non torna e si riscarica da zero.
        fs::write(part_path(&wrong), vec![0xAA; 300]).unwrap();
        assert_eq!(
            download(&target, &name, &wrong, Some(&sha), &|_, _, _| {}).unwrap(),
            1000
        );
        assert_eq!(fs::read(&wrong).unwrap(), source);
        assert!(!part_path(&wrong).exists());

        // Il .part è lungo quanto il file: il 416 lo accetta, lo SHA lo conferma e lo rinomina.
        fs::write(part_path(&full), &source).unwrap();
        assert_eq!(
            download(&target, &name, &full, Some(&sha), &|_, _, _| {}).unwrap(),
            1000
        );
        assert_eq!(fs::read(&full).unwrap(), source);
        assert!(!part_path(&full).exists());

        let _ = fs::remove_file(&wrong);
        let _ = fs::remove_file(&full);
        delete_recording(&target, &name).unwrap();
        server.shutdown();
    }

    /// Server HTTP minimo per `/recordings/...`: annuncia sempre tutto il resto del file (con
    /// `Range` se c'è) ma per le prime `drops` richieste chiude la connessione dopo `chunk` byte.
    /// Restituisce la porta e il contatore delle richieste servite.
    fn flaky_server(data: Vec<u8>, drops: usize, chunk: usize) -> (u16, Arc<AtomicUsize>) {
        use std::io::{BufRead, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = Arc::new(AtomicUsize::new(0));
        let count = served.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut start = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        start = v.trim().trim_end_matches('-').parse().unwrap();
                    }
                }
                let n = count.fetch_add(1, Ordering::SeqCst);
                let rest = &data[start..];
                let head = if start > 0 {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                        rest.len(),
                        data.len() - 1,
                        data.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        rest.len()
                    )
                };
                let _ = stream.write_all(head.as_bytes());
                let send = if n < drops { &rest[..chunk.min(rest.len())] } else { rest };
                let _ = stream.write_all(send);
            }
        });
        (port, served)
    }

    fn local(port: u16) -> RemoteTarget {
        RemoteTarget {
            host: "127.0.0.1".into(),
            port,
            token: None,
        }
    }

    #[test]
    fn connessione_caduta_riprende_dal_part() {
        let source: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let sha = sha_of(&source);
        let (port, served) = flaky_server(source.clone(), 3, 100);
        let dest = std::env::temp_dir().join(format!("h6022-test-{}-caduta.bin", std::process::id()));
        let last_attempt = AtomicUsize::new(0);
        let bytes = download_here(
            &local(port),
            "file.bin",
            &dest,
            Some(&sha),
            &|_, _, attempt| last_attempt.store(attempt as usize, Ordering::Relaxed),
            |_| Duration::ZERO,
        )
        .unwrap();
        assert_eq!(bytes, 1000);
        assert_eq!(fs::read(&dest).unwrap(), source);
        // Tre connessioni cadute dopo 100 byte, poi il resto dal byte 300 al quarto tentativo.
        assert_eq!(served.load(Ordering::SeqCst), 4);
        assert_eq!(last_attempt.load(Ordering::Relaxed), 4);
        assert!(!part_path(&dest).exists());
        let _ = fs::remove_file(&dest);
    }

    #[test]
    fn dopo_dieci_tentativi_si_arrende_e_tiene_il_part() {
        let source: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let (port, served) = flaky_server(source.clone(), usize::MAX, 50);
        let dest = std::env::temp_dir().join(format!("h6022-test-{}-resa.bin", std::process::id()));
        let err = download_here(&local(port), "file.bin", &dest, None, &|_, _, _| {}, |_| Duration::ZERO)
            .unwrap_err();
        assert!(err.contains("after 10 attempts"), "{err}");
        assert_eq!(served.load(Ordering::SeqCst), DOWNLOAD_ATTEMPTS as usize);
        // Il .part resta: un nuovo scaricamento riparte dai 500 byte già arrivati.
        assert_eq!(fs::read(part_path(&dest)).unwrap(), source[..500]);
        assert!(!dest.exists());
        let _ = fs::remove_file(part_path(&dest));
    }

    #[test]
    fn le_attese_tra_i_tentativi_crescono_fino_a_15_secondi() {
        let waits: Vec<u64> = (2..=DOWNLOAD_ATTEMPTS).map(|a| retry_wait(a).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 15, 15, 15, 15, 15]);
    }

    #[test]
    fn nome_con_separatori_non_arriva_al_server() {
        let target = RemoteTarget {
            host: "127.0.0.1".into(),
            port: 1,
            token: None,
        };
        assert!(delete_recording(&target, "../x").is_err());
        assert!(download(&target, "a/b", Path::new("/tmp/x"), None, &|_, _, _| {}).is_err());
    }

    #[test]
    fn le_chiamate_bloccanti_funzionano_dentro_un_runtime() {
        // Come un comando Tauri `async`: la chiamata arriva da un worker tokio.
        let outer = tokio::runtime::Runtime::new().unwrap();
        let value =
            outer.block_on(async { off_runtime(|| new_runtime().unwrap().block_on(async { 7 })) });
        assert_eq!(value, 7);
    }
}
