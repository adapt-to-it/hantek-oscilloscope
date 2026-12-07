use std::time::Instant;

use h6022_core::{EngineConfig, Frame, Slope, TriggerConfig, TriggerKind, TriggerMode};
use h6022_dsp::Waveform;
use h6022_usb::{AcquisitionConfig, Channel, ChannelMode, Coupling, SampleRate, VoltageRange};
use h6022_view::analysis::{WindowName, spectrum_view, xy_view};
use h6022_view::measures::snapshot;
use h6022_view::tools::{FilterSettings, FilterType, MathOp, filtered, math_trace};
use h6022_view::trace::{Viewport, columns, encode_display};

fn time<T>(name: &str, mut f: impl FnMut() -> T) {
    f();
    let n = 10;
    let t = Instant::now();
    for _ in 0..n {
        std::hint::black_box(f());
    }
    println!(
        "{name:<28}{:>8.2} ms",
        t.elapsed().as_secs_f64() * 1e3 / n as f64
    );
}

fn main() {
    let n = 1_000_000;
    let rate = 1e6;
    let wave = |ph: f32| Waveform {
        samples: (0..n)
            .map(|i| {
                (((i as f32 * 0.01 + ph).sin() * 100.0 + 0.01 * ((i * 7919) % 100) as f32).round())
                    * 0.02
            })
            .collect(),
        sample_rate: rate,
        t0: -0.25,
    };
    let frame = Frame {
        sequence: 1,
        ch1: wave(0.0),
        ch2: Some(wave(1.0)),
        triggered: true,
        trigger_sample: Some(0),
        config: EngineConfig {
            acquisition: AcquisitionConfig {
                sample_rate: SampleRate(1),
                mode: ChannelMode::Dual,
                range: [VoltageRange::V5; 2],
                coupling: [Coupling::Dc; 2],
            },
            trigger: TriggerConfig {
                source: Channel::Ch1,
                kind: TriggerKind::Edge {
                    slope: Slope::Rising,
                },
                level: 0.0,
                hysteresis: 0.0,
                holdoff: 0.0,
            },
            mode: TriggerMode::Auto,
            record_length: n,
            pretrigger: 0.25,
            probe: [1.0, 1.0],
        },
    };
    let full = Viewport {
        t_start: -0.25,
        t_end: 0.75,
        columns: 1500,
    };
    let zoom = Viewport {
        t_start: 0.0,
        t_end: 0.01,
        columns: 1500,
    };
    let lp = FilterSettings {
        channel: 0,
        kind: FilterType::LowPass,
        cutoff_hz: 10e3,
    };
    let none = FilterSettings {
        channel: 0,
        kind: FilterType::None,
        cutoff_hz: 10e3,
    };

    time("frame clone", || frame.clone());
    time("filtered (none = clone)", || filtered(&frame, &none));
    time("filtered lowpass", || filtered(&frame, &lp));
    time("math derivative", || {
        math_trace(&frame, MathOp::Derivative, 1.0)
    });
    time("math add", || math_trace(&frame, MathOp::Add, 1.0));
    time("columns 1ch full", || columns(&frame.ch1, &full));
    time("columns 1ch zoom", || columns(&frame.ch1, &zoom));
    time("encode full (2ch)", || {
        encode_display(&frame, [true, true], None, &full)
    });
    time("encode zoom (2ch)", || {
        encode_display(&frame, [true, true], None, &zoom)
    });
    time("measures snapshot (2ch)", || snapshot(&frame, [true, true]));
    time("spectrum flat-top", || {
        spectrum_view(&frame, [true, true], WindowName::FlatTop, 2048)
    });
    time("xy_view", || xy_view(&frame, 4096));
    println!("-- display tick, current path --");
    time("none, no math, full", || {
        let f = filtered(&frame, &none);
        let m = math_trace(&f, MathOp::Off, 1.0);
        encode_display(&f, [true, true], m.as_ref(), &full)
    });
    time("lowpass+derivative, full", || {
        let f = filtered(&frame, &lp);
        let m = math_trace(&f, MathOp::Derivative, 1.0);
        encode_display(&f, [true, true], m.as_ref(), &full)
    });
    println!("-- simulated cache hit: filter+math reused, only encode runs --");
    let cached = filtered(&frame, &lp);
    let cached_math = math_trace(&cached, MathOp::Derivative, 1.0);
    time("hit, full view", || {
        encode_display(&cached, [true, true], cached_math.as_ref(), &full)
    });
    time("hit, zoomed view", || {
        encode_display(&cached, [true, true], cached_math.as_ref(), &zoom)
    });
    time("miss + store (clone)", || {
        let f = filtered(&frame, &lp);
        let m = math_trace(&f, MathOp::Derivative, 1.0);
        (f.clone(), m.clone())
    });
}
