//! Tipi condivisi del motore.

use h6022_dsp::Waveform;
use h6022_usb::{AcquisitionConfig, Channel, CodeScale};

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    Device(#[from] h6022_usb::Error),
    #[error("engine stopped")]
    Stopped,
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
}

pub type CoreResult<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Slope {
    Rising,
    Falling,
    Either,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Polarity {
    Positive,
    Negative,
}

/// Condizione sulla durata, in secondi.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WidthCondition {
    LessThan(f64),
    GreaterThan(f64),
    Within(f64, f64),
    Outside(f64, f64),
}

/// Livello logico richiesto su un canale nel trigger a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Level {
    High,
    Low,
    DontCare,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TriggerKind {
    /// Attraversamento di `level`.
    Edge { slope: Slope },
    /// Impulso di `polarity` rispetto a `level` la cui durata soddisfa `condition`.
    /// Il punto di trigger è la fine dell'impulso.
    PulseWidth {
        polarity: Polarity,
        condition: WidthCondition,
    },
    /// Impulso che supera `low` ma torna indietro senza superare `high`.
    Runt {
        polarity: Polarity,
        low: f32,
        high: f32,
    },
    /// Il segnale entra (`enter` = true) o esce dalla fascia low..high.
    Window { low: f32, high: f32, enter: bool },
    /// Nessun fronte di `slope` per almeno `seconds`.
    Timeout { slope: Slope, seconds: f64 },
    /// Entrambi i canali confrontati con `level`; scatta quando il pattern diventa vero.
    Pattern { ch1: Level, ch2: Level },
    /// Una condizione per canale, combinate con `op`. Il canale sorgente usa `level`,
    /// l'altro `other_level`. Scatta quando la combinazione diventa vera o quando un fronte
    /// richiesto avviene mentre la combinazione è vera.
    Logic {
        op: LogicOp,
        conds: [LogicCond; 2],
        other_level: f32,
    },
    /// Fronte A sul canale sorgente (`level`), poi il primo fronte B sull'altro canale
    /// (`other_level`) che arriva almeno `delay` secondi dopo A. Il punto di trigger è B.
    Sequence {
        slope_a: Slope,
        slope_b: Slope,
        other_level: f32,
        delay: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum LogicOp {
    And,
    Or,
}

/// Condizione di un canale nel trigger logico. `Ignore` vale vero in AND e falso in OR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum LogicCond {
    Edge(Slope),
    High,
    Low,
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TriggerConfig {
    pub source: Channel,
    pub kind: TriggerKind,
    /// Soglia in volt.
    pub level: f32,
    /// Isteresi in volt attorno a `level`, contro i falsi trigger del rumore.
    pub hysteresis: f32,
    /// Tempo minimo tra due trigger, in secondi.
    pub holdoff: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TriggerMode {
    /// Frame non sincronizzato se il trigger manca per `AUTO_TIMEOUT`.
    Auto,
    /// Solo frame sincronizzati.
    Normal,
    /// Un frame sincronizzato, poi stato `Stopped`.
    Single,
    /// Nessun trigger: frame continui degli ultimi campioni.
    Roll,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineConfig {
    pub acquisition: AcquisitionConfig,
    pub trigger: TriggerConfig,
    pub mode: TriggerMode,
    /// Campioni per canale in ogni frame.
    pub record_length: usize,
    /// Frazione 0..1 del frame prima del punto di trigger.
    pub pretrigger: f32,
    /// Attenuazione della sonda per canale (1 o 10).
    pub probe: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum RunState {
    Running,
    /// In attesa di trigger (Normal o Single).
    Armed,
    Stopped,
}

/// Stato del dispositivo USB: `Missing` finché l'Hantek non è collegato.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum DeviceState {
    #[default]
    Connected,
    Missing,
}

impl DeviceState {
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceState::Connected => "connected",
            DeviceState::Missing => "missing",
        }
    }
}

/// Frame pronto per display, misure e client.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Numero progressivo dall'avvio del motore.
    pub sequence: u64,
    pub ch1: ChannelSamples,
    /// `None` in modalità a un canale.
    pub ch2: Option<ChannelSamples>,
    pub triggered: bool,
    /// Indice assoluto del campione di trigger dall'ultima configurazione.
    pub trigger_sample: Option<u64>,
    pub config: EngineConfig,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineStats {
    pub frames: u64,
    pub triggers: u64,
    pub samples: u64,
    /// Campioni al secondo ricevuti, media sull'ultimo secondo.
    pub sample_rate_measured: f64,
    /// Interruzioni del flusso dall'avvio: ognuna chiude un segmento continuo.
    pub segments: u64,
    /// Campioni dell'ultimo segmento chiuso dall'ultima configurazione; 0 se nessuno.
    pub last_segment_samples: u64,
    /// Trigger scartati perché il loro record attraversava un'interruzione.
    pub triggers_cut: u64,
}

/// Campioni di un canale in un frame.
///
/// Il motore li conserva come codici ADC a 8 bit con la loro scala, sonda compresa: un quarto
/// della memoria dei volt f32, senza perdita. `volts` li converte a ogni chiamata senza
/// conservare il risultato, così un frame condiviso non raddoppia la memoria: chi usa i volt
/// più volte tiene la `Waveform` restituita. Per il display e le decimazioni `extremes` e
/// `sample` leggono i codici e convertono solo i valori scelti. I risultati di filtri e
/// calcoli, che cadono tra un codice e l'altro, nascono direttamente in volt con `from_volts`.
#[derive(Debug, Clone)]
pub struct ChannelSamples {
    data: Samples,
    sample_rate: f64,
    t0: f64,
}

#[derive(Debug, Clone)]
enum Samples {
    Codes(Vec<u8>, CodeScale),
    Volts(Vec<f32>),
}

impl ChannelSamples {
    /// `t0`: tempo del primo campione in secondi rispetto al trigger.
    pub fn from_codes(codes: Vec<u8>, scale: CodeScale, sample_rate: f64, t0: f64) -> Self {
        ChannelSamples {
            data: Samples::Codes(codes, scale),
            sample_rate,
            t0,
        }
    }

    pub fn from_volts(wave: Waveform) -> Self {
        ChannelSamples {
            data: Samples::Volts(wave.samples),
            sample_rate: wave.sample_rate,
            t0: wave.t0,
        }
    }

    /// Codici ADC e scala, se i campioni vengono dall'ADC.
    pub fn codes(&self) -> Option<(&[u8], CodeScale)> {
        match &self.data {
            Samples::Codes(codes, scale) => Some((codes.as_slice(), *scale)),
            Samples::Volts(_) => None,
        }
    }

    /// Campioni in volt, sonda compresa. Converte tutto il canale a ogni chiamata.
    pub fn volts(&self) -> Waveform {
        let samples = match &self.data {
            Samples::Codes(codes, scale) => {
                let mut samples = Vec::new();
                scale.to_volts_slice(codes, &mut samples);
                samples
            }
            Samples::Volts(samples) => samples.clone(),
        };
        Waveform {
            samples,
            sample_rate: self.sample_rate,
            t0: self.t0,
        }
    }

    /// Campione `i` in volt. Panica se `i >= len()`.
    pub fn sample(&self, i: usize) -> f32 {
        match &self.data {
            Samples::Codes(codes, scale) => scale.volts(codes[i]),
            Samples::Volts(samples) => samples[i],
        }
    }

    /// Minimo e massimo in volt dei campioni `range`, `None` se l'intervallo è vuoto.
    /// Sui codici cerca gli estremi in u8 e converte solo quei due valori: la scala è
    /// lineare, quindi gli estremi dei codici sono quelli dei volt.
    pub fn extremes(&self, range: std::ops::Range<usize>) -> Option<(f32, f32)> {
        match &self.data {
            Samples::Codes(codes, scale) => {
                let slice = codes.get(range).filter(|s| !s.is_empty())?;
                let (lo, hi) = slice
                    .iter()
                    .fold((u8::MAX, u8::MIN), |(lo, hi), &c| (lo.min(c), hi.max(c)));
                let (a, b) = (scale.volts(lo), scale.volts(hi));
                Some((a.min(b), a.max(b)))
            }
            Samples::Volts(samples) => {
                let slice = samples.get(range).filter(|s| !s.is_empty())?;
                Some(
                    slice
                        .iter()
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                            (lo.min(v), hi.max(v))
                        }),
                )
            }
        }
    }

    pub fn len(&self) -> usize {
        match &self.data {
            Samples::Codes(codes, _) => codes.len(),
            Samples::Volts(samples) => samples.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    pub fn t0(&self) -> f64 {
        self.t0
    }
}

impl From<Waveform> for ChannelSamples {
    fn from(wave: Waveform) -> Self {
        ChannelSamples::from_volts(wave)
    }
}

/// Uguali se hanno gli stessi volt, comunque siano conservati.
impl PartialEq for ChannelSamples {
    fn eq(&self, other: &Self) -> bool {
        self.sample_rate == other.sample_rate
            && self.t0 == other.t0
            && self.len() == other.len()
            && (0..self.len()).all(|i| self.sample(i) == other.sample(i))
    }
}
