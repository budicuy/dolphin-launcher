use std::f32::consts::{PI, TAU};

use crate::UiSfxKind;

pub const SAMPLE_RATE: u32 = 48_000;
const SR_F: f32 = SAMPLE_RATE as f32;

/// Deterministic xorshift64 PRNG returning values in `[-1.0, 1.0]`.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_f32(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        let u = (x >> 40) as f32 / ((1u64 << 24) as f32);
        u * 2.0 - 1.0
    }
}

#[derive(Clone, Copy)]
enum BiquadKind {
    LowPass,
    HighPass,
    BandPass,
    LowShelf,
    Peaking,
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn new(kind: BiquadKind, freq: f32, q: f32, gain_db: f32) -> Self {
        let mut b = Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        };
        b.set_params(kind, freq, q, gain_db);
        b
    }

    fn set_params(&mut self, kind: BiquadKind, freq: f32, q: f32, gain_db: f32) {
        let f = freq.clamp(10.0, SR_F * 0.49);
        let w0 = TAU * f / SR_F;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let q = q.max(0.05);

        let (b0, b1, b2, a0, a1, a2) = match kind {
            BiquadKind::LowPass => {
                let alpha = sin_w0 / (2.0 * q);
                let b1 = 1.0 - cos_w0;
                let b0 = b1 * 0.5;
                (b0, b1, b0, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
            }
            BiquadKind::HighPass => {
                let alpha = sin_w0 / (2.0 * q);
                let b1 = -(1.0 + cos_w0);
                let b0 = (1.0 + cos_w0) * 0.5;
                (b0, b1, b0, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
            }
            BiquadKind::BandPass => {
                let alpha = sin_w0 / (2.0 * q);
                (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
            }
            BiquadKind::LowShelf => {
                let a = 10.0_f32.powf(gain_db / 40.0);
                let sqrt_a = a.sqrt();
                let alpha = sin_w0 * 0.5 * ((a + 1.0 / a) * (1.0 / q - 1.0) + 2.0).max(0.01).sqrt();
                let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha);
                let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
                let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha);
                let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + 2.0 * sqrt_a * alpha;
                let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
                let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - 2.0 * sqrt_a * alpha;
                (b0, b1, b2, a0, a1, a2)
            }
            BiquadKind::Peaking => {
                let a = 10.0_f32.powf(gain_db / 40.0);
                let alpha = sin_w0 / (2.0 * q);
                let b0 = 1.0 + alpha * a;
                let b1 = -2.0 * cos_w0;
                let b2 = 1.0 - alpha * a;
                let a0 = 1.0 + alpha / a;
                let a1 = -2.0 * cos_w0;
                let a2 = 1.0 - alpha / a;
                (b0, b1, b2, a0, a1, a2)
            }
        };

        let inv_a0 = 1.0 / a0;
        self.b0 = b0 * inv_a0;
        self.b1 = b1 * inv_a0;
        self.b2 = b2 * inv_a0;
        self.a1 = a1 * inv_a0;
        self.a2 = a2 * inv_a0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

#[derive(Clone, Copy)]
enum OscType {
    Sine,
    Triangle,
}

#[inline]
fn osc_sample(kind: OscType, phase: f32) -> f32 {
    match kind {
        OscType::Sine => (phase * TAU).sin(),
        OscType::Triangle => {
            let p = phase.fract();
            if p < 0.25 {
                4.0 * p
            } else if p < 0.75 {
                2.0 - 4.0 * p
            } else {
                4.0 * p - 4.0
            }
        }
    }
}

#[inline]
fn exp_ramp(start: f32, end: f32, t: f32, dur: f32) -> f32 {
    if dur <= 0.0 || t >= dur {
        return end;
    }
    if t <= 0.0 {
        return start;
    }
    let ratio = (end / start.max(1e-6)).max(1e-6);
    start * ratio.powf(t / dur)
}

#[inline]
fn gain_env(t: f32, attack: f32, decay: f32, level: f32) -> f32 {
    if t < 0.0 || t > decay {
        return 0.0;
    }
    if t < attack {
        let frac = t / attack.max(1e-6);
        0.0001 + (level - 0.0001) * frac
    } else {
        let rem = (decay - attack).max(1e-6);
        exp_ramp(level, 0.0001, t - attack, rem)
    }
}

struct SharedBuffers {
    air_l: Vec<f32>,
    air_r: Vec<f32>,
    soft_tap: Vec<f32>,
    ir_l: Vec<f32>,
    ir_r: Vec<f32>,
}

impl SharedBuffers {
    fn generate() -> Self {
        let mut rng = Rng::new(0x5053_355F_4155_4449);

        // 520ms satin stereo air buffer
        let air_len = (SR_F * 0.52) as usize;
        let mut air_l = vec![0.0; air_len];
        let mut air_r = vec![0.0; air_len];
        for buf in [&mut air_l, &mut air_r] {
            let (mut b0, mut b1, mut b2, mut lp) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for s in buf.iter_mut() {
                let w = rng.next_f32();
                b0 = 0.997 * b0 + w * 0.028;
                b1 = 0.985 * b1 + w * 0.034;
                b2 = 0.950 * b2 + w * 0.045;
                let pink = (b0 + b1 + b2) * 0.65;
                lp = lp * 0.68 + pink * 0.32;
                *s = lp;
            }
        }

        // 45ms muffled dark felt/polymer impulse buffer
        let tap_len = (SR_F * 0.045) as usize;
        let mut soft_tap = vec![0.0; tap_len];
        let mut tap_lp = 0.0_f32;
        for (i, s) in soft_tap.iter_mut().enumerate() {
            let env = (-(i as f32) / (tap_len as f32 * 0.16)).exp();
            let w = rng.next_f32() * env;
            tap_lp = tap_lp * 0.82 + w * 0.18;
            *s = tap_lp * 2.8;
        }

        // 660ms stereo spatial hall IR
        let ir_len = (SR_F * 0.66) as usize;
        let mut ir_l = vec![0.0; ir_len];
        let mut ir_r = vec![0.0; ir_len];
        let early_ms = [0.017_f32, 0.029, 0.043, 0.061];
        for (ch, buf) in [&mut ir_l, &mut ir_r].iter_mut().enumerate() {
            let mut prev = 0.0_f32;
            for (i, s) in buf.iter_mut().enumerate() {
                let t = i as f32 / ir_len as f32;
                let env = (1.0 - t).powf(2.35);
                let raw = rng.next_f32() * env;
                prev = prev * 0.76 + raw * 0.24;
                *s = prev * 0.34;
            }
            for (idx, &ms) in early_ms.iter().enumerate() {
                let pos = ((ms + ch as f32 * 0.004) * SR_F) as usize;
                if pos < ir_len {
                    let stereo_scale = if idx % 2 == ch { 1.0 } else { 0.7 };
                    buf[pos] += (0.22 / (idx as f32 + 1.0)) * stereo_scale;
                }
            }
        }

        Self {
            air_l,
            air_r,
            soft_tap,
            ir_l,
            ir_r,
        }
    }
}

struct Buses {
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    rev_l: Vec<f32>,
    rev_r: Vec<f32>,
}

impl Buses {
    fn new(len: usize) -> Self {
        Self {
            dry_l: vec![0.0; len],
            dry_r: vec![0.0; len],
            rev_l: vec![0.0; len],
            rev_r: vec![0.0; len],
        }
    }

    #[inline]
    fn add_mono(&mut self, idx: usize, sample: f32, pan: f32, rev_amt: f32) {
        if idx >= self.dry_l.len() {
            return;
        }
        let pan = pan.clamp(-1.0, 1.0);
        let angle = (pan + 1.0) * 0.25 * PI;
        let gl = angle.cos();
        let gr = angle.sin();
        let l = sample * gl;
        let r = sample * gr;
        self.dry_l[idx] += l;
        self.dry_r[idx] += r;
        if rev_amt > 0.0 {
            self.rev_l[idx] += l * rev_amt;
            self.rev_r[idx] += r * rev_amt;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_soft_impulse(
    buses: &mut Buses,
    bufs: &SharedBuffers,
    start_s: f32,
    freq_hz: f32,
    q: f32,
    level: f32,
    dur: f32,
    rev_amt: f32,
    pan: f32,
) {
    let start_idx = (start_s * SR_F) as usize;
    let total = ((dur + 0.02) * SR_F) as usize;
    let mut bp = Biquad::new(BiquadKind::BandPass, freq_hz, q, 0.0);
    for i in 0..total {
        let t = i as f32 / SR_F;
        let raw = bufs.soft_tap.get(i).copied().unwrap_or(0.0);
        let filtered = bp.process(raw);
        let g = gain_env(t, 0.003, dur, level);
        buses.add_mono(start_idx + i, filtered * g, pan, rev_amt);
    }
}

#[allow(clippy::too_many_arguments)]
fn add_air_whoosh(
    buses: &mut Buses,
    bufs: &SharedBuffers,
    start_s: f32,
    start_hz: f32,
    end_hz: f32,
    q: f32,
    level: f32,
    attack: f32,
    dur: f32,
    pan: f32,
    rev_amt: f32,
) {
    let start_idx = (start_s * SR_F) as usize;
    let total = ((dur + 0.04) * SR_F) as usize;
    let mut bp_l = Biquad::new(BiquadKind::BandPass, start_hz, q, 0.0);
    let mut bp_r = Biquad::new(BiquadKind::BandPass, start_hz, q, 0.0);
    let pan = pan.clamp(-1.0, 1.0);
    let angle = (pan + 1.0) * 0.25 * PI;
    let gl = angle.cos();
    let gr = angle.sin();

    for i in 0..total {
        let idx = start_idx + i;
        if idx >= buses.dry_l.len() {
            break;
        }
        let t = i as f32 / SR_F;
        let freq = exp_ramp(start_hz, end_hz, t, dur);
        if i % 8 == 0 {
            bp_l.set_params(BiquadKind::BandPass, freq, q, 0.0);
            bp_r.set_params(BiquadKind::BandPass, freq, q, 0.0);
        }
        let g = gain_env(t, attack, dur, level);
        let sl = bp_l.process(bufs.air_l.get(i).copied().unwrap_or(0.0)) * g * gl;
        let sr = bp_r.process(bufs.air_r.get(i).copied().unwrap_or(0.0)) * g * gr;
        buses.dry_l[idx] += sl;
        buses.dry_r[idx] += sr;
        if rev_amt > 0.0 {
            buses.rev_l[idx] += sl * rev_amt;
            buses.rev_r[idx] += sr * rev_amt;
        }
    }
}

struct VelvetOpts {
    kind: OscType,
    start_hz: f32,
    end_hz: f32,
    level: f32,
    attack: f32,
    decay: f32,
    lp_start: f32,
    lp_end: f32,
    pan: f32,
    rev_amt: f32,
}

fn add_velvet_tone(buses: &mut Buses, start_s: f32, opts: VelvetOpts) {
    let start_idx = (start_s * SR_F) as usize;
    let total = ((opts.decay + 0.05) * SR_F) as usize;
    let mut lp = Biquad::new(BiquadKind::LowPass, opts.lp_start, 0.7, 0.0);
    let mut phase = 0.0_f32;

    for i in 0..total {
        let t = i as f32 / SR_F;
        let freq = if (opts.end_hz - opts.start_hz).abs() > 1e-4 {
            exp_ramp(opts.start_hz, opts.end_hz, t, opts.decay * 0.85)
        } else {
            opts.start_hz
        };
        if i % 8 == 0 && (opts.lp_end - opts.lp_start).abs() > 1e-2 {
            let lp_f = exp_ramp(opts.lp_start, opts.lp_end, t, opts.decay * 0.9);
            lp.set_params(BiquadKind::LowPass, lp_f, 0.7, 0.0);
        }
        phase = (phase + freq / SR_F).fract();
        let s = lp.process(osc_sample(opts.kind, phase));
        let g = gain_env(t, opts.attack, opts.decay, opts.level);
        buses.add_mono(start_idx + i, s * g, opts.pan, opts.rev_amt);
    }
}

struct SweepPadOpts {
    kind: OscType,
    hz: f32,
    level: f32,
    attack: f32,
    decay: f32,
    lp_start: f32,
    lp_peak: f32,
    lp_peak_at: f32,
    lp_end: f32,
    pan: f32,
    rev_amt: f32,
    detune_cents: f32,
}

fn add_sweep_pad(buses: &mut Buses, start_s: f32, opts: SweepPadOpts) {
    let start_idx = (start_s * SR_F) as usize;
    let total = ((opts.decay + 0.08) * SR_F) as usize;
    let freq = opts.hz * 2.0_f32.powf(opts.detune_cents / 1200.0);
    let mut lp = Biquad::new(BiquadKind::LowPass, opts.lp_start, 0.85, 0.0);
    let mut phase = 0.0_f32;

    for i in 0..total {
        let t = i as f32 / SR_F;
        if i % 8 == 0 {
            let lp_f = if t <= opts.lp_peak_at {
                exp_ramp(opts.lp_start, opts.lp_peak, t, opts.lp_peak_at)
            } else {
                exp_ramp(
                    opts.lp_peak,
                    opts.lp_end,
                    t - opts.lp_peak_at,
                    (opts.decay - opts.lp_peak_at).max(0.01),
                )
            };
            lp.set_params(BiquadKind::LowPass, lp_f, 0.85, 0.0);
        }
        phase = (phase + freq / SR_F).fract();
        let s = lp.process(osc_sample(opts.kind, phase));
        let g = gain_env(t, opts.attack, opts.decay, opts.level);
        buses.add_mono(start_idx + i, s * g, opts.pan, opts.rev_amt);
    }
}

/// In-place radix-2 Cooley-Tukey FFT.
fn fft(re: &mut [f32], im: &mut [f32], invert: bool) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2;
    while len <= n {
        let ang = TAU / (len as f32) * if invert { 1.0 } else { -1.0 };
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        for i in (0..n).step_by(len) {
            let (mut w_re, mut w_im) = (1.0_f32, 0.0_f32);
            for k in 0..(len / 2) {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + len / 2] * w_re - im[i + k + len / 2] * w_im;
                let v_im = re[i + k + len / 2] * w_im + im[i + k + len / 2] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + len / 2] = u_re - v_re;
                im[i + k + len / 2] = u_im - v_im;
                let next_w_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_w_re;
            }
        }
        len <<= 1;
    }

    if invert {
        let inv_n = 1.0 / n as f32;
        for i in 0..n {
            re[i] *= inv_n;
            im[i] *= inv_n;
        }
    }
}

fn convolve_fft(signal: &[f32], ir: &[f32]) -> Vec<f32> {
    let out_len = signal.len() + ir.len() - 1;
    let n = out_len.next_power_of_two();
    let mut s_re = vec![0.0_f32; n];
    let mut s_im = vec![0.0_f32; n];
    let mut h_re = vec![0.0_f32; n];
    let mut h_im = vec![0.0_f32; n];

    s_re[..signal.len()].copy_from_slice(signal);
    h_re[..ir.len()].copy_from_slice(ir);

    fft(&mut s_re, &mut s_im, false);
    fft(&mut h_re, &mut h_im, false);

    for i in 0..n {
        let a = s_re[i];
        let b = s_im[i];
        let c = h_re[i];
        let d = h_im[i];
        s_re[i] = a * c - b * d;
        s_im[i] = a * d + b * c;
    }

    fft(&mut s_re, &mut s_im, true);
    s_re.truncate(signal.len());
    s_re
}

fn apply_master_chain(dry_l: &mut [f32], dry_r: &mut [f32], rev_l: &[f32], rev_r: &[f32], bufs: &SharedBuffers) -> Vec<f32> {
    let len = dry_l.len();
    let pre_delay_samples = (0.016 * SR_F) as usize;

    // Pre-delay + FFT convolution
    let mut pd_l = vec![0.0_f32; len];
    let mut pd_r = vec![0.0_f32; len];
    if pre_delay_samples < len {
        pd_l[pre_delay_samples..].copy_from_slice(&rev_l[..len - pre_delay_samples]);
        pd_r[pre_delay_samples..].copy_from_slice(&rev_r[..len - pre_delay_samples]);
    }
    let mut wet_l = convolve_fft(&pd_l, &bufs.ir_l);
    let mut wet_r = convolve_fft(&pd_r, &bufs.ir_r);

    let mut rev_hp_l = Biquad::new(BiquadKind::HighPass, 110.0, 0.707, 0.0);
    let mut rev_hp_r = Biquad::new(BiquadKind::HighPass, 110.0, 0.707, 0.0);
    let mut rev_lp_l = Biquad::new(BiquadKind::LowPass, 1750.0, 0.707, 0.0);
    let mut rev_lp_r = Biquad::new(BiquadKind::LowPass, 1750.0, 0.707, 0.0);

    let mut low_shelf_l = Biquad::new(BiquadKind::LowShelf, 140.0, 0.707, 3.2);
    let mut low_shelf_r = Biquad::new(BiquadKind::LowShelf, 140.0, 0.707, 3.2);
    let mut silk_dip_l = Biquad::new(BiquadKind::Peaking, 3200.0, 1.0, -3.8);
    let mut silk_dip_r = Biquad::new(BiquadKind::Peaking, 3200.0, 1.0, -3.8);

    // Soft peak limiter (-3 dB threshold, ratio 6:1, attack 5ms, release 180ms)
    let thresh = 10.0_f32.powf(-3.0 / 20.0);
    let att_coeff = (-1.0 / (0.005 * SR_F)).exp();
    let rel_coeff = (-1.0 / (0.180 * SR_F)).exp();
    let mut env = 0.0_f32;

    let mut out = Vec::with_capacity(len * 2);
    for i in 0..len {
        let wl = rev_lp_l.process(rev_hp_l.process(wet_l[i])) * 0.54;
        let wr = rev_lp_r.process(rev_hp_r.process(wet_r[i])) * 0.54;
        wet_l[i] = wl;
        wet_r[i] = wr;

        let mut l = silk_dip_l.process(low_shelf_l.process(dry_l[i] + wl));
        let mut r = silk_dip_r.process(low_shelf_r.process(dry_r[i] + wr));

        let peak = l.abs().max(r.abs());
        if peak > env {
            env = att_coeff * env + (1.0 - att_coeff) * peak;
        } else {
            env = rel_coeff * env + (1.0 - rel_coeff) * peak;
        }

        let gain = if env > thresh {
            let over = env / thresh;
            let compressed = thresh * over.powf(1.0 / 6.0);
            compressed / env
        } else {
            1.0
        };

        l = (l * gain * 0.96).clamp(-1.0, 1.0);
        r = (r * gain * 0.96).clamp(-1.0, 1.0);
        out.push(l);
        out.push(r);
    }

    out
}

fn normalize_rms_target(samples: &mut [f32], target_rms_db: f32) {
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    let cur = (sum / samples.len().max(1) as f64).sqrt() as f32;
    if cur < 1e-6 {
        return;
    }
    let target = 10.0_f32.powf(target_rms_db / 20.0);
    let peak = samples.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
    let max_gain = 0.96 / peak.max(1e-6);
    let g = (target / cur).min(max_gain);
    for s in samples.iter_mut() {
        *s = (*s * g).clamp(-1.0, 1.0);
    }
}

/// Synthesizes a 48 kHz stereo interleaved `f32` clip for the given SFX kind
/// and move/focus variant (`0..3`), matching Profile A (PS5 / Deep Acoustic Glass)
/// and Cinematic `Play`.
pub fn synthesize_clip(kind: UiSfxKind, move_variant: usize) -> Vec<f32> {
    let bufs = SharedBuffers::generate();

    let total_sec = match kind {
        UiSfxKind::Move => 0.45,
        UiSfxKind::Focus => 0.44,
        UiSfxKind::Confirm => 0.72,
        UiSfxKind::Back => 0.62,
        UiSfxKind::Play => 1.65,
        UiSfxKind::ToggleOn | UiSfxKind::ToggleOff => 0.56,
        UiSfxKind::MenuOpen => 0.54,
    };
    let len = (total_sec * SR_F) as usize;
    let mut buses = Buses::new(len);

    match kind {
        UiSfxKind::Move => {
            const PITCH_MULTS: [f32; 3] = [0.975, 1.0, 1.028];
            const PANS: [f32; 3] = [-0.12, 0.0, 0.12];
            let idx = move_variant % PITCH_MULTS.len();
            let mult = PITCH_MULTS[idx];
            let pan = PANS[idx];

            add_velvet_tone(&mut buses, 0.0, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 108.0 * mult,
                end_hz: 60.0 * mult,
                level: 0.16,
                attack: 0.006,
                decay: 0.135,
                lp_start: 280.0,
                lp_end: 180.0,
                pan: pan * 0.5,
                rev_amt: 0.25,
            });
            add_velvet_tone(&mut buses, 0.002, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 293.66 * mult,
                end_hz: 298.0 * mult,
                level: 0.082,
                attack: 0.007,
                decay: 0.21,
                lp_start: 880.0,
                lp_end: 360.0,
                pan,
                rev_amt: 0.75,
            });
            add_velvet_tone(&mut buses, 0.006, VelvetOpts {
                kind: OscType::Triangle,
                start_hz: 440.0 * mult,
                end_hz: 444.0 * mult,
                level: 0.026,
                attack: 0.010,
                decay: 0.18,
                lp_start: 950.0,
                lp_end: 420.0,
                pan: -pan,
                rev_amt: 0.85,
            });
            add_air_whoosh(&mut buses, &bufs, 0.0, 420.0, 740.0, 1.5, 0.055, 0.018, 0.11, pan, 0.5);
        }
        UiSfxKind::Focus => {
            const PITCH_MULTS: [f32; 3] = [0.975, 1.0, 1.028];
            const PANS: [f32; 3] = [-0.12, 0.0, 0.12];
            let idx = move_variant % PITCH_MULTS.len();
            let mult = PITCH_MULTS[idx];
            let pan = PANS[idx];

            add_soft_impulse(
                &mut buses,
                &bufs,
                0.0,
                620.0 * mult,
                1.35,
                0.10,
                0.017,
                0.28,
                pan * 0.5,
            );
            add_velvet_tone(&mut buses, 0.0, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 106.0 * mult,
                end_hz: 56.0 * mult,
                level: 0.19,
                attack: 0.005,
                decay: 0.115,
                lp_start: 250.0,
                lp_end: 150.0,
                pan: pan * 0.4,
                rev_amt: 0.26,
            });
            add_velvet_tone(&mut buses, 0.002, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 246.94 * mult,
                end_hz: 250.0 * mult,
                level: 0.072,
                attack: 0.006,
                decay: 0.16,
                lp_start: 700.0,
                lp_end: 290.0,
                pan,
                rev_amt: 0.68,
            });
            add_air_whoosh(&mut buses, &bufs, 0.0, 340.0, 620.0, 1.4, 0.045, 0.014, 0.095, pan, 0.48);
        }
        UiSfxKind::ToggleOn => {
            add_soft_impulse(&mut buses, &bufs, 0.0, 740.0, 1.4, 0.13, 0.018, 0.32, 0.0);
            add_velvet_tone(&mut buses, 0.0, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 128.0,
                end_hz: 62.0,
                level: 0.24,
                attack: 0.005,
                decay: 0.145,
                lp_start: 290.0,
                lp_end: 155.0,
                pan: 0.0,
                rev_amt: 0.28,
            });
            add_velvet_tone(&mut buses, 0.002, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 220.0,
                end_hz: 222.0,
                level: 0.115,
                attack: 0.006,
                decay: 0.24,
                lp_start: 860.0,
                lp_end: 320.0,
                pan: -0.10,
                rev_amt: 0.78,
            });
            add_velvet_tone(&mut buses, 0.024, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 293.66,
                end_hz: 295.0,
                level: 0.105,
                attack: 0.009,
                decay: 0.30,
                lp_start: 1020.0,
                lp_end: 360.0,
                pan: 0.12,
                rev_amt: 0.85,
            });
            add_air_whoosh(&mut buses, &bufs, 0.0, 300.0, 740.0, 1.35, 0.068, 0.020, 0.15, 0.0, 0.60);
        }
        UiSfxKind::ToggleOff => {
            add_soft_impulse(&mut buses, &bufs, 0.0, 500.0, 1.25, 0.11, 0.016, 0.26, 0.0);
            add_velvet_tone(&mut buses, 0.0, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 106.0,
                end_hz: 54.0,
                level: 0.20,
                attack: 0.005,
                decay: 0.125,
                lp_start: 230.0,
                lp_end: 130.0,
                pan: 0.0,
                rev_amt: 0.26,
            });
            add_velvet_tone(&mut buses, 0.002, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 261.63,
                end_hz: 261.63,
                level: 0.080,
                attack: 0.006,
                decay: 0.19,
                lp_start: 720.0,
                lp_end: 260.0,
                pan: 0.10,
                rev_amt: 0.72,
            });
            add_velvet_tone(&mut buses, 0.026, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 196.0,
                end_hz: 196.0,
                level: 0.095,
                attack: 0.008,
                decay: 0.25,
                lp_start: 580.0,
                lp_end: 220.0,
                pan: -0.10,
                rev_amt: 0.80,
            });
            add_air_whoosh(&mut buses, &bufs, 0.0, 580.0, 240.0, 1.3, 0.065, 0.018, 0.16, 0.0, 0.58);
        }
        UiSfxKind::MenuOpen => {
            add_soft_impulse(&mut buses, &bufs, 0.0, 620.0, 1.3, 0.10, 0.017, 0.30, 0.0);
            add_velvet_tone(&mut buses, 0.0, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 104.0,
                end_hz: 58.0,
                level: 0.18,
                attack: 0.006,
                decay: 0.12,
                lp_start: 240.0,
                lp_end: 140.0,
                pan: 0.0,
                rev_amt: 0.30,
            });
            add_velvet_tone(&mut buses, 0.004, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 196.0,
                end_hz: 220.0,
                level: 0.085,
                attack: 0.008,
                decay: 0.24,
                lp_start: 780.0,
                lp_end: 320.0,
                pan: 0.0,
                rev_amt: 0.76,
            });
            add_air_whoosh(&mut buses, &bufs, 0.0, 260.0, 700.0, 1.3, 0.075, 0.020, 0.16, 0.0, 0.65);
        }
        UiSfxKind::Confirm => {
            add_velvet_tone(&mut buses, 0.0, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 136.0,
                end_hz: 66.0,
                level: 0.25,
                attack: 0.005,
                decay: 0.16,
                lp_start: 300.0,
                lp_end: 160.0,
                pan: 0.0,
                rev_amt: 0.28,
            });
            add_soft_impulse(&mut buses, &bufs, 0.0, 780.0, 1.4, 0.14, 0.020, 0.35, 0.0);
            add_velvet_tone(&mut buses, 0.002, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 293.66,
                end_hz: 295.0,
                level: 0.145,
                attack: 0.007,
                decay: 0.36,
                lp_start: 1200.0,
                lp_end: 420.0,
                pan: -0.14,
                rev_amt: 0.85,
            });
            add_velvet_tone(&mut buses, 0.024, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 440.00,
                end_hz: 441.5,
                level: 0.115,
                attack: 0.010,
                decay: 0.44,
                lp_start: 1450.0,
                lp_end: 480.0,
                pan: 0.16,
                rev_amt: 0.92,
            });
            add_velvet_tone(&mut buses, 0.030, VelvetOpts {
                kind: OscType::Triangle,
                start_hz: 587.33,
                end_hz: 587.33,
                level: 0.024,
                attack: 0.016,
                decay: 0.36,
                lp_start: 1300.0,
                lp_end: 460.0,
                pan: 0.0,
                rev_amt: 0.95,
            });
            add_air_whoosh(&mut buses, &bufs, 0.0, 360.0, 880.0, 1.35, 0.085, 0.026, 0.20, 0.0, 0.65);
        }
        UiSfxKind::Back => {
            add_velvet_tone(&mut buses, 0.0, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 112.0,
                end_hz: 62.0,
                level: 0.19,
                attack: 0.005,
                decay: 0.13,
                lp_start: 240.0,
                lp_end: 140.0,
                pan: 0.0,
                rev_amt: 0.25,
            });
            add_soft_impulse(&mut buses, &bufs, 0.0, 520.0, 1.2, 0.11, 0.018, 0.28, 0.0);
            add_velvet_tone(&mut buses, 0.002, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 329.63,
                end_hz: 329.63,
                level: 0.075,
                attack: 0.006,
                decay: 0.22,
                lp_start: 820.0,
                lp_end: 300.0,
                pan: 0.14,
                rev_amt: 0.78,
            });
            add_velvet_tone(&mut buses, 0.028, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 246.94,
                end_hz: 246.94,
                level: 0.105,
                attack: 0.009,
                decay: 0.32,
                lp_start: 660.0,
                lp_end: 240.0,
                pan: -0.14,
                rev_amt: 0.88,
            });
            add_air_whoosh(&mut buses, &bufs, 0.0, 680.0, 260.0, 1.3, 0.085, 0.020, 0.20, 0.0, 0.65);
        }
        UiSfxKind::Play => {
            add_soft_impulse(&mut buses, &bufs, 0.0, 1080.0, 1.8, 0.26, 0.024, 0.35, 0.0);
            add_velvet_tone(&mut buses, 0.0, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 118.0,
                end_hz: 46.0,
                level: 0.38,
                attack: 0.006,
                decay: 0.24,
                lp_start: 260.0,
                lp_end: 120.0,
                pan: 0.0,
                rev_amt: 0.20,
            });
            add_velvet_tone(&mut buses, 0.018, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 44.0,
                end_hz: 43.8,
                level: 0.24,
                attack: 0.060,
                decay: 1.28,
                lp_start: 150.0,
                lp_end: 95.0,
                pan: 0.0,
                rev_amt: 0.22,
            });
            add_velvet_tone(&mut buses, 0.020, VelvetOpts {
                kind: OscType::Sine,
                start_hz: 88.0,
                end_hz: 88.0,
                level: 0.14,
                attack: 0.075,
                decay: 1.22,
                lp_start: 240.0,
                lp_end: 130.0,
                pan: 0.0,
                rev_amt: 0.45,
            });
            add_sweep_pad(&mut buses, 0.012, SweepPadOpts {
                kind: OscType::Sine,
                hz: 146.83,
                level: 0.135,
                attack: 0.055,
                decay: 1.32,
                lp_start: 260.0,
                lp_peak: 980.0,
                lp_peak_at: 0.24,
                lp_end: 220.0,
                pan: -0.28,
                rev_amt: 0.88,
                detune_cents: -4.0,
            });
            add_sweep_pad(&mut buses, 0.016, SweepPadOpts {
                kind: OscType::Triangle,
                hz: 146.83,
                level: 0.068,
                attack: 0.085,
                decay: 1.26,
                lp_start: 240.0,
                lp_peak: 860.0,
                lp_peak_at: 0.26,
                lp_end: 190.0,
                pan: 0.28,
                rev_amt: 0.92,
                detune_cents: 4.5,
            });
            add_sweep_pad(&mut buses, 0.042, SweepPadOpts {
                kind: OscType::Sine,
                hz: 220.00,
                level: 0.115,
                attack: 0.070,
                decay: 1.38,
                lp_start: 320.0,
                lp_peak: 1280.0,
                lp_peak_at: 0.26,
                lp_end: 260.0,
                pan: 0.24,
                rev_amt: 0.92,
                detune_cents: 3.0,
            });
            add_sweep_pad(&mut buses, 0.048, SweepPadOpts {
                kind: OscType::Triangle,
                hz: 220.00,
                level: 0.046,
                attack: 0.095,
                decay: 1.30,
                lp_start: 300.0,
                lp_peak: 1100.0,
                lp_peak_at: 0.28,
                lp_end: 240.0,
                pan: -0.24,
                rev_amt: 0.95,
                detune_cents: -3.5,
            });
            add_sweep_pad(&mut buses, 0.072, SweepPadOpts {
                kind: OscType::Sine,
                hz: 293.66,
                level: 0.082,
                attack: 0.085,
                decay: 1.42,
                lp_start: 420.0,
                lp_peak: 1520.0,
                lp_peak_at: 0.28,
                lp_end: 310.0,
                pan: -0.34,
                rev_amt: 0.96,
                detune_cents: -3.0,
            });
            add_sweep_pad(&mut buses, 0.102, SweepPadOpts {
                kind: OscType::Sine,
                hz: 329.63,
                level: 0.056,
                attack: 0.110,
                decay: 1.45,
                lp_start: 460.0,
                lp_peak: 1620.0,
                lp_peak_at: 0.30,
                lp_end: 340.0,
                pan: 0.34,
                rev_amt: 0.98,
                detune_cents: 3.5,
            });
            add_sweep_pad(&mut buses, 0.130, SweepPadOpts {
                kind: OscType::Sine,
                hz: 440.00,
                level: 0.036,
                attack: 0.120,
                decay: 1.36,
                lp_start: 560.0,
                lp_peak: 1750.0,
                lp_peak_at: 0.32,
                lp_end: 420.0,
                pan: -0.22,
                rev_amt: 1.0,
                detune_cents: -2.0,
            });
            add_sweep_pad(&mut buses, 0.165, SweepPadOpts {
                kind: OscType::Sine,
                hz: 587.33,
                level: 0.020,
                attack: 0.140,
                decay: 1.28,
                lp_start: 620.0,
                lp_peak: 1800.0,
                lp_peak_at: 0.34,
                lp_end: 460.0,
                pan: 0.22,
                rev_amt: 1.0,
                detune_cents: 2.0,
            });
            add_air_whoosh(&mut buses, &bufs, 0.0, 160.0, 1120.0, 1.05, 0.16, 0.11, 0.56, 0.0, 0.88);
        }
    }

    let mut out = apply_master_chain(&mut buses.dry_l, &mut buses.dry_r, &buses.rev_l, &buses.rev_r, &bufs);
    let target_db = match kind {
        UiSfxKind::Focus => Some(-26.2),
        UiSfxKind::ToggleOn => Some(-20.5),
        UiSfxKind::ToggleOff => Some(-22.5),
        UiSfxKind::MenuOpen => Some(-23.5),
        UiSfxKind::Move | UiSfxKind::Confirm | UiSfxKind::Back | UiSfxKind::Play => None,
    };
    if let Some(db) = target_db {
        normalize_rms_target(&mut out, db);
    }
    out
}
