use super::*;

// Listen to one mode through the actual decimator, modal integration,
// interpolation and crossover. The early and diffuse branches are silent.
fn axial(source: f32, receiver: f32, pattern: Polar, offset: usize) -> (Mode, Vec<f32>) {
    let k = Kit::default();
    let mut g = Geometry::new(&k);
    g.instruments[SNARE].anchor.x = source;
    let mut mic = g.room[0];
    mic.position.x = receiver;
    mic.pattern = pattern;
    mic.axis = Point::x();
    let mut spectrum = k.space.spectrum();
    spectrum.modes.retain(|m| m.order == [1, 0, 0]);
    let mode = spectrum.modes[0];
    let mut ear = Observer::new(&spectrum.modes, mic);
    let mut chamber = Chamber::new(&g, &k, &spectrum);
    let mut mics = [0; N].map(|_| Mics::new());
    let mut bus = [(); PACKS].map(|_| Mix::default());
    bus[0].coords.push(Coordinate::default());
    bus[0].injection.push((SNARE, f32x4::ONE));
    let samples = (0..RATE as usize / 2 + offset)
        .map(|n| {
            let h = &mut mics[SNARE].history;
            h.quiet = n.saturating_sub(offset);
            h.air.emit(n % HISTORY, f32::from(n == offset), 0.);
            h.pos = (n + 1) % HISTORY;
            chamber.step(&mics, &mut bus);
            if chamber.phase == 1 {
                ear.observe(&bus[0].coords, 0);
            }
            ear.mix(&chamber, 0.)
        })
        .skip(offset)
        .collect::<Vec<_>>();
    let earliest = travel(g.bounds.size.norm()) as usize;
    assert!(samples[..earliest].iter().all(|&v| v == 0.));
    (mode, samples)
}

fn power(x: &[f32]) -> f32 {
    x.iter().map(|s| s * s).sum()
}

#[test]
fn source_and_omni_nodes_cancel_and_pressure_gradient_peaks_at_the_node() {
    let w = Room::default().width;
    let render = |a, b, p| axial(a * w, b * w, p, 0).1;
    let wall = power(&render(0., 0., Polar::Omni));
    assert!(wall > 1e-6);
    for x in [
        render(0.5, 0., Polar::Omni),
        render(0., 0.5, Polar::Omni),
        render(0., 0., Polar::Eight),
    ] {
        assert!(power(&x) < wall * 1e-10);
    }
    assert!(power(&render(0., 0.5, Polar::Eight)) > 0.5 * wall);
    let a = render(0.13, 0.69, Polar::Omni);
    let b = render(0.69, 0.13, Polar::Omni);
    assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-7));
}

#[test]
fn rendered_axial_frequency_and_decay_match_the_room_over_the_full_sample_grid() {
    let (mode, x) = axial(0., 0., Polar::Omni, 0);
    let crossings: Vec<_> = x
        .windows(2)
        .enumerate()
        .skip(3200)
        .filter_map(|(n, s)| (s[0] < 0. && s[1] >= 0.).then_some(n))
        .take(5)
        .collect();
    assert_eq!(crossings.len(), 5);
    let period = (crossings[4] - crossings[0]) as f32 / 4.;
    let peaks: Vec<_> = crossings
        .windows(2)
        .map(|p| x[p[0]..p[1]].iter().copied().fold(0f32, f32::max))
        .collect();
    let t60 = 3. * 3. * period / (RATE * (peaks[0] / peaks[3]).log10());
    assert!((RATE / period - 34.3).abs() < 0.1);
    assert!(
        (t60 / mode.seconds - 1.).abs() < 0.03,
        "T60 {t60} vs {}",
        mode.seconds
    );
    for lag in 1..STEP {
        let (_, shifted) = axial(0., 0., Polar::Omni, lag);
        let diff: f32 = shifted.iter().zip(&x).map(|(u, v)| (u - v).powi(2)).sum();
        assert!(
            diff / power(&x) < 1e-4,
            "offset {lag} samples, error {}",
            diff / power(&x)
        );
    }
}

#[test]
fn frequency_inspector_predicts_the_actual_late_field_with_a_directional_mic() {
    // Deliberately keep both signs of the pickup pattern and several
    // overlapping resonances. This is a steady-state sine measurement
    // through both sample rate changes, the oscillator and the crossover.
    let mut k = Kit::default();
    k.space.treatment.quality = acoustics::Quality::Live;
    k.placement.room_pattern = Polar::Hyper;
    k.placement.room_yaw = 36.;
    k.space.treatment.physical = false;
    k.space.rt60 = 0.38;
    let g = Geometry::new(&k);
    let mic = g.room[1];
    let bank = k.space.spectrum();
    let model = Resonances::new(&bank, &g, SNARE, mic, false);
    let mut bus = [(); PACKS].map(|_| Mix::default());
    bus[0].injection.push((SNARE, f32x4::ONE));
    bus[0]
        .coords
        .resize(bank.modes.len(), Coordinate::default());
    let mut ear = Observer::new(&bank.modes, mic);
    let mut chamber = Chamber::new(&g, &k, &bank);
    let mut mics = [0; N].map(|_| Mics::new());
    for hz in [34., 52., 80., 100., 172.] {
        let mut power = 0.;
        for n in 0..RATE as usize * 2 {
            let h = &mut mics[SNARE].history;
            h.quiet = 0;
            h.air.emit(h.pos, (TAU * hz / RATE * n as f32).sin(), 0.);
            h.pos = (h.pos + 1) % (HISTORY);
            chamber.step(&mics, &mut bus);
            if chamber.phase == 1 {
                ear.observe(&bus[0].coords, 0);
            }
            let output = ear.mix(&chamber, 0.);
            if n >= RATE as usize {
                power += output * output;
            }
        }
        let observed = (2. * power / RATE).sqrt();
        let predicted = model.magnitude(hz);
        let ratio = observed / predicted;
        assert!(
            (0.993..=1.007).contains(&ratio),
            "{hz} predicted {predicted} got {observed}"
        );
    }
}

// Independent impulse residue of the Neumann box, before the complementary
// crossover. Put both endpoints at a corner and centre the impulse on a
// decimation tick so the triangular kernel contributes exactly 1 / STEP.
#[test]
fn room_residues_follow_volume_and_mode_order_without_a_bank_size_gain() {
    for side in [4., 6.] {
        for quality in [acoustics::Quality::Live, acoustics::Quality::Detailed] {
            let mut k = Kit::default();
            k.space.width = side;
            k.space.depth = side;
            k.space.ceiling = side;
            k.space.treatment.quality = quality;
            let mut g = Geometry::new(&k);
            g.instruments[SNARE].anchor = Point::zeros();
            let spectrum = k.space.spectrum();
            let mut bank = Chamber::new(&g, &k, &spectrum);
            let mut mics = [(); N].map(|_| Mics::new());
            let mut bus = [(); PACKS].map(|_| Mix::default());
            bus[0].injection.push((SNARE, f32x4::ONE));
            bus[0]
                .coords
                .resize(spectrum.modes.len(), Coordinate::default());
            let tick = bank.lag.next_multiple_of(STEP);
            for n in 0..=tick + STEP * 9 {
                let h = &mut mics[SNARE].history;
                h.quiet = 0;
                h.air.emit(n, f32::from(n == tick - bank.lag), 0.);
                h.pos = n + 1;
                bank.step(&mics, &mut bus);
            }
            let time = (bank.lag + 10 * STEP) as f32 / RATE;
            let mut degenerate = 0;
            for (mode, q) in spectrum.modes.iter().zip(&bus[0].coords) {
                let n = mode.order.map(f32::from);
                let count = n.iter().filter(|&&x| x != 0.).count();
                let square = n.into_iter().map(|x| x * x).sum::<f32>();
                if square == 1. {
                    degenerate += 1;
                }
                let w = PI * SOUND_SPEED * square.sqrt() / side;
                let amplitude =
                    4. * PI * SOUND_SPEED.powi(2) * (1 << count) as f32 / (side.powi(3) * w * RATE);
                let expected = Complex::from_polar(
                    amplitude * 10f32.powf(-3. * time / mode.seconds),
                    w * time,
                );
                let actual = Complex::new(q.re.to_array()[0], q.im.to_array()[0])
                    * mode.pressure(Point::zeros());
                assert!(
                    (actual - expected).norm() < amplitude * 2e-5,
                    "{mode:?} {actual} {expected}"
                );
            }
            assert_eq!(degenerate, 3);
        }
    }
}
