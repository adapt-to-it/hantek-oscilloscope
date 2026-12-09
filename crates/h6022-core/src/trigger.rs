//! Trigger software in streaming.

use h6022_usb::{Channel, CodeScale};

use crate::types::{
    Level, LogicCond, LogicOp, Polarity, Slope, TriggerConfig, TriggerKind, WidthCondition,
};

/// Rivelatore con stato: i blocchi successivi sono un unico segnale continuo.
pub struct Trigger {
    config: TriggerConfig,
    sample_rate: f64,
    /// Holdoff in campioni: ceil(holdoff * sample_rate).
    holdoff_samples: u64,
    state: State,
    /// Tabelle e soglie dell'ultima scala vista da `feed_codes`.
    codes: Option<Box<CodeCache>>,
}

/// Per una coppia di scale: il volt di ogni codice e, per il fronte, le soglie sui codici.
/// Dipende solo dalla scala e dalla configurazione, che non cambia per tutta la vita del trigger.
struct CodeCache {
    scales: [CodeScale; 2],
    tables: [[f32; 256]; 2],
    edge: Option<EdgeCodes>,
}

impl CodeCache {
    fn new(scales: [CodeScale; 2], config: &TriggerConfig) -> CodeCache {
        // I valori sono gli stessi di `CodeScale::volts`.
        let tables = scales.map(|s| std::array::from_fn(|c| s.volts(c as u8)));
        let table = match config.source {
            Channel::Ch1 => &tables[0],
            Channel::Ch2 => &tables[1],
        };
        let edge = match config.kind {
            TriggerKind::Edge { .. } => EdgeCodes::new(table, config.level, config.hysteresis),
            _ => None,
        };
        CodeCache {
            scales,
            tables,
            edge,
        }
    }

    /// Stessa scala bit per bit: anche una scala NaN resta in cache.
    fn is_for(&self, scales: [CodeScale; 2]) -> bool {
        let bits = |s: [CodeScale; 2]| s.map(|s| [s.zero.to_bits(), s.volts_per_code.to_bits()]);
        bits(self.scales) == bits(scales)
    }
}

/// Soglie del fronte sui codici, per una tabella crescente: la salita si arma sotto `arm_rise`
/// e scatta da `fire_rise`, la discesa si arma da `arm_fall` e scatta sotto `fire_fall`.
#[derive(Clone, Copy)]
struct EdgeCodes {
    arm_rise: usize,
    fire_rise: usize,
    arm_fall: usize,
    fire_fall: usize,
}

impl EdgeCodes {
    /// `None` se la tabella non è crescente o una soglia non è un numero: allora vale la via in volt.
    fn new(table: &[f32; 256], level: f32, hysteresis: f32) -> Option<EdgeCodes> {
        let half = hysteresis.max(0.0) / 2.0;
        let (low, high) = (level - half, level + half);
        if [level, low, high].iter().any(|v| v.is_nan()) || !table.windows(2).all(|w| w[0] <= w[1])
        {
            return None;
        }
        Some(EdgeCodes {
            // volts(c) < low sotto `arm_rise`, volts(c) >= level da `fire_rise`.
            arm_rise: table.partition_point(|&v| v < low),
            fire_rise: table.partition_point(|&v| v < level),
            // volts(c) > high da `arm_fall`, volts(c) <= level sotto `fire_fall`.
            arm_fall: table.partition_point(|&v| v <= high),
            fire_fall: table.partition_point(|&v| v <= level),
        })
    }
}

/// Stato che attraversa i blocchi. Azzerato da `reset`.
#[derive(Default)]
struct State {
    crossing: Crossing,
    /// Inizio dell'impulso in corso (PulseWidth).
    pulse_start: Option<u64>,
    /// `Some(reached)` mentre il segnale è in un'escursione del runt.
    runt: Option<bool>,
    /// Ultimo campione dentro la fascia (Window).
    prev_inside: Option<bool>,
    /// Ultimo esito del pattern (Pattern).
    prev_match: Option<bool>,
    /// Indice dell'ultimo fronte, o del primo campione dopo reset (Timeout).
    last_edge: Option<u64>,
    timeout_fired: bool,
    /// Fronti del canale non sorgente (Logic, Sequence).
    crossing_other: Crossing,
    /// Indice dell'ultimo fronte A in attesa di B (Sequence).
    armed_at: Option<u64>,
    /// Indice dell'ultimo trigger emesso, per l'holdoff.
    last_trigger: Option<u64>,
}

/// Armo dei fronti con isteresi: il fronte di salita si arma sotto level - metà isteresi,
/// quello di discesa sopra level + metà isteresi.
#[derive(Default)]
struct Crossing {
    armed_rise: bool,
    armed_fall: bool,
}

impl Crossing {
    fn step(&mut self, v: f32, level: f32, half: f32) -> Option<Slope> {
        if v < level - half {
            self.armed_rise = true;
        }
        if v > level + half {
            self.armed_fall = true;
        }
        if self.armed_rise && v >= level {
            self.armed_rise = false;
            return Some(Slope::Rising);
        }
        if self.armed_fall && v <= level {
            self.armed_fall = false;
            return Some(Slope::Falling);
        }
        None
    }
}

impl Trigger {
    pub fn new(config: TriggerConfig, sample_rate: f64) -> Trigger {
        let holdoff_samples = (config.holdoff * sample_rate).ceil().max(0.0) as u64;
        Trigger {
            config,
            sample_rate,
            holdoff_samples,
            state: State::default(),
            codes: None,
        }
    }

    /// Esamina un blocco in volt. `ch1`/`ch2` hanno la stessa lunghezza (ch2 vuoto se assente);
    /// `first_sample` è l'indice assoluto del primo campione.
    /// Restituisce gli indici assoluti dei campioni di trigger, in ordine, rispettando l'holdoff.
    pub fn feed(&mut self, ch1: &[f32], ch2: &[f32], first_sample: u64) -> Vec<u64> {
        self.feed_with(ch1, ch2, first_sample, |v| v, |v| v)
    }

    /// Come `feed`, su codici ADC: `scales` li converte in volt, sonda compresa.
    /// Le soglie restano in volt, quindi il risultato è identico a `feed` sui volt convertiti.
    pub fn feed_codes(
        &mut self,
        ch1: &[u8],
        ch2: &[u8],
        scales: [CodeScale; 2],
        first_sample: u64,
    ) -> Vec<u64> {
        // Una tabella di 256 volt per canale: per ogni campione resta una lettura, senza
        // calcolo in virgola mobile. Tabelle e soglie si ricalcolano solo con un'altra scala.
        let cache = match self.codes.take() {
            Some(cache) if cache.is_for(scales) => cache,
            _ => Box::new(CodeCache::new(scales, &self.config)),
        };
        let out = match (self.config.kind, cache.edge) {
            (TriggerKind::Edge { slope }, Some(edge)) => {
                let src = match self.config.source {
                    Channel::Ch1 => ch1,
                    Channel::Ch2 => ch2,
                };
                let mut out = Vec::new();
                self.scan_edge_codes(src, edge, slope, first_sample, &mut out);
                out
            }
            _ => {
                let [t1, t2] = &cache.tables;
                self.feed_with(
                    ch1,
                    ch2,
                    first_sample,
                    |c| t1[usize::from(c)],
                    |c| t2[usize::from(c)],
                )
            }
        };
        self.codes = Some(cache);
        out
    }

    fn feed_with<S: Copy>(
        &mut self,
        ch1: &[S],
        ch2: &[S],
        first_sample: u64,
        v1: impl Fn(S) -> f32 + Copy,
        v2: impl Fn(S) -> f32 + Copy,
    ) -> Vec<u64> {
        let mut out = Vec::new();
        if matches!(self.config.kind, TriggerKind::Pattern { .. }) {
            // Il pattern usa sempre entrambi i canali: senza ch2 non si valuta nulla.
            let n = ch1.len().min(ch2.len());
            for i in 0..n {
                self.step_pattern(first_sample + i as u64, v1(ch1[i]), v2(ch2[i]), &mut out);
            }
            return out;
        }
        if matches!(
            self.config.kind,
            TriggerKind::Logic { .. } | TriggerKind::Sequence { .. }
        ) {
            // Come il pattern: servono entrambi i canali, `a` è la sorgente.
            let n = ch1.len().min(ch2.len());
            for i in 0..n {
                let idx = first_sample + i as u64;
                let (a, b) = match self.config.source {
                    Channel::Ch1 => (v1(ch1[i]), v2(ch2[i])),
                    Channel::Ch2 => (v2(ch2[i]), v1(ch1[i])),
                };
                self.step_dual(idx, a, b, &mut out);
            }
            return out;
        }
        match self.config.source {
            Channel::Ch1 => self.feed_source(ch1, first_sample, v1, &mut out),
            Channel::Ch2 => self.feed_source(ch2, first_sample, v2, &mut out),
        }
        out
    }

    /// Trigger su un solo canale.
    fn feed_source<S: Copy>(
        &mut self,
        src: &[S],
        first_sample: u64,
        volts: impl Fn(S) -> f32 + Copy,
        out: &mut Vec<u64>,
    ) {
        // Percorso diretto per il fronte, il caso più comune: niente match per campione.
        if let TriggerKind::Edge { slope } = self.config.kind {
            let level = self.config.level;
            let half = self.config.hysteresis.max(0.0) / 2.0;
            // Un solo fronte: l'armo dell'altro non influisce sugli eventi, si salta da un
            // campione di armo al campione che scatta.
            match slope {
                Slope::Rising => {
                    let mut armed = self.state.crossing.armed_rise;
                    let low = level - half;
                    scan_edges::<false, _>(
                        src,
                        &mut armed,
                        |c| volts(c) < low,
                        |c| volts(c) >= level,
                        |i| self.emit(first_sample + i as u64, out),
                    );
                    self.state.crossing.armed_rise = armed;
                }
                Slope::Falling => {
                    let mut armed = self.state.crossing.armed_fall;
                    let high = level + half;
                    scan_edges::<false, _>(
                        src,
                        &mut armed,
                        |c| volts(c) > high,
                        |c| volts(c) <= level,
                        |i| self.emit(first_sample + i as u64, out),
                    );
                    self.state.crossing.armed_fall = armed;
                }
                Slope::Either => {
                    for (i, &c) in src.iter().enumerate() {
                        if self.state.crossing.step(volts(c), level, half).is_some() {
                            self.emit(first_sample + i as u64, out);
                        }
                    }
                }
            }
            return;
        }
        for (i, &c) in src.iter().enumerate() {
            self.step(first_sample + i as u64, volts(c), out);
        }
    }

    /// Fronte su codici, con le soglie di `EdgeCodes`: la scansione confronta byte a blocchi.
    fn scan_edge_codes(
        &mut self,
        src: &[u8],
        edge: EdgeCodes,
        slope: Slope,
        first_sample: u64,
        out: &mut Vec<u64>,
    ) {
        match slope {
            Slope::Rising => {
                let mut armed = self.state.crossing.armed_rise;
                scan_edges::<true, _>(
                    src,
                    &mut armed,
                    |c| usize::from(c) < edge.arm_rise,
                    |c| usize::from(c) >= edge.fire_rise,
                    |i| self.emit(first_sample + i as u64, out),
                );
                self.state.crossing.armed_rise = armed;
            }
            Slope::Falling => {
                let mut armed = self.state.crossing.armed_fall;
                scan_edges::<true, _>(
                    src,
                    &mut armed,
                    |c| usize::from(c) >= edge.arm_fall,
                    |c| usize::from(c) < edge.fire_fall,
                    |i| self.emit(first_sample + i as u64, out),
                );
                self.state.crossing.armed_fall = armed;
            }
            Slope::Either => {
                let mut crossing = std::mem::take(&mut self.state.crossing);
                scan_either_codes(src, edge, &mut crossing, |i| {
                    self.emit(first_sample + i as u64, out)
                });
                self.state.crossing = crossing;
            }
        }
    }

    /// Dimentica lo stato (dopo una riconfigurazione).
    pub fn reset(&mut self) {
        self.state = State::default();
    }

    pub fn config(&self) -> &TriggerConfig {
        &self.config
    }

    fn step(&mut self, idx: u64, v: f32, out: &mut Vec<u64>) {
        let level = self.config.level;
        let half = self.config.hysteresis.max(0.0) / 2.0;
        match self.config.kind {
            TriggerKind::Edge { slope } => {
                if let Some(ev) = self.state.crossing.step(v, level, half)
                    && slope_matches(slope, ev)
                {
                    self.emit(idx, out);
                }
            }
            TriggerKind::PulseWidth {
                polarity,
                condition,
            } => {
                if let Some(ev) = self.state.crossing.step(v, level, half) {
                    let (start, end) = match polarity {
                        Polarity::Positive => (Slope::Rising, Slope::Falling),
                        Polarity::Negative => (Slope::Falling, Slope::Rising),
                    };
                    if ev == start {
                        self.state.pulse_start = Some(idx);
                    } else if ev == end
                        && let Some(s) = self.state.pulse_start.take()
                    {
                        let width = (idx - s) as f64 / self.sample_rate;
                        if width_ok(condition, width) {
                            self.emit(idx, out);
                        }
                    }
                }
            }
            TriggerKind::Runt {
                polarity,
                low,
                high,
            } => {
                let (start, reach, end) = match polarity {
                    Polarity::Positive => (v > low, v >= high, v < low),
                    Polarity::Negative => (v < high, v <= low, v > high),
                };
                let runt = self.state.runt;
                let next = match runt {
                    None => {
                        if start {
                            Some(reach)
                        } else {
                            None
                        }
                    }
                    Some(reached) => {
                        let reached = reached || reach;
                        if end {
                            if !reached {
                                self.emit(idx, out);
                            }
                            None
                        } else {
                            Some(reached)
                        }
                    }
                };
                self.state.runt = next;
            }
            TriggerKind::Window { low, high, enter } => {
                let inside = v >= low && v <= high;
                let fire = match self.state.prev_inside.replace(inside) {
                    Some(prev) if enter => !prev && inside,
                    Some(prev) => prev && !inside,
                    None => false,
                };
                if fire {
                    self.emit(idx, out);
                }
            }
            TriggerKind::Timeout { slope, seconds } => {
                let ev = self.state.crossing.step(v, level, half);
                let last = *self.state.last_edge.get_or_insert(idx);
                let elapsed = idx.saturating_sub(last) as f64;
                if !self.state.timeout_fired && elapsed >= seconds * self.sample_rate {
                    self.state.timeout_fired = true;
                    self.emit(idx, out);
                }
                if let Some(ev) = ev
                    && slope_matches(slope, ev)
                {
                    self.state.last_edge = Some(idx);
                    self.state.timeout_fired = false;
                }
            }
            TriggerKind::Pattern { .. }
            | TriggerKind::Logic { .. }
            | TriggerKind::Sequence { .. } => {}
        }
    }

    /// Un campione dei trigger a due canali: `a` dalla sorgente, `b` dall'altro canale.
    fn step_dual(&mut self, idx: u64, a: f32, b: f32, out: &mut Vec<u64>) {
        let level = self.config.level;
        let half = self.config.hysteresis.max(0.0) / 2.0;
        match self.config.kind {
            TriggerKind::Logic {
                op,
                conds,
                other_level,
            } => {
                let edge_a = self.state.crossing.step(a, level, half);
                let edge_b = self.state.crossing_other.step(b, other_level, half);
                let source = match self.config.source {
                    Channel::Ch1 => 0,
                    Channel::Ch2 => 1,
                };
                let ca = cond_ok(conds[source], op, a, level, edge_a);
                let cb = cond_ok(conds[1 - source], op, b, other_level, edge_b);
                let matched = match op {
                    LogicOp::And => ca && cb,
                    LogicOp::Or => ca || cb,
                };
                // Un fronte richiesto riarma anche se la combinazione era già vera.
                let edge_fired = (ca
                    && edge_a.is_some()
                    && matches!(conds[source], LogicCond::Edge(_)))
                    || (cb && edge_b.is_some() && matches!(conds[1 - source], LogicCond::Edge(_)));
                let was = self.state.prev_match.replace(matched);
                if matched && (was == Some(false) || edge_fired) {
                    self.emit(idx, out);
                }
            }
            TriggerKind::Sequence {
                slope_a,
                slope_b,
                other_level,
                delay,
            } => {
                let edge_a = self.state.crossing.step(a, level, half);
                let edge_b = self.state.crossing_other.step(b, other_level, half);
                if let Some(start) = self.state.armed_at
                    && let Some(ev) = edge_b
                    && slope_matches(slope_b, ev)
                    && (idx - start) as f64 >= delay * self.sample_rate
                {
                    self.state.armed_at = None;
                    self.emit(idx, out);
                }
                // Un nuovo A riparte da capo: B si misura dall'ultimo A.
                if let Some(ev) = edge_a
                    && slope_matches(slope_a, ev)
                {
                    self.state.armed_at = Some(idx);
                }
            }
            _ => {}
        }
    }

    fn step_pattern(&mut self, idx: u64, a: f32, b: f32, out: &mut Vec<u64>) {
        if let TriggerKind::Pattern { ch1, ch2 } = self.config.kind {
            let level = self.config.level;
            let matched = level_ok(ch1, a, level) && level_ok(ch2, b, level);
            // Scatta quando il pattern diventa vero, non finché resta vero.
            if self.state.prev_match.replace(matched) == Some(false) && matched {
                self.emit(idx, out);
            }
        }
    }

    /// Emette `idx` se l'holdoff dall'ultimo trigger è scaduto.
    fn emit(&mut self, idx: u64, out: &mut Vec<u64>) {
        if let Some(last) = self.state.last_trigger
            && idx < last + self.holdoff_samples
        {
            return;
        }
        self.state.last_trigger = Some(idx);
        out.push(idx);
    }
}

/// Fronti di `samples` con armo: `arm` arma, `fire` su un campione armato chiama `on_fire`
/// con il suo indice e disarma. `armed` passa da un blocco al successivo. Equivale a
/// `Crossing::step` su un solo fronte, ma scorre i tratti con `position`, senza rami per campione.
/// Con `CHUNKED` la ricerca prova prima un blocco intero senza uscita anticipata, che il
/// compilatore vettorizza sui byte.
fn scan_edges<const CHUNKED: bool, S: Copy>(
    samples: &[S],
    armed: &mut bool,
    arm: impl Fn(S) -> bool,
    fire: impl Fn(S) -> bool,
    mut on_fire: impl FnMut(usize),
) {
    let mut i = 0;
    while i < samples.len() {
        if !*armed {
            match first_match::<CHUNKED, S>(&samples[i..], &arm) {
                Some(p) => i += p,
                None => return,
            }
            *armed = true;
        }
        match first_match::<CHUNKED, S>(&samples[i..], &fire) {
            Some(p) => i += p,
            None => return,
        }
        *armed = false;
        on_fire(i);
        i += 1;
    }
}

/// Fronti di salita e discesa insieme su codici: gli stessi eventi di `Crossing::step` campione
/// per campione. Un campione che nello stato corrente non arma un fronte disarmato né fa
/// scattare uno armato non cambia nulla, quindi la ricerca a blocchi salta al primo che lo fa.
fn scan_either_codes(
    samples: &[u8],
    edge: EdgeCodes,
    crossing: &mut Crossing,
    mut on_fire: impl FnMut(usize),
) {
    // Codici minori di 256: le soglie stanno in u16, e le corsie strette vettorizzano meglio.
    let code = |at: usize| at as u16;
    let mut i = 0;
    while i < samples.len() {
        // Intervalli [da, a) dei codici che cambiano qualcosa per ciascun fronte.
        let rise = if crossing.armed_rise {
            (code(edge.fire_rise), 256)
        } else {
            (0, code(edge.arm_rise))
        };
        let fall = if crossing.armed_fall {
            (0, code(edge.fire_fall))
        } else {
            (code(edge.arm_fall), 256)
        };
        let hit = |c: u8| in_codes(c, rise) | in_codes(c, fall);
        match first_match::<true, _>(&samples[i..], hit) {
            Some(p) => i += p,
            None => return,
        }
        let c = usize::from(samples[i]);
        if c < edge.arm_rise {
            crossing.armed_rise = true;
        }
        if c >= edge.arm_fall {
            crossing.armed_fall = true;
        }
        if crossing.armed_rise && c >= edge.fire_rise {
            crossing.armed_rise = false;
            on_fire(i);
        } else if crossing.armed_fall && c < edge.fire_fall {
            crossing.armed_fall = false;
            on_fire(i);
        }
        i += 1;
    }
}

/// `c` in `[da, a)`, senza rami: sotto `da` la sottrazione gira e supera l'ampiezza.
fn in_codes(c: u8, (from, to): (u16, u16)) -> bool {
    u16::from(c).wrapping_sub(from) < to - from
}

/// Campioni per blocco della ricerca a blocchi.
const SCAN_BLOCK: usize = 32;

/// Indice del primo campione per cui `f` è vera.
fn first_match<const CHUNKED: bool, S: Copy>(
    samples: &[S],
    f: impl Fn(S) -> bool,
) -> Option<usize> {
    if !CHUNKED {
        return samples.iter().position(|&v| f(v));
    }
    let (blocks, rest) = samples.as_chunks::<SCAN_BLOCK>();
    for (k, block) in blocks.iter().enumerate() {
        if block.iter().fold(false, |hit, &v| hit | f(v)) {
            return block.iter().position(|&v| f(v)).map(|p| k * SCAN_BLOCK + p);
        }
    }
    rest.iter()
        .position(|&v| f(v))
        .map(|p| blocks.len() * SCAN_BLOCK + p)
}

fn slope_matches(slope: Slope, ev: Slope) -> bool {
    match slope {
        Slope::Either => true,
        s => s == ev,
    }
}

fn width_ok(condition: WidthCondition, d: f64) -> bool {
    match condition {
        WidthCondition::LessThan(x) => d < x,
        WidthCondition::GreaterThan(x) => d > x,
        WidthCondition::Within(a, b) => d >= a && d <= b,
        WidthCondition::Outside(a, b) => d < a || d > b,
    }
}

/// Esito della condizione di un canale. `Ignore` è neutro: vero in AND, falso in OR.
fn cond_ok(cond: LogicCond, op: LogicOp, v: f32, level: f32, edge: Option<Slope>) -> bool {
    match cond {
        LogicCond::Edge(slope) => edge.is_some_and(|ev| slope_matches(slope, ev)),
        LogicCond::High => v > level,
        LogicCond::Low => v < level,
        LogicCond::Ignore => op == LogicOp::And,
    }
}

fn level_ok(level: Level, v: f32, threshold: f32) -> bool {
    match level {
        Level::High => v > threshold,
        Level::Low => v < threshold,
        Level::DontCare => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 1000.0; // un campione = 1 ms

    fn cfg(
        source: Channel,
        kind: TriggerKind,
        level: f32,
        hysteresis: f32,
        holdoff: f64,
    ) -> TriggerConfig {
        TriggerConfig {
            source,
            kind,
            level,
            hysteresis,
            holdoff,
        }
    }

    fn edge(slope: Slope, level: f32, hysteresis: f32, holdoff: f64) -> Trigger {
        Trigger::new(
            cfg(
                Channel::Ch1,
                TriggerKind::Edge { slope },
                level,
                hysteresis,
                holdoff,
            ),
            SR,
        )
    }

    fn run(t: &mut Trigger, samples: &[f32]) -> Vec<u64> {
        t.feed(samples, &[], 0)
    }

    /// La scansione di un fronte dà gli stessi trigger di `Crossing::step`, anche a blocchi.
    #[test]
    fn edge_scan_matches_crossing_step_across_blocks() {
        let mut x = 7u32;
        let signal: Vec<f32> = (0..20_000)
            .map(|i| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (x >> 24) as f32 / 255.0 - 0.5;
                (i as f32 * 0.01).sin() + 0.3 * noise
            })
            .collect();
        for slope in [Slope::Rising, Slope::Falling] {
            for hysteresis in [0.0, 0.2] {
                let half = hysteresis / 2.0;
                let mut crossing = Crossing::default();
                let expected: Vec<u64> = (0..signal.len())
                    .filter(|&i| crossing.step(signal[i], 0.1, half) == Some(slope))
                    .map(|i| i as u64)
                    .collect();
                assert!(expected.len() > 10);
                let mut t = edge(slope, 0.1, hysteresis, 0.0);
                let mut got = Vec::new();
                for (k, block) in signal.chunks(777).enumerate() {
                    got.extend(t.feed(block, &[], (k * 777) as u64));
                }
                assert_eq!(got, expected, "{slope:?} isteresi {hysteresis}");
            }
        }
    }

    #[test]
    fn edge_rising_fires_on_crossing_up() {
        let mut t = edge(Slope::Rising, 0.5, 0.0, 0.0);
        assert_eq!(run(&mut t, &[0.0, 0.0, 1.0, 1.0, 0.0, 1.0]), vec![2, 5]);
    }

    #[test]
    fn edge_falling_fires_on_crossing_down() {
        let mut t = edge(Slope::Falling, 0.5, 0.0, 0.0);
        assert_eq!(run(&mut t, &[1.0, 1.0, 0.0, 0.0, 1.0, 0.0]), vec![2, 5]);
    }

    #[test]
    fn edge_either_fires_on_both_slopes() {
        let mut t = edge(Slope::Either, 0.5, 0.0, 0.0);
        assert_eq!(run(&mut t, &[0.0, 1.0, 0.0]), vec![1, 2]);
    }

    #[test]
    fn edge_hysteresis_ignores_noise_around_level() {
        // Isteresi 0.4: il fronte di salita si arma solo sotto -0.2.
        let mut t = edge(Slope::Rising, 0.0, 0.4, 0.0);
        assert_eq!(
            run(&mut t, &[0.05, -0.1, 0.05, -0.1, 0.05]),
            Vec::<u64>::new()
        );
        assert_eq!(t.feed(&[-0.3, 0.05], &[], 5), vec![6]);
    }

    #[test]
    fn edge_fires_once_when_crossing_is_split_across_blocks() {
        let mut t = edge(Slope::Rising, 0.5, 0.0, 0.0);
        assert_eq!(t.feed(&[0.0, 0.0], &[], 0), Vec::<u64>::new());
        assert_eq!(t.feed(&[1.0, 1.0], &[], 2), vec![2]);
        assert_eq!(t.feed(&[1.0], &[], 4), Vec::<u64>::new());
    }

    #[test]
    fn edge_on_ch2_without_ch2_never_fires() {
        let mut t = Trigger::new(
            cfg(
                Channel::Ch2,
                TriggerKind::Edge {
                    slope: Slope::Rising,
                },
                0.5,
                0.0,
                0.0,
            ),
            SR,
        );
        assert_eq!(t.feed(&[0.0, 1.0], &[], 0), Vec::<u64>::new());
        assert_eq!(t.feed(&[0.0, 0.0], &[0.0, 1.0], 2), vec![3]);
    }

    #[test]
    fn pulse_width_positive_within_and_outside_condition() {
        let kind = TriggerKind::PulseWidth {
            polarity: Polarity::Positive,
            condition: WidthCondition::Within(0.002, 0.004),
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR);
        // Impulso da 3 ms, inizio al campione 2, fine al 5.
        assert_eq!(
            run(&mut t, &[0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]),
            vec![5]
        );

        // Impulso da 5 ms: fuori da Within(0.002, 0.004) ma dentro Outside, quindi scatta.
        let mut t = Trigger::new(
            cfg(
                Channel::Ch1,
                TriggerKind::PulseWidth {
                    polarity: Polarity::Positive,
                    condition: WidthCondition::Outside(0.002, 0.004),
                },
                0.5,
                0.0,
                0.0,
            ),
            SR,
        );
        assert_eq!(run(&mut t, &[0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0]), vec![6]);

        let mut t = Trigger::new(
            cfg(
                Channel::Ch1,
                TriggerKind::PulseWidth {
                    polarity: Polarity::Positive,
                    condition: WidthCondition::LessThan(0.003),
                },
                0.5,
                0.0,
                0.0,
            ),
            SR,
        );
        assert_eq!(
            run(&mut t, &[0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0]),
            Vec::<u64>::new()
        );
    }

    #[test]
    fn pulse_width_negative_ends_on_rising_edge() {
        let kind = TriggerKind::PulseWidth {
            polarity: Polarity::Negative,
            condition: WidthCondition::Within(0.001, 0.002),
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR);
        // Impulso sotto il livello da 1 campione alla discesa in 1, risalita in 3: 2 ms.
        assert_eq!(run(&mut t, &[1.0, 0.0, 0.0, 1.0, 1.0]), vec![3]);
    }

    #[test]
    fn pulse_width_split_across_blocks() {
        let kind = TriggerKind::PulseWidth {
            polarity: Polarity::Positive,
            condition: WidthCondition::Within(0.002, 0.004),
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR);
        assert_eq!(t.feed(&[0.0, 0.0, 1.0], &[], 0), Vec::<u64>::new());
        assert_eq!(t.feed(&[1.0, 1.0, 0.0], &[], 3), vec![5]);
    }

    #[test]
    fn runt_positive_fires_when_pulse_returns_below_low() {
        let kind = TriggerKind::Runt {
            polarity: Polarity::Positive,
            low: 0.3,
            high: 0.8,
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.0, 0.0, 0.0), SR);
        // Primo impulso non arriva a high (rientro a 2), secondo lo supera (nessun trigger).
        assert_eq!(run(&mut t, &[0.0, 0.5, 0.2, 0.0, 0.5, 0.9, 0.2]), vec![2]);
    }

    #[test]
    fn runt_negative_fires_when_dip_returns_above_high() {
        let kind = TriggerKind::Runt {
            polarity: Polarity::Negative,
            low: 0.2,
            high: 0.7,
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.0, 0.0, 0.0), SR);
        // Primo dip non arriva a low (rientro a 2), secondo lo supera (nessun trigger).
        assert_eq!(run(&mut t, &[1.0, 0.5, 0.8, 1.0, 0.5, 0.1, 0.8]), vec![2]);
    }

    #[test]
    fn window_enter_and_exit() {
        let samples = [0.1, 0.5, 0.9, 0.5, 0.1, 0.5];
        let kind = |enter| TriggerKind::Window {
            low: 0.3,
            high: 0.7,
            enter,
        };

        let mut t = Trigger::new(cfg(Channel::Ch1, kind(true), 0.0, 0.0, 0.0), SR);
        assert_eq!(run(&mut t, &samples), vec![1, 3, 5]);

        let mut t = Trigger::new(cfg(Channel::Ch1, kind(false), 0.0, 0.0, 0.0), SR);
        assert_eq!(run(&mut t, &samples), vec![2, 4]);

        // Partire già dentro non conta come ingresso.
        let mut t = Trigger::new(cfg(Channel::Ch1, kind(true), 0.0, 0.0, 0.0), SR);
        assert_eq!(run(&mut t, &[0.5, 0.5]), Vec::<u64>::new());
    }

    #[test]
    fn timeout_fires_once_then_rearms_on_next_edge() {
        // Timeout di 5 campioni.
        let kind = TriggerKind::Timeout {
            slope: Slope::Rising,
            seconds: 0.005,
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR);
        // Fronte di salita a 1, timeout a 6; fronte a 8, timeout a 13.
        let samples = [
            0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
        ];
        assert_eq!(run(&mut t, &samples), vec![6, 13]);
    }

    #[test]
    fn timeout_restarts_from_first_sample_after_reset() {
        let kind = TriggerKind::Timeout {
            slope: Slope::Rising,
            seconds: 0.005,
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR);
        assert_eq!(t.feed(&[0.0, 0.0, 0.0], &[], 0), Vec::<u64>::new());
        t.reset();
        assert_eq!(t.feed(&[0.0; 6], &[], 100), vec![105]);
    }

    #[test]
    fn pattern_fires_when_combined_condition_becomes_true() {
        let kind = TriggerKind::Pattern {
            ch1: Level::High,
            ch2: Level::Low,
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR);
        let ch1 = [0.0, 1.0, 1.0, 1.0, 0.0, 1.0];
        let ch2 = [1.0, 0.0, 0.0, 1.0, 1.0, 0.0];
        assert_eq!(t.feed(&ch1, &ch2, 0), vec![1, 5]);
    }

    #[test]
    fn pattern_without_ch2_never_fires() {
        let kind = TriggerKind::Pattern {
            ch1: Level::High,
            ch2: Level::DontCare,
        };
        let mut t = Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR);
        assert_eq!(t.feed(&[0.0, 1.0], &[], 0), Vec::<u64>::new());
    }

    #[test]
    fn holdoff_suppresses_triggers_closer_than_holdoff_samples() {
        // Holdoff 2.5 ms a 1 kHz: ceil -> 3 campioni.
        let mut t = edge(Slope::Rising, 0.5, 0.0, 0.0025);
        assert_eq!(
            run(&mut t, &[0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]),
            vec![1, 5]
        );
    }

    #[test]
    fn holdoff_applies_across_blocks() {
        let mut t = edge(Slope::Rising, 0.5, 0.0, 0.0025);
        assert_eq!(t.feed(&[0.0, 1.0, 0.0], &[], 0), vec![1]);
        assert_eq!(t.feed(&[1.0, 0.0, 1.0], &[], 3), vec![5]);
    }

    fn logic(op: LogicOp, ch1: LogicCond, ch2: LogicCond, other_level: f32) -> Trigger {
        let kind = TriggerKind::Logic {
            op,
            conds: [ch1, ch2],
            other_level,
        };
        Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR)
    }

    #[test]
    fn logic_or_fires_on_edge_of_either_channel_with_own_levels() {
        // CH1 soglia 0.5, CH2 soglia 2.0: il valore 1.0 su CH2 non è un fronte.
        let mut t = logic(
            LogicOp::Or,
            LogicCond::Edge(Slope::Rising),
            LogicCond::Edge(Slope::Rising),
            2.0,
        );
        let ch1 = [0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let ch2 = [0.0, 0.0, 1.0, 0.0, 3.0, 3.0];
        assert_eq!(t.feed(&ch1, &ch2, 0), vec![1, 4]);
    }

    #[test]
    fn logic_and_edge_qualified_by_level_of_other_channel() {
        // Fronte di salita su CH1 solo mentre CH2 è sopra 2.0.
        let mut t = logic(
            LogicOp::And,
            LogicCond::Edge(Slope::Rising),
            LogicCond::High,
            2.0,
        );
        let ch1 = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
        let ch2 = [0.0, 0.0, 3.0, 3.0, 3.0, 3.0];
        assert_eq!(t.feed(&ch1, &ch2, 0), vec![3, 5]);
    }

    #[test]
    fn logic_and_levels_fire_once_when_combination_becomes_true() {
        let mut t = logic(LogicOp::And, LogicCond::High, LogicCond::Low, 2.0);
        let ch1 = [0.0, 1.0, 1.0, 1.0, 0.0, 1.0];
        let ch2 = [3.0, 3.0, 1.0, 1.0, 1.0, 1.0];
        assert_eq!(t.feed(&ch1, &ch2, 0), vec![2, 5]);
    }

    #[test]
    fn logic_ignore_is_neutral_in_or() {
        let mut t = logic(
            LogicOp::Or,
            LogicCond::Ignore,
            LogicCond::Edge(Slope::Falling),
            2.0,
        );
        assert_eq!(t.feed(&[0.0, 1.0, 0.0], &[3.0, 3.0, 0.0], 0), vec![2]);
    }

    #[test]
    fn logic_with_ch2_as_source_swaps_levels() {
        // Sorgente CH2: CH2 usa `level` (0.5), CH1 usa `other_level` (2.0).
        let kind = TriggerKind::Logic {
            op: LogicOp::Or,
            conds: [LogicCond::Edge(Slope::Rising), LogicCond::Ignore],
            other_level: 2.0,
        };
        let mut t = Trigger::new(cfg(Channel::Ch2, kind, 0.5, 0.0, 0.0), SR);
        assert_eq!(t.feed(&[0.0, 1.0, 3.0], &[0.0, 0.0, 0.0], 0), vec![2]);
    }

    fn sequence(delay: f64) -> Trigger {
        let kind = TriggerKind::Sequence {
            slope_a: Slope::Rising,
            slope_b: Slope::Falling,
            other_level: 2.0,
            delay,
        };
        Trigger::new(cfg(Channel::Ch1, kind, 0.5, 0.0, 0.0), SR)
    }

    #[test]
    fn sequence_fires_on_first_b_after_a() {
        let mut t = sequence(0.0);
        // B a 1 prima di A: ignorato. A a 3, B a 5 e 7: scatta solo a 5.
        let ch1 = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let ch2 = [3.0, 0.0, 3.0, 3.0, 3.0, 0.0, 3.0, 0.0];
        assert_eq!(t.feed(&ch1, &ch2, 0), vec![5]);
    }

    #[test]
    fn sequence_delay_skips_early_b() {
        // Ritardo 3 ms: A a 1, B a 2 troppo presto, B a 4 valido.
        let mut t = sequence(0.003);
        let ch1 = [0.0, 1.0, 1.0, 1.0, 1.0];
        let ch2 = [3.0, 3.0, 0.0, 3.0, 0.0];
        assert_eq!(t.feed(&ch1, &ch2, 0), vec![4]);
    }

    #[test]
    fn sequence_across_blocks() {
        let mut t = sequence(0.0);
        assert_eq!(t.feed(&[0.0, 1.0], &[3.0, 3.0], 0), Vec::<u64>::new());
        assert_eq!(t.feed(&[1.0, 1.0], &[3.0, 0.0], 2), vec![3]);
    }

    #[test]
    fn dual_triggers_need_both_channels() {
        let mut t = sequence(0.0);
        assert_eq!(t.feed(&[0.0, 1.0, 0.0], &[], 0), Vec::<u64>::new());
    }

    /// Tutti i tipi, da entrambe le sorgenti, con scale diverse sui due canali e codici
    /// saturi a 0 e 255: `feed_codes` deve trovare gli stessi trigger di `feed` sui volt.
    #[test]
    fn every_kind_triggers_on_codes_like_on_volts() {
        let s1 = CodeScale {
            zero: 127.3,
            volts_per_code: 0.0391,
        };
        let s2 = CodeScale {
            zero: 129.1,
            volts_per_code: 0.0196,
        };
        // CH1 sinusoide che satura; CH2 onda quadra a frequenza diversa.
        let c1: Vec<u8> = (0..6000)
            .map(|i| (128.0 + 180.0 * (i as f32 * 0.011).sin()).clamp(0.0, 255.0) as u8)
            .collect();
        let c2: Vec<u8> = (0..6000)
            .map(|i| if (i / 173) % 2 == 0 { 20 } else { 230 })
            .collect();
        let v1: Vec<f32> = c1.iter().map(|&c| s1.volts(c)).collect();
        let v2: Vec<f32> = c2.iter().map(|&c| s2.volts(c)).collect();
        let kinds = [
            TriggerKind::Edge {
                slope: Slope::Either,
            },
            TriggerKind::PulseWidth {
                polarity: Polarity::Positive,
                condition: WidthCondition::GreaterThan(50.0 / SR),
            },
            TriggerKind::Runt {
                polarity: Polarity::Positive,
                low: -1.0,
                high: 1.5,
            },
            TriggerKind::Window {
                low: -1.0,
                high: 1.0,
                enter: true,
            },
            TriggerKind::Timeout {
                slope: Slope::Rising,
                seconds: 100.0 / SR,
            },
            TriggerKind::Pattern {
                ch1: Level::High,
                ch2: Level::Low,
            },
            TriggerKind::Logic {
                op: LogicOp::And,
                conds: [LogicCond::Edge(Slope::Rising), LogicCond::High],
                other_level: 0.5,
            },
            TriggerKind::Sequence {
                slope_a: Slope::Rising,
                slope_b: Slope::Falling,
                other_level: 0.5,
                delay: 10.0 / SR,
            },
        ];
        let mut fired = 0;
        for kind in kinds {
            for source in [Channel::Ch1, Channel::Ch2] {
                // Livello 5 V: oltre la portata di CH2, mai raggiunto se non saturando CH1.
                for level in [0.3, 5.0] {
                    let config = cfg(source, kind, level, 0.1, 0.0);
                    // Blocchi irregolari: lo stato del trigger deve attraversarli uguale.
                    let (mut expected, mut got) = (Vec::new(), Vec::new());
                    let (mut tv, mut tc) = (Trigger::new(config, SR), Trigger::new(config, SR));
                    let mut start = 0;
                    for len in [1, 999, 2000, 3000] {
                        let r = start..start + len;
                        expected.extend(tv.feed(&v1[r.clone()], &v2[r.clone()], start as u64));
                        got.extend(tc.feed_codes(&c1[r.clone()], &c2[r], [s1, s2], start as u64));
                        start += len;
                    }
                    fired += usize::from(!expected.is_empty());
                    assert_eq!(got, expected, "{kind:?} {source:?} livello {level}");
                }
            }
        }
        // Il confronto ha senso solo se molti casi scattano davvero.
        assert!(fired >= 12, "solo {fired} casi con trigger");
    }

    /// Fronti di salita, discesa ed entrambi su codici, con soglie sui codici: stessi trigger della via
    /// in volt per scale crescenti, decrescenti e piatte, livelli fuori portata o non
    /// numerici e blocchi che non sono multipli del blocco di scansione.
    #[test]
    fn edge_on_codes_matches_volts_for_every_scale_and_level() {
        let mut x = 99u32;
        let codes: Vec<u8> = (0..12_000)
            .map(|i| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (x >> 24) as f32 - 128.0;
                (128.0 + 90.0 * (i as f32 * 0.004).sin() + 0.2 * noise).clamp(0.0, 255.0) as u8
            })
            .collect();
        let scales = [
            CodeScale {
                zero: 127.3,
                volts_per_code: 0.0391,
            },
            CodeScale {
                zero: 128.0,
                volts_per_code: 0.04,
            },
            CodeScale {
                zero: 100.0,
                volts_per_code: -0.03,
            },
            CodeScale {
                zero: 128.0,
                volts_per_code: 0.0,
            },
        ];
        let levels = [
            -9.0,
            -1.0,
            0.0,
            0.3,
            2.0,
            9.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];
        let mut fired = 0;
        for scale in scales {
            let volts: Vec<f32> = codes.iter().map(|&c| scale.volts(c)).collect();
            for slope in [Slope::Rising, Slope::Falling, Slope::Either] {
                for level in levels {
                    for hysteresis in [0.0, 0.08, 0.1, 0.16, 1.5] {
                        for source in [Channel::Ch1, Channel::Ch2] {
                            let config =
                                cfg(source, TriggerKind::Edge { slope }, level, hysteresis, 0.0);
                            let (mut expected, mut got) = (Vec::new(), Vec::new());
                            let (mut tv, mut tc) =
                                (Trigger::new(config, SR), Trigger::new(config, SR));
                            let mut start = 0;
                            for len in [1, 31, 32, 33, 1000, 2003, 3000, 5900] {
                                let r = start..start + len;
                                let (v, c) = (&volts[r.clone()], &codes[r]);
                                let first = start as u64;
                                if source == Channel::Ch1 {
                                    expected.extend(tv.feed(v, &[], first));
                                    got.extend(tc.feed_codes(
                                        c,
                                        &[],
                                        [scale, CodeScale::IDENTITY],
                                        first,
                                    ));
                                } else {
                                    expected.extend(tv.feed(&[], v, first));
                                    got.extend(tc.feed_codes(
                                        &[],
                                        c,
                                        [CodeScale::IDENTITY, scale],
                                        first,
                                    ));
                                }
                                start += len;
                            }
                            fired += usize::from(!expected.is_empty());
                            assert_eq!(
                                got, expected,
                                "{slope:?} {source:?} scala {scale:?} livello {level} isteresi {hysteresis}"
                            );
                        }
                    }
                }
            }
        }
        assert!(fired >= 20, "solo {fired} casi con trigger");
    }

    /// Le tabelle in cache seguono la scala: con una scala diversa a ogni blocco, anche non
    /// crescente, i trigger sono quelli dei volt convertiti blocco per blocco.
    #[test]
    fn codes_follow_the_scale_of_each_block() {
        let codes: Vec<u8> = (0..9_000)
            .map(|i| (128.0 + 100.0 * (i as f32 * 0.01).sin()) as u8)
            .collect();
        let scales = [
            CodeScale {
                zero: 128.0,
                volts_per_code: 0.04,
            },
            CodeScale {
                zero: 128.0,
                volts_per_code: 0.01,
            },
            CodeScale {
                zero: 128.0,
                volts_per_code: -0.04,
            },
        ];
        for slope in [Slope::Rising, Slope::Falling, Slope::Either] {
            let config = cfg(Channel::Ch1, TriggerKind::Edge { slope }, 0.5, 0.1, 0.0);
            let (mut tv, mut tc) = (Trigger::new(config, SR), Trigger::new(config, SR));
            let (mut expected, mut got) = (Vec::new(), Vec::new());
            for (k, block) in codes.chunks(700).enumerate() {
                let scale = scales[k % 3];
                let volts: Vec<f32> = block.iter().map(|&c| scale.volts(c)).collect();
                let first = (k * 700) as u64;
                expected.extend(tv.feed(&volts, &[], first));
                got.extend(tc.feed_codes(block, &[], [scale, CodeScale::IDENTITY], first));
            }
            assert!(expected.len() > 5, "{slope:?}: {} trigger", expected.len());
            assert_eq!(got, expected, "{slope:?}");
        }
    }

    #[test]
    fn codes_trigger_like_their_volts() {
        let scale = CodeScale {
            zero: 128.0,
            volts_per_code: 0.04,
        };
        let codes: Vec<u8> = (0..4000)
            .map(|i| (128.0 + 100.0 * (i as f32 * 0.013).sin()) as u8)
            .collect();
        let volts: Vec<f32> = codes.iter().map(|&c| scale.volts(c)).collect();
        for slope in [Slope::Rising, Slope::Falling, Slope::Either] {
            let config = cfg(Channel::Ch2, TriggerKind::Edge { slope }, 1.0, 0.2, 0.0);
            let expected = Trigger::new(config, SR).feed(&[], &volts, 0);
            let got =
                Trigger::new(config, SR).feed_codes(&[], &codes, [CodeScale::IDENTITY, scale], 0);
            assert!(!expected.is_empty());
            assert_eq!(got, expected, "{slope:?}");
        }
    }
}
