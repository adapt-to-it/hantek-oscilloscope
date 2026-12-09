//! Motore: un thread possiede la sorgente, applica il trigger e pubblica i frame.

use std::collections::VecDeque;
use std::sync::mpsc::{
    self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError,
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use h6022_usb::{Block, Channel, ChannelMode, CodeScale};

use crate::source::SampleSource;
use crate::trigger::Trigger;
use crate::types::{
    ChannelSamples, CoreError, CoreResult, DeviceState, EngineConfig, EngineStats, Frame, RunState,
    TriggerMode,
};

/// In modalità Auto, senza trigger per questo tempo il motore pubblica un frame non sincronizzato.
pub const AUTO_TIMEOUT: Duration = Duration::from_millis(100);
/// In modalità Roll il motore pubblica un frame a questo intervallo.
pub const ROLL_INTERVAL: Duration = Duration::from_millis(50);

/// Distanza minima tra due frame sincronizzati.
const MIN_FRAME_INTERVAL: Duration = Duration::from_millis(16);
/// Il buffer circolare per canale contiene questo numero di record.
const RING_RECORDS: usize = 4;
/// Pezzo minimo con cui `feed` elabora un blocco: con record piccoli evita troppi giri.
const FEED_CHUNK_MIN: usize = 4096;
/// Coda di ogni iscritto: un ricevitore lento perde frame.
const SUBSCRIBER_QUEUE: usize = 2;
/// Ogni quanto il motore controlla se restare sveglio, e con che ritardo si riattiva.
const IDLE_POLL: Duration = Duration::from_millis(250);
/// Ogni quanto il motore cerca il dispositivo mancante.
const DEVICE_POLL: Duration = Duration::from_millis(500);
const RECORD_LENGTH_MIN: usize = 16;
const RECORD_LENGTH_MAX: usize = 16_777_216;

pub struct Engine;

impl Engine {
    /// Configura la sorgente e avvia il thread di acquisizione.
    pub fn start(
        mut source: Box<dyn SampleSource>,
        config: EngineConfig,
    ) -> CoreResult<EngineHandle> {
        validate(&config)?;
        source.configure(&config.acquisition)?;
        let device = device_of(source.as_ref());
        let state = if device == DeviceState::Missing {
            RunState::Stopped
        } else {
            state_for(config.mode, false, false)
        };
        let shared = Arc::new(Mutex::new(Shared {
            config,
            state,
            latest: None,
            subscribers: Vec::new(),
            stats: EngineStats::default(),
            closed: false,
            activity: Activity::default(),
            device,
        }));
        let (commands, inbox) = mpsc::channel();
        let worker = Worker::new(source, config, inbox, Arc::clone(&shared));
        let thread = thread::Builder::new()
            .name("h6022-engine".into())
            .spawn(move || worker.run())
            .map_err(|e| CoreError::Device(h6022_usb::Error::Usb(format!("engine thread: {e}"))))?;
        Ok(EngineHandle {
            shared,
            commands,
            thread: Arc::new(Mutex::new(Some(thread))),
            driven: false,
        })
    }
}

impl Engine {
    /// Handle senza thread di acquisizione: lo pilota l'`EngineDriver` restituito, per
    /// esempio il client di un motore remoto. L'handle si usa come quello di `start`.
    pub fn driven(config: EngineConfig) -> (EngineHandle, EngineDriver) {
        let shared = Arc::new(Mutex::new(Shared {
            config,
            state: RunState::Stopped,
            latest: None,
            subscribers: Vec::new(),
            stats: EngineStats::default(),
            closed: false,
            activity: Activity::default(),
            device: DeviceState::Connected,
        }));
        let (commands, inbox) = mpsc::channel();
        let handle = EngineHandle {
            shared: Arc::clone(&shared),
            commands,
            thread: Arc::new(Mutex::new(None)),
            driven: true,
        };
        (handle, EngineDriver { shared, inbox })
    }
}

/// Comando che un handle pilotato manda al suo driver.
#[derive(Debug)]
pub enum DriverCommand {
    /// Il driver risponde con l'esito sul canale; `set_config` attende la risposta.
    SetConfig(EngineConfig, Sender<CoreResult<()>>),
    Run,
    Pause,
    /// `EngineHandle::shutdown` o tutti gli handle chiusi.
    Shutdown,
}

/// Lato driver di un handle creato con `Engine::driven`.
pub struct EngineDriver {
    shared: Arc<Mutex<Shared>>,
    inbox: Receiver<DriverCommand>,
}

impl EngineDriver {
    /// Prossimo comando dagli handle; `None` se in `timeout` non arriva niente.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<DriverCommand> {
        match self.inbox.recv_timeout(timeout) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(DriverCommand::Shutdown),
        }
    }

    /// Pubblica un frame agli iscritti e come `latest_frame`, con la sua `sequence`.
    pub fn publish(&self, frame: Frame) {
        let frame = Arc::new(frame);
        let mut shared = lock(&self.shared);
        shared.latest = Some(Arc::clone(&frame));
        shared
            .subscribers
            .retain(|tx| match tx.try_send(Arc::clone(&frame)) {
                Ok(()) | Err(TrySendError::Full(_)) => true,
                Err(TrySendError::Disconnected(_)) => false,
            });
    }

    /// Aggiorna configurazione, stato, stato del dispositivo e contatori letti dagli handle.
    pub fn update(
        &self,
        config: EngineConfig,
        state: RunState,
        device: DeviceState,
        stats: EngineStats,
    ) {
        let mut shared = lock(&self.shared);
        shared.config = config;
        shared.state = state;
        shared.device = device;
        shared.stats = stats;
    }

    /// Chiude il motore: stato `Stopped`, iscritti disconnessi, nuovi iscritti con canale chiuso.
    pub fn close(&self) {
        let mut shared = lock(&self.shared);
        shared.state = RunState::Stopped;
        shared.closed = true;
        shared.subscribers.clear();
    }
}

/// Stato letto dai client e aggiornato dal thread.
struct Shared {
    config: EngineConfig,
    state: RunState,
    latest: Option<Arc<Frame>>,
    subscribers: Vec<SyncSender<Arc<Frame>>>,
    stats: EngineStats,
    /// Vero quando il thread è terminato: i nuovi iscritti ricevono un canale chiuso.
    closed: bool,
    activity: Activity,
    /// `Missing` finché la sorgente non ha il dispositivo.
    device: DeviceState,
}

/// Chi usa il motore, per lo stato inattivo di `EngineHandle::set_idle_after`.
struct Activity {
    /// Guardie di `hold` ancora aperte.
    holds: usize,
    /// Ultima guardia aperta o chiusa, o ultimo risveglio.
    last: Instant,
    /// `None`: il motore non diventa mai inattivo.
    idle_after: Option<Duration>,
    /// Vero mentre lo stream è fermo per assenza di client.
    idle: bool,
}

impl Default for Activity {
    fn default() -> Self {
        Activity {
            holds: 0,
            last: Instant::now(),
            idle_after: None,
            idle: false,
        }
    }
}

impl Activity {
    /// Nessuna guardia aperta e nessuna attività da `idle_after`.
    fn unwanted(&self, now: Instant) -> bool {
        self.idle_after
            .is_some_and(|after| self.holds == 0 && now.duration_since(self.last) >= after)
    }
}

/// Tiene sveglio il motore finché resta in vita. Si ottiene da `EngineHandle::hold`.
pub struct ActivityGuard {
    shared: Arc<Mutex<Shared>>,
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        let mut shared = lock(&self.shared);
        shared.activity.holds -= 1;
        shared.activity.last = Instant::now();
    }
}

/// Controllo del motore, clonabile e condivisibile tra thread.
#[derive(Clone)]
pub struct EngineHandle {
    shared: Arc<Mutex<Shared>>,
    commands: Sender<DriverCommand>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
    /// Vero se l'handle è stato creato con `Engine::driven`: non ha thread da fermare.
    driven: bool,
}

impl EngineHandle {
    /// Applica una nuova configurazione. Se cambia `acquisition`, riconfigura la sorgente.
    pub fn set_config(&self, config: EngineConfig) -> CoreResult<()> {
        let (reply, answer) = mpsc::channel();
        self.commands
            .send(DriverCommand::SetConfig(config, reply))
            .map_err(|_| CoreError::Stopped)?;
        answer.recv().map_err(|_| CoreError::Stopped)?
    }

    pub fn config(&self) -> EngineConfig {
        lock(&self.shared).config
    }

    /// Ultimo frame pubblicato.
    pub fn latest_frame(&self) -> Option<Arc<Frame>> {
        lock(&self.shared).latest.clone()
    }

    /// Canale che riceve ogni nuovo frame. Un ricevitore lento perde frame, non blocca il motore.
    pub fn subscribe(&self) -> Receiver<Arc<Frame>> {
        let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_QUEUE);
        let mut shared = lock(&self.shared);
        if !shared.closed {
            shared.subscribers.push(tx);
        }
        rx
    }

    /// Riarma la modalità Single, o riprende dopo `pause`.
    pub fn run(&self) {
        let _ = self.commands.send(DriverCommand::Run);
    }

    /// Ferma la pubblicazione dei frame; l'acquisizione continua.
    pub fn pause(&self) {
        let _ = self.commands.send(DriverCommand::Pause);
    }

    pub fn state(&self) -> RunState {
        lock(&self.shared).state
    }

    /// `Missing` mentre l'Hantek non è collegato: il motore lo cerca da solo.
    pub fn device_state(&self) -> DeviceState {
        lock(&self.shared).device
    }

    /// Vero quando il thread del motore è terminato.
    pub fn is_closed(&self) -> bool {
        lock(&self.shared).closed
    }

    /// Dopo `after` senza attività il motore ferma lo stream e scarta l'ultimo frame; riparte
    /// entro `IDLE_POLL` dalla prossima guardia o dal prossimo comando. `None` (il default) lo
    /// tiene sempre attivo.
    pub fn set_idle_after(&self, after: Option<Duration>) {
        let mut shared = lock(&self.shared);
        shared.activity.idle_after = after;
        shared.activity.last = Instant::now();
    }

    /// Tiene il motore attivo finché la guardia restituita è in vita: una sessione o una richiesta.
    pub fn hold(&self) -> ActivityGuard {
        let mut shared = lock(&self.shared);
        shared.activity.holds += 1;
        shared.activity.last = Instant::now();
        ActivityGuard {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Vero mentre lo stream è fermo per assenza di client.
    pub fn is_idle(&self) -> bool {
        lock(&self.shared).activity.idle
    }

    pub fn stats(&self) -> EngineStats {
        lock(&self.shared).stats
    }

    /// Ferma il thread e la sorgente. Le chiamate successive restituiscono `CoreError::Stopped`.
    pub fn shutdown(&self) -> CoreResult<()> {
        if self.driven {
            let mut shared = lock(&self.shared);
            if shared.closed {
                return Err(CoreError::Stopped);
            }
            shared.closed = true;
            drop(shared);
            let _ = self.commands.send(DriverCommand::Shutdown);
            return Ok(());
        }
        let thread = lock(&self.thread).take().ok_or(CoreError::Stopped)?;
        let _ = self.commands.send(DriverCommand::Shutdown);
        let _ = thread.join();
        Ok(())
    }
}

/// Thread di acquisizione: possiede la sorgente, il trigger e il buffer.
struct Worker {
    source: Box<dyn SampleSource>,
    inbox: Receiver<DriverCommand>,
    shared: Arc<Mutex<Shared>>,
    config: EngineConfig,
    trigger: Trigger,
    /// Codici ADC, un buffer per canale (ch2 vuoto in modalità a un canale).
    /// Il primo elemento di `ring[i]` ha indice assoluto `ring_start()`.
    ring: [VecDeque<u8>; 2],
    /// Codice in volt per canale, sonda compresa, per la configurazione corrente.
    scales: [CodeScale; 2],
    /// Campioni ricevuti dall'ultima configurazione: indice del prossimo campione.
    received: u64,
    /// Indice assoluto del primo campione del segmento corrente.
    segment_start: u64,
    /// Trigger in attesa che il buffer contenga il record completo.
    pending: VecDeque<u64>,
    paused: bool,
    /// Modalità Single: vero dopo il primo frame, fino a `run`.
    single_done: bool,
    /// Istante dell'ultimo frame, per la distanza minima tra frame.
    last_frame: Option<Instant>,
    /// Ultimo frame di qualsiasi tipo: riferimento per i timer di Auto e Roll.
    quiet_since: Instant,
    window_start: Instant,
    window_samples: u64,
    block: Block,
    /// Prossimo controllo dello stato inattivo.
    next_idle_check: Instant,
}

impl Worker {
    fn new(
        source: Box<dyn SampleSource>,
        config: EngineConfig,
        inbox: Receiver<DriverCommand>,
        shared: Arc<Mutex<Shared>>,
    ) -> Worker {
        let now = Instant::now();
        let scales = scales_of(source.as_ref(), &config);
        Worker {
            source,
            inbox,
            shared,
            config,
            trigger: Trigger::new(config.trigger, hz_of(&config)),
            ring: [VecDeque::new(), VecDeque::new()],
            scales,
            received: 0,
            segment_start: 0,
            pending: VecDeque::new(),
            paused: false,
            single_done: false,
            last_frame: None,
            quiet_since: now,
            window_start: now,
            window_samples: 0,
            block: Block::default(),
            next_idle_check: now,
        }
    }

    fn run(mut self) {
        loop {
            if self.idle_due() && !self.sleep() {
                break;
            }
            if !self.drain_commands() {
                break;
            }
            if !self.source.connected() && !self.wait_for_device() {
                break;
            }
            match self.source.read(&mut self.block) {
                Ok(()) => {
                    if !self.process_block() {
                        break;
                    }
                }
                // Nessun dato ancora: si riprova.
                Err(CoreError::Device(h6022_usb::Error::Timeout)) => {}
                // Dispositivo scollegato: si torna ad aspettarlo.
                Err(_) if self.source.can_reconnect() => {}
                Err(_) => break,
            }
            self.timed_publish(Instant::now());
        }
        let _ = self.source.stop();
        let mut shared = lock(&self.shared);
        shared.state = RunState::Stopped;
        shared.subscribers.clear();
        shared.closed = true;
    }

    /// Esegue i comandi in coda. Restituisce `false` quando il thread deve terminare.
    fn drain_commands(&mut self) -> bool {
        loop {
            match self.inbox.try_recv() {
                Ok(command) => {
                    if !self.handle(command) {
                        return false;
                    }
                }
                Err(TryRecvError::Disconnected) => return false,
                Err(TryRecvError::Empty) => return true,
            }
        }
    }

    /// Esegue un comando. Restituisce `false` quando il thread deve terminare.
    fn handle(&mut self, command: DriverCommand) -> bool {
        match command {
            DriverCommand::SetConfig(config, reply) => {
                let _ = reply.send(self.apply_config(config));
            }
            DriverCommand::Run => {
                self.paused = false;
                self.single_done = false;
                self.pending.clear();
                self.quiet_since = Instant::now();
                self.refresh_state();
            }
            DriverCommand::Pause => {
                self.paused = true;
                self.pending.clear();
                self.refresh_state();
            }
            DriverCommand::Shutdown => return false,
        }
        true
    }

    /// Il dispositivo manca: segnala `Missing`, ferma i frame e cerca l'Hantek ogni
    /// `DEVICE_POLL`. I comandi restano attivi, `set_config` ricorda la configurazione.
    /// `false` se il thread deve terminare.
    fn wait_for_device(&mut self) -> bool {
        let _ = self.source.stop();
        self.ring[0].clear();
        self.ring[1].clear();
        self.pending.clear();
        {
            let mut shared = lock(&self.shared);
            shared.device = DeviceState::Missing;
            shared.state = RunState::Stopped;
            shared.latest = None;
            shared.stats.sample_rate_measured = 0.0;
        }
        loop {
            match self.inbox.recv_timeout(DEVICE_POLL) {
                Ok(DriverCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => return false,
                Ok(command) => {
                    if !self.handle(command) {
                        return false;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if matches!(self.source.reconnect(), Ok(true)) {
                break;
            }
        }
        // Un altro dispositivo ha un'altra calibrazione: le scale valgono per quello vecchio.
        self.scales = scales_of(self.source.as_ref(), &self.config);
        self.restart_indices();
        let now = Instant::now();
        self.last_frame = None;
        self.quiet_since = now;
        self.window_start = now;
        self.window_samples = 0;
        self.next_idle_check = now + IDLE_POLL;
        {
            let mut shared = lock(&self.shared);
            shared.device = DeviceState::Connected;
            shared.activity.last = now;
        }
        self.refresh_state();
        true
    }

    /// Vero quando nessuno usa il motore da `idle_after`. Controlla al massimo ogni `IDLE_POLL`.
    fn idle_due(&mut self) -> bool {
        let now = Instant::now();
        if now < self.next_idle_check {
            return false;
        }
        self.next_idle_check = now + IDLE_POLL;
        lock(&self.shared).activity.unwanted(now)
    }

    /// Ferma lo stream finché torna un client o arriva un comando. Il thread USB si ferma con
    /// lo stream: da inattivo il motore non elabora campioni. `false` se il thread deve terminare.
    fn sleep(&mut self) -> bool {
        let _ = self.source.stop();
        self.ring[0].clear();
        self.ring[1].clear();
        self.pending.clear();
        {
            let mut shared = lock(&self.shared);
            shared.activity.idle = true;
            // Al risveglio un frame di prima della pausa sarebbe preso per attuale.
            shared.latest = None;
            shared.stats.sample_rate_measured = 0.0;
        }
        loop {
            match self.inbox.recv_timeout(IDLE_POLL) {
                Ok(DriverCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => return false,
                Ok(command) => return self.wake() && self.handle(command),
                Err(RecvTimeoutError::Timeout) => {
                    if !lock(&self.shared).activity.unwanted(Instant::now()) {
                        return self.wake();
                    }
                }
            }
        }
    }

    /// Riavvia lo stream con la configurazione corrente. `false` se il dispositivo non risponde.
    fn wake(&mut self) -> bool {
        if self.source.configure(&self.config.acquisition).is_err() && !self.source.can_reconnect()
        {
            return false;
        }
        self.restart_indices();
        let now = Instant::now();
        self.last_frame = None;
        self.quiet_since = now;
        self.window_start = now;
        self.window_samples = 0;
        self.next_idle_check = now + IDLE_POLL;
        let mut shared = lock(&self.shared);
        shared.activity.idle = false;
        shared.activity.last = now;
        true
    }

    /// Dopo una nuova configurazione della sorgente gli indici dei campioni ripartono da 0.
    fn restart_indices(&mut self) {
        self.ring[0].clear();
        self.ring[1].clear();
        self.received = 0;
        self.segment_start = 0;
        self.pending.clear();
        self.trigger = Trigger::new(self.config.trigger, hz_of(&self.config));
        lock(&self.shared).stats.last_segment_samples = 0;
    }

    fn apply_config(&mut self, config: EngineConfig) -> CoreResult<()> {
        validate(&config)?;
        if config.acquisition != self.config.acquisition {
            self.source.configure(&config.acquisition)?;
            self.config = config;
            self.restart_indices();
            lock(&self.shared).device = device_of(self.source.as_ref());
        } else if config.trigger != self.config.trigger || config.probe != self.config.probe {
            // Con un'altra sonda i trigger trovati e lo stato del trigger valgono per la scala
            // vecchia: il livello in volt corrisponde ad altri codici.
            self.pending.clear();
            self.trigger = Trigger::new(config.trigger, hz_of(&config));
        }
        self.config = config;
        // Il buffer contiene codici: una nuova sonda vale anche per i campioni già ricevuti.
        self.scales = scales_of(self.source.as_ref(), &config);
        lock(&self.shared).config = config;
        self.refresh_state();
        Ok(())
    }

    /// Elabora un blocco dalla sorgente. Restituisce `false` se il blocco è incoerente.
    fn process_block(&mut self) -> bool {
        let dual = self.is_dual();
        let n = self.block.ch1.len();
        if dual && self.block.ch2.len() != n {
            return false;
        }
        // Ogni tratto tra due interruzioni è continuo: trigger e frame non le attraversano.
        let block = std::mem::take(&mut self.block);
        let ch2 =
            |from: usize, to: usize| -> &[u8] { if dual { &block.ch2[from..to] } else { &[] } };
        let mut triggers = 0;
        let mut from = 0;
        for &at in &block.breaks {
            let at = at.clamp(from, n);
            triggers += self.feed(&block.ch1[from..at], ch2(from, at));
            self.begin_segment();
            from = at;
        }
        triggers += self.feed(&block.ch1[from..], ch2(from, n));
        self.block = block;
        self.account(n, triggers, Instant::now());
        true
    }

    /// Campioni consecutivi: trigger, buffer e frame pronti. Restituisce i trigger trovati.
    /// Un blocco USB può superare di molto il buffer: si elabora a pezzi, così i trigger dei
    /// primi pezzi producono il frame prima che i loro campioni escano dal buffer.
    fn feed(&mut self, s1: &[u8], s2: &[u8]) -> usize {
        let chunk = self.config.record_length.max(FEED_CHUNK_MIN);
        let cap = RING_RECORDS * chunk;
        let mut found = 0;
        let mut from = 0;
        while from < s1.len() {
            let to = (from + chunk).min(s1.len());
            let part2 = if s2.is_empty() { s2 } else { &s2[from..to] };
            let triggers =
                self.trigger
                    .feed_codes(&s1[from..to], part2, self.scales, self.received);
            push_capped(&mut self.ring[0], &s1[from..to], cap);
            if !part2.is_empty() {
                push_capped(&mut self.ring[1], part2, cap);
            }
            self.received += (to - from) as u64;

            found += triggers.len();
            if self.collects_triggers() {
                self.pending.extend(triggers);
            }
            self.drain_pending(Instant::now());
            from = to;
        }
        found
    }

    /// Dopo un'interruzione i campioni precedenti non sono più contigui ai successivi:
    /// il buffer e i trigger pendenti ripartono da zero, il trigger si riarma.
    /// I trigger pendenti contano come tagliati: il loro record non può più completarsi.
    fn begin_segment(&mut self) {
        let length = self.received - self.segment_start;
        self.segment_start = self.received;
        let mut shared = lock(&self.shared);
        shared.stats.segments += 1;
        shared.stats.triggers_cut += self.pending.len() as u64;
        if length > 0 {
            shared.stats.last_segment_samples = length;
        }
        drop(shared);
        self.ring[0].clear();
        self.ring[1].clear();
        self.pending.clear();
        self.trigger.reset();
    }

    /// Genera i frame dei trigger pendenti il cui record è completo.
    fn drain_pending(&mut self, now: Instant) {
        let len = self.config.record_length;
        let pre = self.pre();
        let hz = self.hz();
        while let Some(t) = self.pending.front().copied() {
            let start = t as i64 - pre as i64;
            if (self.received as i64) < start + len as i64 {
                break;
            }
            self.pending.pop_front();
            let ring_start = self.ring_start() as i64;
            // Il campione t - pre non è più nel buffer, o il trigger è troppo vicino al precedente.
            if start < ring_start {
                continue;
            }
            if self
                .last_frame
                .is_some_and(|last| now.duration_since(last) < MIN_FRAME_INTERVAL)
            {
                continue;
            }
            let (ch1, ch2) = self.cut((start - ring_start) as usize, len);
            let t0 = -(pre as f64) / hz;
            self.publish(ch1, ch2, t0, true, Some(t), now);
            if self.config.mode == TriggerMode::Single {
                self.single_done = true;
                self.pending.clear();
                self.refresh_state();
                break;
            }
        }
    }

    /// Frame a intervalli di tempo: Auto senza trigger, Roll sempre.
    fn timed_publish(&mut self, now: Instant) {
        if self.paused || self.single_done {
            return;
        }
        let len = self.config.record_length;
        let avail = self.ring[0].len();
        let hz = self.hz();
        match self.config.mode {
            TriggerMode::Auto => {
                if avail < len || now.duration_since(self.quiet_since) < AUTO_TIMEOUT {
                    return;
                }
                let t0 = -(self.pre() as f64) / hz;
                let (ch1, ch2) = self.cut(avail - len, len);
                self.publish(ch1, ch2, t0, false, None, now);
            }
            TriggerMode::Roll => {
                if avail == 0 || now.duration_since(self.quiet_since) < ROLL_INTERVAL {
                    return;
                }
                let n = avail.min(len);
                let t0 = -(n as f64) / hz;
                let (ch1, ch2) = self.cut(avail - n, n);
                self.publish(ch1, ch2, t0, false, None, now);
            }
            TriggerMode::Normal | TriggerMode::Single => {}
        }
    }

    fn publish(
        &mut self,
        ch1: Vec<u8>,
        ch2: Option<Vec<u8>>,
        t0: f64,
        triggered: bool,
        trigger_sample: Option<u64>,
        now: Instant,
    ) {
        let hz = self.hz();
        let mut shared = lock(&self.shared);
        let frame = Arc::new(Frame {
            sequence: shared.stats.frames,
            ch1: ChannelSamples::from_codes(ch1, self.scales[0], hz, t0),
            ch2: ch2.map(|codes| ChannelSamples::from_codes(codes, self.scales[1], hz, t0)),
            triggered,
            trigger_sample,
            config: self.config,
        });
        shared.stats.frames += 1;
        shared.latest = Some(Arc::clone(&frame));
        shared
            .subscribers
            .retain(|tx| match tx.try_send(Arc::clone(&frame)) {
                Ok(()) | Err(TrySendError::Full(_)) => true,
                Err(TrySendError::Disconnected(_)) => false,
            });
        drop(shared);
        self.last_frame = Some(now);
        self.quiet_since = now;
    }

    /// Copia `n` campioni per canale a partire dall'indice `from` del buffer.
    fn cut(&self, from: usize, n: usize) -> (Vec<u8>, Option<Vec<u8>>) {
        let ch1 = copy_range(&self.ring[0], from, n);
        let ch2 = if self.is_dual() {
            Some(copy_range(&self.ring[1], from, n))
        } else {
            None
        };
        (ch1, ch2)
    }

    fn account(&mut self, samples: usize, triggers: usize, now: Instant) {
        self.window_samples += samples as u64;
        let mut shared = lock(&self.shared);
        shared.stats.samples += samples as u64;
        shared.stats.triggers += triggers as u64;
        let elapsed = now.duration_since(self.window_start);
        if elapsed >= Duration::from_secs(1) {
            shared.stats.sample_rate_measured = self.window_samples as f64 / elapsed.as_secs_f64();
            self.window_samples = 0;
            self.window_start = now;
        }
    }

    fn refresh_state(&self) {
        let mut shared = lock(&self.shared);
        // Senza dispositivo non si acquisisce: Run, Pause e set_config non cambiano lo stato.
        shared.state = if shared.device == DeviceState::Missing {
            RunState::Stopped
        } else {
            state_for(self.config.mode, self.paused, self.single_done)
        };
    }

    fn is_dual(&self) -> bool {
        matches!(self.config.acquisition.mode, ChannelMode::Dual)
    }

    /// I trigger contano sempre, ma generano frame solo se il motore pubblica.
    fn collects_triggers(&self) -> bool {
        !self.paused && !self.single_done && self.config.mode != TriggerMode::Roll
    }

    /// Indice assoluto del primo campione nel buffer.
    fn ring_start(&self) -> u64 {
        self.received - self.ring[0].len() as u64
    }

    fn pre(&self) -> usize {
        pre_samples(&self.config)
    }

    fn hz(&self) -> f64 {
        hz_of(&self.config)
    }
}

fn device_of(source: &dyn SampleSource) -> DeviceState {
    if source.connected() {
        DeviceState::Connected
    } else {
        DeviceState::Missing
    }
}

/// Scala di ogni canale per la portata configurata e la sonda.
fn scales_of(source: &dyn SampleSource, config: &EngineConfig) -> [CodeScale; 2] {
    let calibration = source.calibration();
    let range = config.acquisition.range;
    [
        calibration
            .scale(Channel::Ch1, range[0])
            .with_probe(config.probe[0]),
        calibration
            .scale(Channel::Ch2, range[1])
            .with_probe(config.probe[1]),
    ]
}

/// Copia `n` elementi da `from`: le due metà contigue del buffer, senza iterare per elemento.
fn copy_range(ring: &VecDeque<u8>, from: usize, n: usize) -> Vec<u8> {
    let (a, b) = ring.as_slices();
    let mut out = Vec::with_capacity(n);
    let end = from + n;
    if from < a.len() {
        out.extend_from_slice(&a[from..end.min(a.len())]);
    }
    if end > a.len() {
        out.extend_from_slice(&b[from.saturating_sub(a.len())..end - a.len()]);
    }
    out
}

fn push_capped(ring: &mut VecDeque<u8>, samples: &[u8], cap: usize) {
    // Scarta prima i campioni in eccesso: se il blocco supera cap, solo la sua coda entra nel buffer.
    let samples = &samples[samples.len().saturating_sub(cap)..];
    let excess = (ring.len() + samples.len()).saturating_sub(cap);
    ring.drain(..excess.min(ring.len()));
    ring.extend(samples);
}

fn state_for(mode: TriggerMode, paused: bool, single_done: bool) -> RunState {
    if paused || single_done {
        return RunState::Stopped;
    }
    match mode {
        TriggerMode::Normal | TriggerMode::Single => RunState::Armed,
        TriggerMode::Auto | TriggerMode::Roll => RunState::Running,
    }
}

fn validate(config: &EngineConfig) -> CoreResult<()> {
    if !(RECORD_LENGTH_MIN..=RECORD_LENGTH_MAX).contains(&config.record_length) {
        return Err(CoreError::InvalidConfig(format!(
            "record_length {} outside {RECORD_LENGTH_MIN}..={RECORD_LENGTH_MAX}",
            config.record_length
        )));
    }
    if !(0.0..=1.0).contains(&config.pretrigger) {
        return Err(CoreError::InvalidConfig(format!(
            "pretrigger {} outside 0..=1",
            config.pretrigger
        )));
    }
    if !config.probe.iter().all(|&p| p > 0.0 && p.is_finite()) {
        return Err(CoreError::InvalidConfig(format!(
            "invalid probe attenuation: {:?}",
            config.probe
        )));
    }
    Ok(())
}

fn pre_samples(config: &EngineConfig) -> usize {
    (f64::from(config.pretrigger) * config.record_length as f64).round() as usize
}

fn hz_of(config: &EngineConfig) -> f64 {
    f64::from(config.acquisition.sample_rate.hz())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::RecvTimeoutError;

    use h6022_dsp::Waveform;
    use h6022_usb::{AcquisitionConfig, Coupling, SampleRate, VoltageRange};

    use super::*;
    use crate::types::{Slope, TriggerConfig, TriggerKind};

    const WAIT: Duration = Duration::from_secs(5);

    fn config(mode: TriggerMode) -> EngineConfig {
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
            mode,
            record_length: 16,
            pretrigger: 0.25,
            probe: [1.0, 1.0],
        }
    }

    fn test_frame(sequence: u64) -> Frame {
        let channel = |samples: Vec<f32>| {
            ChannelSamples::from(Waveform {
                samples,
                sample_rate: 1e6,
                t0: 0.0,
            })
        };
        Frame {
            sequence,
            ch1: channel(vec![0.0, 1.5, 3.0]),
            ch2: None,
            triggered: true,
            trigger_sample: Some(1),
            config: config(TriggerMode::Normal),
        }
    }

    /// Hantek simulato che si può scollegare e ricollegare, con una calibrazione diversa
    /// a ogni collegamento.
    struct Hotplug {
        plugged: Arc<AtomicBool>,
        connections: Arc<AtomicUsize>,
        zero: f32,
        open: bool,
    }

    impl Hotplug {
        fn new(plugged: bool) -> (Hotplug, Arc<AtomicBool>, Arc<AtomicUsize>) {
            let flag = Arc::new(AtomicBool::new(plugged));
            let connections = Arc::new(AtomicUsize::new(0));
            let source = Hotplug {
                plugged: Arc::clone(&flag),
                connections: Arc::clone(&connections),
                zero: 128.0,
                open: plugged,
            };
            (source, flag, connections)
        }

        fn sync(&mut self) {
            let present = self.plugged.load(Ordering::SeqCst);
            if present && !self.open {
                self.open = true;
                self.zero += 10.0;
                self.connections.fetch_add(1, Ordering::SeqCst);
            }
            if !present {
                self.open = false;
            }
        }
    }

    impl SampleSource for Hotplug {
        fn configure(&mut self, _: &AcquisitionConfig) -> CoreResult<()> {
            self.sync();
            Ok(())
        }

        fn read(&mut self, out: &mut Block) -> CoreResult<()> {
            self.sync();
            if !self.open {
                return Err(CoreError::Device(h6022_usb::Error::NotFound));
            }
            thread::sleep(Duration::from_millis(2));
            out.first_sample = 0;
            out.ch1 = (0..64).map(|i| if i % 8 < 4 { 100 } else { 200 }).collect();
            out.ch2 = out.ch1.clone();
            out.breaks.clear();
            Ok(())
        }

        fn calibration(&self) -> h6022_usb::Calibration {
            h6022_usb::Calibration::default()
        }

        fn stop(&mut self) -> CoreResult<()> {
            Ok(())
        }

        fn connected(&self) -> bool {
            self.open
        }

        fn can_reconnect(&self) -> bool {
            true
        }

        fn reconnect(&mut self) -> CoreResult<bool> {
            self.sync();
            Ok(self.open)
        }
    }

    fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
        let deadline = Instant::now() + WAIT;
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn engine_starts_without_the_device_and_finds_it_later() {
        let (source, plugged, connections) = Hotplug::new(false);
        let handle = Engine::start(Box::new(source), config(TriggerMode::Auto)).unwrap();
        assert_eq!(handle.device_state(), DeviceState::Missing);

        // Senza dispositivo la configurazione si accetta e si ricorda.
        let mut wanted = config(TriggerMode::Auto);
        wanted.record_length = 32;
        handle.set_config(wanted).unwrap();
        assert_eq!(handle.config().record_length, 32);
        handle.run();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(handle.state(), RunState::Stopped);

        plugged.store(true, Ordering::SeqCst);
        wait_until("il dispositivo non compare", || {
            handle.device_state() == DeviceState::Connected
        });
        assert_eq!(connections.load(Ordering::SeqCst), 1);
        wait_until("nessun frame dopo il collegamento", || {
            handle.latest_frame().is_some()
        });
        assert_eq!(handle.config().record_length, 32);
        handle.shutdown().unwrap();
    }

    #[test]
    fn engine_survives_unplugging_and_replugging() {
        let (source, plugged, connections) = Hotplug::new(true);
        let handle = Engine::start(Box::new(source), config(TriggerMode::Auto)).unwrap();
        wait_until("nessun frame", || handle.latest_frame().is_some());
        for round in 1..=3 {
            plugged.store(false, Ordering::SeqCst);
            wait_until("il motore non nota lo scollegamento", || {
                handle.device_state() == DeviceState::Missing
            });
            assert!(!handle.is_closed(), "round {round}: il motore è terminato");
            assert!(
                handle.latest_frame().is_none(),
                "round {round}: frame vecchio"
            );
            assert_eq!(handle.state(), RunState::Stopped);
            plugged.store(true, Ordering::SeqCst);
            wait_until("il dispositivo non torna", || {
                handle.device_state() == DeviceState::Connected
            });
            wait_until("nessun frame dopo il ricollegamento", || {
                handle.latest_frame().is_some()
            });
            assert_eq!(connections.load(Ordering::SeqCst), round);
        }
        handle.shutdown().unwrap();
    }

    #[test]
    fn set_config_reaches_driver_and_reply_returns_to_caller() {
        let (handle, driver) = Engine::driven(config(TriggerMode::Normal));
        let sent = config(TriggerMode::Roll);
        let caller = handle.clone();
        let call = thread::spawn(move || caller.set_config(sent));

        match driver.recv_timeout(WAIT) {
            Some(DriverCommand::SetConfig(config, reply)) => {
                assert_eq!(config, sent);
                reply
                    .send(Err(CoreError::InvalidConfig("prova".into())))
                    .unwrap();
            }
            other => panic!("comando inatteso: {other:?}"),
        }
        assert!(matches!(
            call.join().unwrap(),
            Err(CoreError::InvalidConfig(_))
        ));
    }

    #[test]
    fn subscriber_receives_published_frame_and_latest_frame_returns_it() {
        let (handle, driver) = Engine::driven(config(TriggerMode::Normal));
        let rx = handle.subscribe();
        let frame = test_frame(7);

        driver.publish(frame.clone());

        let got = rx.recv_timeout(WAIT).expect("frame pubblicato");
        assert_eq!(*got, frame);
        assert_eq!(got.sequence, 7);
        assert_eq!(handle.latest_frame().as_deref(), Some(&frame));
        assert_eq!(handle.stats().frames, 0);
    }

    #[test]
    fn update_is_visible_via_config_state_and_stats() {
        let (handle, driver) = Engine::driven(config(TriggerMode::Normal));
        assert_eq!(handle.state(), RunState::Stopped);

        let new = config(TriggerMode::Roll);
        let stats = EngineStats {
            frames: 3,
            samples: 48,
            ..EngineStats::default()
        };
        driver.update(new, RunState::Running, DeviceState::Connected, stats);

        assert_eq!(handle.config(), new);
        assert_eq!(handle.state(), RunState::Running);
        assert_eq!(handle.stats(), stats);
    }

    #[test]
    fn close_disconnects_subscribers() {
        let (handle, driver) = Engine::driven(config(TriggerMode::Normal));
        let rx = handle.subscribe();

        driver.close();

        assert!(matches!(
            rx.recv_timeout(WAIT),
            Err(RecvTimeoutError::Disconnected)
        ));
        assert_eq!(handle.state(), RunState::Stopped);
        let late = handle.subscribe();
        assert!(matches!(
            late.recv_timeout(WAIT),
            Err(RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn shutdown_sends_once_then_fails_with_stopped() {
        let (handle, driver) = Engine::driven(config(TriggerMode::Normal));

        assert!(handle.shutdown().is_ok());
        assert!(matches!(handle.shutdown(), Err(CoreError::Stopped)));

        assert!(matches!(
            driver.recv_timeout(WAIT),
            Some(DriverCommand::Shutdown)
        ));
        assert!(driver.recv_timeout(Duration::from_millis(10)).is_none());
    }

    #[test]
    fn dropping_all_handles_yields_shutdown() {
        let (handle, driver) = Engine::driven(config(TriggerMode::Normal));
        let copy = handle.clone();
        drop(handle);
        assert!(driver.recv_timeout(Duration::from_millis(10)).is_none());

        drop(copy);
        assert!(matches!(
            driver.recv_timeout(WAIT),
            Some(DriverCommand::Shutdown)
        ));
    }
}
