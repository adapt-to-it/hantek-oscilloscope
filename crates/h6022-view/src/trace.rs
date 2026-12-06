//! Riduzione di un frame in colonne (min, max) per il display e formato binario di scambio.
//!
//! Formato di `encode_display`, little endian, header di 36 byte:
//! - u64 `sequence`
//! - f64 `t_start`, f64 `t_end` (secondi relativi al trigger)
//! - f64 `sample_rate` (Hz)
//! - u8 `flags`: bit 0 = frame sincronizzato sul trigger
//! - u8 `channels`: bit 0 = CH1 presente, bit 1 = CH2 presente, bit 2 = traccia M presente
//! - u16 `columns`
//!
//! Seguono, per ogni traccia presente in ordine CH1, CH2, M: `columns` f32 dei minimi,
//! poi `columns` f32 dei massimi. Una colonna senza dati vale NaN.

use std::ops::Range;

use h6022_core::{ChannelSamples, Frame};
use h6022_dsp::Waveform;

pub const HEADER_LEN: usize = 36;
/// Colonne massime accettate da `encode_display`.
pub const MAX_COLUMNS: usize = 8192;

/// Intervallo di tempo visibile e numero di colonne del display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub t_start: f64,
    pub t_end: f64,
    pub columns: usize,
}

/// Minimi e massimi per colonna, lunghi `Viewport::columns`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ColumnTrace {
    pub min: Vec<f32>,
    pub max: Vec<f32>,
}

/// Riduce `wave` alle colonne di `view`. La colonna `c` copre
/// `[t_start + c·dt, t_start + (c+1)·dt)` con `dt = (t_end - t_start) / columns`.
pub fn columns(wave: &Waveform, view: &Viewport) -> ColumnTrace {
    columns_by(wave.samples.len(), wave.sample_rate, wave.t0, view, |r| {
        let slice = &wave.samples[r];
        Some(
            slice
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                    (lo.min(v), hi.max(v))
                }),
        )
    })
}

/// Come `columns`, ma sui campioni di un canale: per i codici ADC cerca gli estremi in u8
/// e converte in volt solo due valori per colonna.
pub fn channel_columns(ch: &ChannelSamples, view: &Viewport) -> ColumnTrace {
    columns_by(ch.len(), ch.sample_rate(), ch.t0(), view, |r| {
        ch.extremes(r)
    })
}

/// `extremes` riceve intervalli di indici non vuoti dentro `0..len`.
fn columns_by(
    len: usize,
    sample_rate: f64,
    t0: f64,
    view: &Viewport,
    extremes: impl Fn(Range<usize>) -> Option<(f32, f32)>,
) -> ColumnTrace {
    let n = view.columns;
    let mut trace = ColumnTrace {
        min: vec![f32::NAN; n],
        max: vec![f32::NAN; n],
    };
    let span = view.t_end - view.t_start;
    if n == 0
        || span.is_nan()
        || span <= 0.0
        || sample_rate.is_nan()
        || sample_rate <= 0.0
        || len == 0
    {
        return trace;
    }
    let dt = span / n as f64;
    // Indice del primo campione con tempo >= t.
    let index_at = |t: f64| ((t - t0) * sample_rate).ceil().clamp(0.0, len as f64) as usize;
    let mut next = index_at(view.t_start);
    for c in 0..n {
        let start = next;
        let end = index_at(view.t_start + (c + 1) as f64 * dt);
        next = end;
        if start >= end {
            continue;
        }
        if let Some((lo, hi)) = extremes(start..end) {
            trace.min[c] = lo;
            trace.max[c] = hi;
        }
    }
    trace
}

/// Codifica le tracce dei canali presenti e attivi in `enabled`, più la traccia `math`
/// se presente, nel formato descritto sopra. `view.columns` viene limitato a `1..=MAX_COLUMNS`.
pub fn encode_display(
    frame: &Frame,
    enabled: [bool; 2],
    math: Option<&Waveform>,
    view: &Viewport,
) -> Vec<u8> {
    let view = Viewport {
        columns: view.columns.clamp(1, MAX_COLUMNS),
        ..*view
    };
    let channels: Vec<&ChannelSamples> = [Some(&frame.ch1), frame.ch2.as_ref()]
        .into_iter()
        .zip(enabled)
        .filter_map(|(ch, on)| ch.filter(|_| on))
        .collect();
    let traces = channels.len() + usize::from(math.is_some());
    let mask = u8::from(enabled[0])
        | (u8::from(enabled[1] && frame.ch2.is_some()) << 1)
        | (u8::from(math.is_some()) << 2);
    let mut out = Vec::with_capacity(HEADER_LEN + traces * view.columns * 8);
    out.extend_from_slice(&frame.sequence.to_le_bytes());
    out.extend_from_slice(&view.t_start.to_le_bytes());
    out.extend_from_slice(&view.t_end.to_le_bytes());
    out.extend_from_slice(&frame.ch1.sample_rate().to_le_bytes());
    out.push(u8::from(frame.triggered));
    out.push(mask);
    out.extend_from_slice(&(view.columns as u16).to_le_bytes());
    let traces = channels
        .into_iter()
        .map(|ch| channel_columns(ch, &view))
        .chain(math.map(|wave| columns(wave, &view)));
    for trace in traces {
        for v in trace.min.iter().chain(&trace.max) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_on_codes_match_columns_on_volts() {
        let scale = h6022_usb::CodeScale {
            zero: 127.6,
            volts_per_code: 0.0391,
        };
        let codes: Vec<u8> = (0..10_007u32).map(|i| (i * 37 % 256) as u8).collect();
        let ch = ChannelSamples::from_codes(codes, scale, 1e6, -0.002);
        for n in [1, 7, 640, 8192, 20_000] {
            let view = Viewport {
                t_start: -0.0025,
                t_end: 0.009,
                columns: n,
            };
            let on_codes = channel_columns(&ch, &view);
            let on_volts = columns(&ch.volts(), &view);
            // NaN != NaN: confronta i bit.
            let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&on_codes.min), bits(&on_volts.min), "{n} colonne");
            assert_eq!(bits(&on_codes.max), bits(&on_volts.max), "{n} colonne");
        }
    }

    fn ramp(len: usize, rate: f64, t0: f64) -> Waveform {
        Waveform {
            samples: (0..len).map(|i| i as f32).collect(),
            sample_rate: rate,
            t0,
        }
    }

    #[test]
    fn columns_split_samples_by_time() {
        let wave = ramp(100, 100.0, -0.5);
        let view = Viewport {
            t_start: -0.5,
            t_end: 0.5,
            columns: 10,
        };
        let trace = columns(&wave, &view);
        assert_eq!(trace.min[0], 0.0);
        assert_eq!(trace.max[0], 9.0);
        assert_eq!(trace.min[9], 90.0);
        assert_eq!(trace.max[9], 99.0);
    }

    #[test]
    fn columns_outside_data_are_nan() {
        let wave = ramp(10, 100.0, 0.0);
        let view = Viewport {
            t_start: -0.1,
            t_end: 0.1,
            columns: 4,
        };
        let trace = columns(&wave, &view);
        assert!(trace.min[0].is_nan() && trace.min[1].is_nan());
        assert_eq!(trace.min[2], 0.0);
        assert_eq!(trace.max[3], 9.0);
    }

    #[test]
    fn more_columns_than_samples_leaves_gaps() {
        let wave = ramp(2, 10.0, 0.0);
        let view = Viewport {
            t_start: 0.0,
            t_end: 0.2,
            columns: 8,
        };
        let trace = columns(&wave, &view);
        assert_eq!(trace.min.iter().filter(|v| !v.is_nan()).count(), 2);
    }

    /// Due campioni costanti a `value`, a 2 Hz da t = 0.
    fn costante(value: f32) -> Waveform {
        Waveform {
            samples: vec![value; 2],
            sample_rate: 2.0,
            t0: 0.0,
        }
    }

    /// Frame a due canali con campioni costanti: CH1 = 1 V, CH2 = 2 V.
    fn frame_due_canali() -> Frame {
        Frame {
            sequence: 3,
            ch1: costante(1.0).into(),
            ch2: Some(costante(2.0).into()),
            triggered: true,
            trigger_sample: Some(0),
            config: crate::settings::ViewSettings::default().initial_config(),
        }
    }

    fn valore_f32(out: &[u8], offset: usize) -> f32 {
        f32::from_le_bytes(out[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn bit_2_della_maschera_segnala_la_traccia_m() {
        let f = frame_due_canali();
        let m = costante(5.0);
        let view = Viewport {
            t_start: 0.0,
            t_end: 1.0,
            columns: 1,
        };
        let out = encode_display(&f, [true, true], Some(&m), &view);
        assert_eq!(out[33], 0b111);
        let out_senza_m = encode_display(&f, [true, true], None, &view);
        assert_eq!(out_senza_m[33], 0b011);
    }

    #[test]
    fn traccia_m_segue_ch2_nei_dati() {
        let f = frame_due_canali();
        let m = costante(5.0);
        let view = Viewport {
            t_start: 0.0,
            t_end: 1.0,
            columns: 1,
        };
        let out = encode_display(&f, [true, true], Some(&m), &view);
        // Header di 36 byte, poi min e max (1 colonna) per CH1, CH2 e M.
        assert_eq!(out.len(), HEADER_LEN + 3 * 2 * 4);
        assert_eq!(valore_f32(&out, HEADER_LEN), 1.0);
        assert_eq!(valore_f32(&out, HEADER_LEN + 8), 2.0);
        assert_eq!(valore_f32(&out, HEADER_LEN + 16), 5.0);
        assert_eq!(valore_f32(&out, HEADER_LEN + 20), 5.0);
    }

    #[test]
    fn traccia_m_con_ch2_disattivato_segue_ch1() {
        let f = frame_due_canali();
        let m = costante(5.0);
        let view = Viewport {
            t_start: 0.0,
            t_end: 1.0,
            columns: 1,
        };
        let out = encode_display(&f, [true, false], Some(&m), &view);
        assert_eq!(out[33], 0b101);
        assert_eq!(valore_f32(&out, HEADER_LEN + 8), 5.0);
    }
}
