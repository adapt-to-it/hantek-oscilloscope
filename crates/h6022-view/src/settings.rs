//! Impostazioni di visualizzazione scelte dall'utente e loro effetto sulla configurazione del motore.

use h6022_core::{EngineConfig, Slope, TriggerConfig, TriggerKind, TriggerMode};
use h6022_usb::{AcquisitionConfig, Channel, ChannelMode, Coupling, SampleRate, VoltageRange};
use serde::{Deserialize, Serialize};

use crate::timebase::{
    DIVISIONS_X, MAX_RECORD, acquisition_for, range_for, time_steps, volt_steps,
};
use crate::trace::Viewport;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSettings {
    pub enabled: bool,
    pub volts_per_div: f32,
    pub offset_div: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewSettings {
    pub channels: [ChannelSettings; 2],
    /// Secondi per divisione.
    pub time_per_div: f64,
    /// Spostamento orizzontale in secondi (positivo = la vista va a destra).
    pub horizontal_offset: f64,
    /// Profondità di memoria: campioni massimi per canale in un frame (`RECORD_LIMITS`).
    /// Sotto MAX_RECORD abbassa la frequenza alle basi dei tempi lunghe, e con lei i byte per
    /// frame: serve su un collegamento remoto lento o su una macchina piccola.
    #[serde(default = "default_max_record")]
    pub max_record: usize,
}

fn default_max_record() -> usize {
    MAX_RECORD
}

impl Default for ViewSettings {
    fn default() -> Self {
        let ch = ChannelSettings {
            enabled: true,
            volts_per_div: 1.0,
            offset_div: 0.0,
        };
        ViewSettings {
            channels: [
                ch,
                ChannelSettings {
                    offset_div: -3.0,
                    ..ch
                },
            ],
            time_per_div: 100e-6,
            horizontal_offset: 0.0,
            max_record: MAX_RECORD,
        }
    }
}

impl ViewSettings {
    /// Le 10 divisioni visibili, centrate su `horizontal_offset`.
    pub fn viewport(&self, columns: usize) -> Viewport {
        let half = f64::from(DIVISIONS_X) / 2.0 * self.time_per_div;
        Viewport {
            t_start: self.horizontal_offset - half,
            t_end: self.horizontal_offset + half,
            columns,
        }
    }

    /// Configurazione iniziale del motore: trigger Auto sul fronte di salita di CH1 a 1,5 V,
    /// accoppiamento DC, sonde x1, poi `apply`.
    pub fn initial_config(&self) -> EngineConfig {
        let mut config = EngineConfig {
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
            pretrigger: 0.5,
            probe: [1.0, 1.0],
        };
        self.apply(&mut config);
        config
    }

    /// Allinea la vista a una configurazione cambiata da fuori (MCP, CLI). Se `apply` darebbe
    /// già la stessa acquisizione, la vista resta; altrimenti deriva canali, base dei tempi e
    /// volt/div dalla configurazione, dove esiste un valore della scala che li riproduce.
    pub fn reconciled(&self, config: &EngineConfig) -> ViewSettings {
        let mut expected = *config;
        self.apply(&mut expected);
        let a = &config.acquisition;
        let e = &expected.acquisition;
        if a.sample_rate == e.sample_rate
            && a.mode == e.mode
            && a.range == e.range
            && config.record_length == expected.record_length
        {
            return *self;
        }
        let mut next = *self;
        next.channels[1].enabled = a.mode == ChannelMode::Dual;
        let window =
            config.record_length as f64 / f64::from(a.sample_rate.hz()) / f64::from(DIVISIONS_X);
        if let Some(t) = time_steps()
            .iter()
            .copied()
            .min_by(|x, y| (x - window).abs().total_cmp(&(y - window).abs()))
        {
            next.time_per_div = t;
        }
        for ch in 0..2 {
            let view = self.channels[ch];
            if range_for(view.volts_per_div, view.offset_div, config.probe[ch]) == a.range[ch] {
                continue;
            }
            if let Some(v) = volt_steps()
                .iter()
                .copied()
                .rfind(|&v| range_for(v, view.offset_div, config.probe[ch]) == a.range[ch])
            {
                next.channels[ch].volts_per_div = v;
            }
        }
        next
    }

    /// Frequenza, numero di canali, record e portate che servono a questa vista.
    pub fn apply(&self, config: &mut EngineConfig) {
        self.apply_timebase(config);
        for ch in 0..2 {
            self.apply_range(ch, config);
        }
    }

    /// Come `apply`, ma solo per ciò che cambia rispetto a `previous`: base dei tempi, CH2 e
    /// profondità di memoria decidono frequenza, canali e record; V/div e offset di un canale la sua portata. Il resto
    /// della configurazione, magari impostato da MCP o CLI, resta com'è.
    pub fn apply_changes(&self, previous: &ViewSettings, config: &mut EngineConfig) {
        if self.time_per_div != previous.time_per_div
            || self.channels[1].enabled != previous.channels[1].enabled
            || self.max_record != previous.max_record
        {
            self.apply_timebase(config);
        }
        for ch in 0..2 {
            let (now, before) = (self.channels[ch], previous.channels[ch]);
            if now.volts_per_div != before.volts_per_div || now.offset_div != before.offset_div {
                self.apply_range(ch, config);
            }
        }
    }

    /// Portata di `ch` per V/div, offset e sonda correnti.
    pub fn apply_range(&self, ch: usize, config: &mut EngineConfig) {
        let view = self.channels[ch];
        config.acquisition.range[ch] =
            range_for(view.volts_per_div, view.offset_div, config.probe[ch]);
    }

    /// Applica la profondità di memoria a una configurazione arrivata da fuori, per esempio quella
    /// di un server remoto appena collegato: se il record supera il limite, frequenza e record
    /// tornano quelli della base dei tempi. Vero se `config` è cambiata.
    pub fn limit_record(&self, config: &mut EngineConfig) -> bool {
        if config.record_length <= self.max_record {
            return false;
        }
        let before = *config;
        self.apply_timebase(config);
        *config != before
    }

    fn apply_timebase(&self, config: &mut EngineConfig) {
        let mode = if self.channels[1].enabled {
            ChannelMode::Dual
        } else {
            ChannelMode::Single
        };
        let (rate, record) = acquisition_for(self.time_per_div, mode, self.max_record);
        config.acquisition.sample_rate = rate;
        config.acquisition.mode = mode;
        config.record_length = record;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconciled_keeps_view_when_config_is_its_own() {
        let view = ViewSettings::default();
        assert_eq!(view.reconciled(&view.initial_config()), view);
    }

    #[test]
    fn reconciled_follows_external_config() {
        let view = ViewSettings::default();
        let mut config = view.initial_config();
        config.acquisition.mode = ChannelMode::Single;
        config.acquisition.sample_rate = SampleRate::nearest(4e6);
        config.record_length = 8000;
        config.acquisition.range[0] = VoltageRange::V0_5;
        let next = view.reconciled(&config);
        assert!(!next.channels[1].enabled);
        assert_eq!(next.time_per_div, 2e-4);
        assert_eq!(next.channels[0].volts_per_div, 0.1);
    }

    /// Cambiare i V/div non deve riportare frequenza e record a quelli della base dei tempi.
    #[test]
    fn apply_changes_keeps_external_timebase() {
        let view = ViewSettings::default();
        let mut config = view.initial_config();
        config.acquisition.sample_rate = SampleRate::nearest(16e6);
        config.record_length = 1000;
        let mut next = view;
        next.channels[0].volts_per_div = 0.1;
        next.apply_changes(&view, &mut config);
        assert_eq!(config.acquisition.sample_rate, SampleRate::nearest(16e6));
        assert_eq!(config.record_length, 1000);
        assert_eq!(config.acquisition.range[0], range_for(0.1, 0.0, 1.0));
        assert_eq!(config.acquisition.range[1], VoltageRange::V5);

        let mut slower = next;
        slower.time_per_div = 1e-3;
        slower.apply_changes(&next, &mut config);
        let (rate, record) = acquisition_for(1e-3, ChannelMode::Dual, MAX_RECORD);
        assert_eq!(config.acquisition.sample_rate, rate);
        assert_eq!(config.record_length, record);
    }

    #[test]
    fn memory_depth_change_reapplies_timebase() {
        let mut view = ViewSettings {
            time_per_div: 1e-3,
            ..ViewSettings::default()
        };
        let mut config = view.initial_config();
        let previous = view;
        view.max_record = 10_000;
        view.apply_changes(&previous, &mut config);
        assert_eq!(config.record_length, 10_000);
        assert_eq!(
            (config.acquisition.sample_rate, config.record_length),
            acquisition_for(1e-3, ChannelMode::Dual, 10_000)
        );
        // La configurazione è quella della vista: la riconciliazione non cambia nulla.
        assert_eq!(view.reconciled(&config), view);
    }

    #[test]
    fn view_without_memory_depth_deserializes_to_auto() {
        let json = r#"{"channels":[{"enabled":true,"voltsPerDiv":1,"offsetDiv":0},
            {"enabled":false,"voltsPerDiv":1,"offsetDiv":0}],"timePerDiv":0.001,"horizontalOffset":0}"#;
        let view: ViewSettings = serde_json::from_str(json).unwrap();
        assert_eq!(view.max_record, MAX_RECORD);
    }

    #[test]
    fn limit_record_lowers_an_external_record_over_the_limit() {
        let auto = ViewSettings {
            time_per_div: 1e-3,
            ..ViewSettings::default()
        };
        let remote = auto.initial_config();
        assert_eq!(remote.record_length, 160_000);

        let mut config = remote;
        assert!(!auto.limit_record(&mut config), "Auto non limita");
        let small = ViewSettings {
            max_record: 10_000,
            ..auto
        };
        assert!(small.limit_record(&mut config));
        assert_eq!(config.record_length, 10_000);
        assert!(!small.limit_record(&mut config), "già nel limite");
    }
}
