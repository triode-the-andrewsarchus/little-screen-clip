use difference_equation_calc::ast::ExprKind;
use difference_equation_calc::deps::{analyze_dependencies, DependencyError};
use difference_equation_calc::document::{Document, DocumentState, ParameterDoc};
use difference_equation_calc::eval::{eval_expr, SlicedContext};
use difference_equation_calc::measure::{calculate_measurement, MeasurementSpec, MeasurementType};
use difference_equation_calc::parser::{parse_equation_str, parse_expression_str};
use difference_equation_calc::query::execute_search;
use difference_equation_calc::sim::run_simulation;
use difference_equation_calc::sweep::{execute_parameter_sweep, SweepConfig};
use std::collections::HashMap;

// 1. Arithmetic precedence
#[test]
fn test_arithmetic_precedence() {
    let empty_history = HashMap::new();
    let params = HashMap::new();
    let ctx = SlicedContext {
        history: &empty_history,
        current_step: 0,
        parameters: &params,
    };

    // Multiplication before addition: 1 + 2 * 3 == 7
    let expr1 = parse_expression_str("1 + 2 * 3").unwrap();
    assert_eq!(eval_expr(&expr1, &ctx).unwrap(), 7.0);

    // Parentheses override: (1 + 2) * 3 == 9
    let expr2 = parse_expression_str("(1 + 2) * 3").unwrap();
    assert_eq!(eval_expr(&expr2, &ctx).unwrap(), 9.0);

    // Right-associative exponentiation: 2 ^ 3 ^ 2 == 2 ^ 9 == 512
    let expr3 = parse_expression_str("2 ^ 3 ^ 2").unwrap();
    assert_eq!(eval_expr(&expr3, &ctx).unwrap(), 512.0);

    // Multiple terms: 2 * 3 + 4 * 5 == 26
    let expr4 = parse_expression_str("2 * 3 + 4 * 5").unwrap();
    assert_eq!(eval_expr(&expr4, &ctx).unwrap(), 26.0);

    // Left associativity of subtraction: 10 - 4 - 2 == 4
    let expr5 = parse_expression_str("10 - 4 - 2").unwrap();
    assert_eq!(eval_expr(&expr5, &ctx).unwrap(), 4.0);

    // Relational and logical precedence: 1 < 2 and 3 + 1 == 4
    let expr6 = parse_expression_str("1 < 2 and 3 + 1 == 4").unwrap();
    assert_eq!(eval_expr(&expr6, &ctx).unwrap(), 1.0);
}

// 2. State reference parsing: a[n], a[n+1], foo[n-12]
#[test]
fn test_state_reference_parsing() {
    // a[n]
    let expr1 = parse_expression_str("a[n]").unwrap();
    match expr1.kind {
        ExprKind::StateRef { variable, offset } => {
            assert_eq!(variable, "a");
            assert_eq!(offset, 0);
        }
        _ => panic!("Expected StateRef"),
    }

    // a[n+1]
    let expr2 = parse_expression_str("a[n+1]").unwrap();
    match expr2.kind {
        ExprKind::StateRef { variable, offset } => {
            assert_eq!(variable, "a");
            assert_eq!(offset, 1);
        }
        _ => panic!("Expected StateRef"),
    }

    // foo[n-12]
    let expr3 = parse_expression_str("foo[n-12]").unwrap();
    match expr3.kind {
        ExprKind::StateRef { variable, offset } => {
            assert_eq!(variable, "foo");
            assert_eq!(offset, -12);
        }
        _ => panic!("Expected StateRef"),
    }

    // Equation parsing with state references
    let eq = parse_equation_str("a[n+1] = a[n] - 0.094 * b[n]").unwrap();
    assert_eq!(eq.target_var, "a");
    assert_eq!(eq.target_offset, 1);
}

// 3. The oscillator:
//    a[n+1] = a[n] - 0.094*b[n]
//    b[n+1] = b[n] + 0.094*a[n+1]
#[test]
fn test_victor_oscillator() {
    let eq1 = parse_equation_str("a[n+1] = a[n] - 0.094 * b[n]").unwrap();
    let eq2 = parse_equation_str("b[n+1] = b[n] + 0.094 * a[n+1]").unwrap();

    let mut inits = HashMap::new();
    inits.insert("a".to_string(), 1.0);
    inits.insert("b".to_string(), 0.0);

    let params = HashMap::new();
    let result = run_simulation(&[eq1, eq2], &inits, &params, 100).unwrap();

    assert!(result.failure.is_none());
    let a_vals = &result.series.get("a").unwrap().values;
    let b_vals = &result.series.get("b").unwrap().values;

    assert_eq!(a_vals.len(), 100);
    assert_eq!(b_vals.len(), 100);

    // Initial step
    assert_eq!(a_vals[0], 1.0);
    assert_eq!(b_vals[0], 0.0);

    // Step 1:
    // a[1] = a[0] - 0.094 * b[0] = 1.0 - 0.0 = 1.0
    // b[1] = b[0] + 0.094 * a[1] = 0.0 + 0.094 * 1.0 = 0.094
    assert_eq!(a_vals[1], 1.0);
    assert!((b_vals[1] - 0.094).abs() < 1e-9);

    // Step 2:
    // a[2] = 1.0 - 0.094 * 0.094 = 0.991164
    // b[2] = 0.094 + 0.094 * 0.991164 = 0.187169416
    assert!((a_vals[2] - 0.991164).abs() < 1e-6);

    // The symplectic Euler oscillator maintains bounded orbit
    for &v in a_vals {
        assert!(v.abs() < 1.5, "Oscillator exploded: {v}");
    }
    for &v in b_vals {
        assert!(v.abs() < 1.5, "Oscillator exploded: {v}");
    }
}

// 4. Same-step dependency ordering
#[test]
fn test_same_step_dependency_ordering() {
    // Put b first in array, but b[n+1] depends on a[n+1]!
    let eq_b = parse_equation_str("b[n+1] = b[n] + 0.094 * a[n+1]").unwrap();
    let eq_a = parse_equation_str("a[n+1] = a[n] - 0.094 * b[n]").unwrap();

    let info = analyze_dependencies(&[eq_b, eq_a]).unwrap();
    let pos_a = info.eval_order.iter().position(|x| x == "a").unwrap();
    let pos_b = info.eval_order.iter().position(|x| x == "b").unwrap();

    assert!(
        pos_a < pos_b,
        "a must be evaluated before b at timestep n+1"
    );
}

// 5. Same-step dependency cycle detection
#[test]
fn test_same_step_cycle_detection() {
    let eq1 = parse_equation_str("a[n+1] = b[n+1]").unwrap();
    let eq2 = parse_equation_str("b[n+1] = a[n+1]").unwrap();

    let err = analyze_dependencies(&[eq1, eq2]).unwrap_err();
    match err {
        DependencyError::Cycle(cycle) => {
            assert!(cycle.contains(&"a".to_string()));
            assert!(cycle.contains(&"b".to_string()));
        }
        _ => panic!("Expected cycle error, got {:?}", err),
    }
}

// 6. Delayed cycles being legal
#[test]
fn test_delayed_cycles_legal() {
    // Delayed cycle: a[n+1] depends on b[n], b[n+1] depends on a[n]
    let eq1 = parse_equation_str("a[n+1] = b[n]").unwrap();
    let eq2 = parse_equation_str("b[n+1] = a[n]").unwrap();

    let info = analyze_dependencies(&[eq1.clone(), eq2.clone()]).unwrap();
    assert_eq!(info.eval_order.len(), 2);

    let mut inits = HashMap::new();
    inits.insert("a".to_string(), 10.0);
    inits.insert("b".to_string(), 20.0);

    let res = run_simulation(&[eq1, eq2], &inits, &HashMap::new(), 4).unwrap();
    let a_vals = &res.series.get("a").unwrap().values;
    let b_vals = &res.series.get("b").unwrap().values;

    // Ping-ponging values
    assert_eq!(a_vals, &[10.0, 20.0, 10.0, 20.0]);
    assert_eq!(b_vals, &[20.0, 10.0, 20.0, 10.0]);
}

// 7. cond()
#[test]
fn test_cond_function() {
    let eq_a = parse_equation_str("a[n+1] = a[n] - 0.5").unwrap();
    let eq_c = parse_equation_str("c[n+1] = cond(a[n] > 0, 1, -1)").unwrap();

    let mut inits = HashMap::new();
    inits.insert("a".to_string(), 1.0);
    inits.insert("c".to_string(), 0.0);

    let res = run_simulation(&[eq_a, eq_c], &inits, &HashMap::new(), 5).unwrap();
    let a_vals = &res.series.get("a").unwrap().values;
    let c_vals = &res.series.get("c").unwrap().values;

    // a starts at 1.0, then 0.5, then 0.0, then -0.5, -1.0
    assert_eq!(a_vals[0], 1.0);
    assert_eq!(a_vals[1], 0.5);
    assert_eq!(a_vals[2], 0.0);
    assert_eq!(a_vals[3], -0.5);

    // c[n+1] = cond(a[n] > 0, 1, -1)
    // At n=0: a[0] = 1.0 > 0 -> c[1] = 1.0
    // At n=1: a[1] = 0.5 > 0 -> c[2] = 1.0
    // At n=2: a[2] = 0.0 <= 0 -> c[3] = -1.0
    // At n=3: a[3] = -0.5 <= 0 -> c[4] = -1.0
    assert_eq!(c_vals[1], 1.0);
    assert_eq!(c_vals[2], 1.0);
    assert_eq!(c_vals[3], -1.0);
    assert_eq!(c_vals[4], -1.0);
}

// 8. Search query: a[n+1] > a[n] produces expected mask
#[test]
fn test_behavioral_search() {
    let eq1 = parse_equation_str("a[n+1] = a[n] - 0.094 * b[n]").unwrap();
    let eq2 = parse_equation_str("b[n+1] = b[n] + 0.094 * a[n+1]").unwrap();

    let mut inits = HashMap::new();
    inits.insert("a".to_string(), 1.0);
    inits.insert("b".to_string(), 0.0);

    let res = run_simulation(&[eq1, eq2], &inits, &HashMap::new(), 20).unwrap();
    let a_vals = &res.series.get("a").unwrap().values;

    let query = parse_expression_str("a[n+1] > a[n]").unwrap();
    let search_res = execute_search(&query, &res, &HashMap::new());

    assert_eq!(search_res.mask.len(), 20);
    for n in 0..19 {
        let expected = a_vals[n + 1] > a_vals[n];
        assert_eq!(
            search_res.mask[n],
            expected,
            "Mismatch at step {n}: a[n]={val_n}, a[n+1]={val_next}",
            val_n = a_vals[n],
            val_next = a_vals[n + 1]
        );
    }
}

// 9. Selection measurements
#[test]
fn test_selection_measurements() {
    let eq1 = parse_equation_str("a[n+1] = a[n] + 2").unwrap();
    let mut inits = HashMap::new();
    inits.insert("a".to_string(), 0.0);

    let res = run_simulation(&[eq1], &inits, &HashMap::new(), 10).unwrap();
    // a values: [0, 2, 4, 6, 8, 10, 12, 14, 16, 18]

    // Select indices 1..=4: [2, 4, 6, 8]
    let mean_spec = MeasurementSpec::new("a", MeasurementType::Mean);
    assert_eq!(calculate_measurement(&mean_spec, &res, 1, 4).unwrap(), 5.0);

    let min_spec = MeasurementSpec::new("a", MeasurementType::Min);
    assert_eq!(calculate_measurement(&min_spec, &res, 1, 4).unwrap(), 2.0);

    let max_spec = MeasurementSpec::new("a", MeasurementType::Max);
    assert_eq!(calculate_measurement(&max_spec, &res, 1, 4).unwrap(), 8.0);

    let range_spec = MeasurementSpec::new("a", MeasurementType::Range);
    assert_eq!(calculate_measurement(&range_spec, &res, 1, 4).unwrap(), 6.0);

    let sum_spec = MeasurementSpec::new("a", MeasurementType::Sum);
    assert_eq!(calculate_measurement(&sum_spec, &res, 1, 4).unwrap(), 20.0);

    let delta_spec = MeasurementSpec::new("a", MeasurementType::Delta);
    assert_eq!(
        calculate_measurement(&delta_spec, &res, 1, 4).unwrap(),
        6.0 // 8 - 2
    );

    let duration_spec = MeasurementSpec::new("a", MeasurementType::Duration);
    assert_eq!(
        calculate_measurement(&duration_spec, &res, 1, 4).unwrap(),
        4.0 // 4 - 1 + 1
    );
}

// 10. Parameter sweep doesn't mutate the document's current parameter value
#[test]
fn test_parameter_sweep_does_not_mutate_document() {
    let mut doc_state = DocumentState::victor_oscillator_demo();
    doc_state.parameters = vec![ParameterDoc {
        name: "k".to_string(),
        value: 0.094,
        min: 0.01,
        max: 0.20,
        step: 0.001,
    }];

    let doc = Document::new(doc_state);
    let original_k = doc.state.parameters[0].value;
    assert_eq!(original_k, 0.094);

    let (eqs, _) = doc.state.get_parsed_equations();
    let params_map = doc.state.get_parameters_map();

    let sweep_config = SweepConfig {
        parameter_name: "k".to_string(),
        min_val: 0.05,
        max_val: 0.15,
        steps: 20,
        measurement: MeasurementSpec::new("a", MeasurementType::Mean),
    };

    let sweep_res = execute_parameter_sweep(
        &sweep_config,
        &std::sync::atomic::AtomicBool::new(false),
        &eqs,
        &doc.state.initial_conditions,
        &params_map,
        doc.state.sample_count,
        50,
        150,
    );

    assert_eq!(sweep_res.points.len(), 20);
    // CRITICAL: verify document state is untouched
    assert_eq!(
        doc.state.parameters[0].value, original_k,
        "Parameter sweep mutated the document parameter!"
    );
}

// 11. Presets test: all preset systems parse and simulate cleanly
#[test]
fn test_all_presets() {
    use difference_equation_calc::presets::ALL_PRESETS;

    for preset in ALL_PRESETS {
        let state = (preset.state_builder)();
        let (eqs, parse_errors) = state.get_parsed_equations();
        assert!(
            parse_errors.is_empty(),
            "Preset '{}' had parse errors: {:?}",
            preset.name,
            parse_errors
        );

        let dep_analysis = analyze_dependencies(&eqs);
        assert!(
            dep_analysis.is_ok(),
            "Preset '{}' had dependency cycle error: {:?}",
            preset.name,
            dep_analysis.err()
        );
        let _eval_order = dep_analysis.unwrap();

        let params_map = state.get_parameters_map();
        let sim = run_simulation(
            &eqs,
            &state.initial_conditions,
            &params_map,
            state.sample_count,
        )
        .expect("Simulation setup failed");

        assert!(
            sim.failure.is_none(),
            "Preset '{}' failed during simulation: {:?}",
            preset.name,
            sim.failure
        );
        assert_eq!(sim.sample_count, state.sample_count);
    }
}

// 12. Inline term evaluations at cursor step n
#[test]
fn test_inline_term_evaluations_at_step() {
    use difference_equation_calc::eval::collect_equation_term_evaluations;
    use difference_equation_calc::sim::SimResultContext;

    let doc = Document::default();
    let (eqs, _) = doc.state.get_parsed_equations();
    let params = doc.state.get_parameters_map();
    let sim = run_simulation(
        &eqs,
        &doc.state.initial_conditions,
        &params,
        doc.state.sample_count,
    )
    .unwrap();

    let ctx = SimResultContext {
        sim_result: &sim,
        current_step: 10,
        parameters: &params,
    };

    // First equation: a[n+1] = a[n] - k * b[n]
    let (rhs_val, terms) = collect_equation_term_evaluations(&eqs[0].rhs, &ctx);
    assert!(rhs_val.is_some());

    let a_term = terms.iter().find(|t| t.label == "a[n]");
    assert!(a_term.is_some(), "Expected a[n] term in evaluation trace");
    assert_eq!(a_term.unwrap().value, sim.get_value("a", 10).unwrap());

    let k_term = terms.iter().find(|t| t.label == "k");
    assert!(k_term.is_some(), "Expected k parameter in evaluation trace");
    assert_eq!(k_term.unwrap().value, 0.094);

    let b_term = terms.iter().find(|t| t.label == "b[n]");
    assert!(b_term.is_some(), "Expected b[n] term in evaluation trace");
    assert_eq!(b_term.unwrap().value, sim.get_value("b", 10).unwrap());

    let expected_rhs = a_term.unwrap().value - k_term.unwrap().value * b_term.unwrap().value;
    assert!((rhs_val.unwrap() - expected_rhs).abs() < 1e-9);
}

// 13. Attractor bifurcation sweep
#[test]
fn test_attractor_bifurcation_sweep() {
    use difference_equation_calc::presets::{get_preset_by_kind, PresetKind};
    use difference_equation_calc::sweep::{execute_attractor_sweep, AttractorSweepConfig};

    let preset = get_preset_by_kind(PresetKind::LogisticMap);
    let state = (preset.state_builder)();
    let (eqs, _) = state.get_parsed_equations();
    let params = state.get_parameters_map();

    let config = AttractorSweepConfig {
        parameter_name: "r".to_string(),
        variable_name: "x".to_string(),
        min_val: 2.8,
        max_val: 3.9,
        slices: 50,
        total_steps: 200,
        tail_steps: 50,
    };
    let sweep = execute_attractor_sweep(
        &config,
        &std::sync::atomic::AtomicBool::new(false),
        &eqs,
        &state.initial_conditions,
        &params,
    );

    assert_eq!(sweep.parameter_name, "r");
    assert_eq!(sweep.variable_name, "x");
    assert!(
        !sweep.points.is_empty(),
        "Attractor sweep generated no points"
    );
    assert!(
        sweep.state_min >= 0.0,
        "Logistic map values should stay non-negative"
    );
    assert!(
        sweep.state_max <= 1.0,
        "Logistic map values should stay <= 1.0"
    );
}

// 14. Biquad filter coefficient calculation & frequency response
#[test]
fn test_biquad_coefficients_and_frequency_response() {
    use difference_equation_calc::filter::{BiquadCoeffs, FilterType};
    use std::f64::consts::PI;

    // Test Lowpass
    let lp = BiquadCoeffs::from_filter_params(FilterType::Lowpass, 0.10, 2.0);
    let (dc_gain_db, _) = lp.eval_frequency_response(0.0001);
    let (nyquist_gain_db, _) = lp.eval_frequency_response(PI);
    assert!(
        (dc_gain_db - 0.0).abs() < 0.2,
        "Lowpass DC gain should be close to 0 dB, got {}",
        dc_gain_db
    );
    assert!(
        nyquist_gain_db < -20.0,
        "Lowpass gain at Nyquist should be strongly attenuated, got {}",
        nyquist_gain_db
    );

    // Test Highpass
    let hp = BiquadCoeffs::from_filter_params(FilterType::Highpass, 0.10, 2.0);
    let (hp_dc_db, _) = hp.eval_frequency_response(0.0001);
    let (hp_nyquist_db, _) = hp.eval_frequency_response(PI);
    assert!(
        hp_dc_db < -20.0,
        "Highpass DC gain should be strongly attenuated, got {}",
        hp_dc_db
    );
    assert!(
        (hp_nyquist_db - 0.0).abs() < 0.2,
        "Highpass Nyquist gain should be close to 0 dB, got {}",
        hp_nyquist_db
    );

    // Test Notch Filter: deep null at center frequency
    let fc = 0.15;
    let notch = BiquadCoeffs::from_filter_params(FilterType::Notch, fc, 8.0);
    let (notch_null_db, _) = notch.eval_frequency_response(2.0 * PI * fc);
    assert!(
        notch_null_db < -35.0,
        "Notch should have deep null at center frequency, got {} dB",
        notch_null_db
    );

    // Test Poles stability
    let (p1, p2) = lp.poles();
    assert!(
        p1.mag() < 1.0 && p2.mag() < 1.0,
        "Biquad poles must lie strictly inside the unit circle for stability"
    );
}

// 15. Chamberlin SVF Preset Simulation
#[test]
fn test_chamberlin_svf_preset_simulation() {
    use difference_equation_calc::presets::{get_preset_by_kind, PresetKind};
    use difference_equation_calc::sim::run_simulation;

    let preset = get_preset_by_kind(PresetKind::ChamberlinSvf);
    let state = (preset.state_builder)();
    let (eqs, errors) = state.get_parsed_equations();
    assert!(
        errors.is_empty(),
        "Chamberlin SVF equations failed to parse: {:?}",
        errors
    );

    let params = state.get_parameters_map();
    let sim = run_simulation(&eqs, &state.initial_conditions, &params, state.sample_count)
        .expect("Simulation of Chamberlin SVF failed");

    assert!(sim.failure.is_none());
    assert!(sim.series.contains_key("lp"));
    assert!(sim.series.contains_key("hp"));
    assert!(sim.series.contains_key("bp"));

    let lp_vals = &sim.series.get("lp").unwrap().values;
    assert_eq!(lp_vals.len(), state.sample_count);
    for v in lp_vals {
        assert!(v.is_finite(), "Simulation produced non-finite values");
    }
}

// 16. Resonant Biquad Preset Simulation
#[test]
fn test_resonant_biquad_preset_simulation() {
    use difference_equation_calc::presets::{get_preset_by_kind, PresetKind};
    use difference_equation_calc::sim::run_simulation;

    let preset = get_preset_by_kind(PresetKind::ResonantBiquad);
    let state = (preset.state_builder)();
    let (eqs, errors) = state.get_parsed_equations();
    assert!(errors.is_empty(), "Resonant biquad equations parse error");

    let params = state.get_parameters_map();
    let sim = run_simulation(&eqs, &state.initial_conditions, &params, state.sample_count)
        .expect("Simulation of Resonant Biquad failed");

    assert!(sim.failure.is_none());
    assert!(sim.series.contains_key("x"));
    assert!(sim.series.contains_key("y"));

    let y_vals = &sim.series.get("y").unwrap().values;
    assert_eq!(y_vals.len(), state.sample_count);
    for v in y_vals {
        assert!(v.is_finite());
    }
}

// 17. Notch Filter Preset Simulation
#[test]
fn test_notch_filter_preset_simulation() {
    use difference_equation_calc::presets::{get_preset_by_kind, PresetKind};
    use difference_equation_calc::sim::run_simulation;

    let preset = get_preset_by_kind(PresetKind::NotchFilter);
    let state = (preset.state_builder)();
    let (eqs, errors) = state.get_parsed_equations();
    assert!(errors.is_empty(), "Notch filter equations parse error");

    let params = state.get_parameters_map();
    let sim = run_simulation(&eqs, &state.initial_conditions, &params, state.sample_count)
        .expect("Simulation of Notch Filter failed");

    assert!(sim.failure.is_none());
    assert!(sim.series.contains_key("y"));
}

// 18. Higher pole count cascade filter frequency response & poles
#[test]
fn test_cascade_filter_higher_poles() {
    use difference_equation_calc::filter::{CascadeFilter, FilterType};
    use std::f64::consts::PI;

    for pole_count in [2, 4, 6, 8] {
        let cascade = CascadeFilter::new(FilterType::Lowpass, pole_count, 0.08, 0.707, false);
        assert_eq!(cascade.pole_count, pole_count);
        assert_eq!(cascade.stages.len(), pole_count / 2);

        let poles = cascade.all_poles();
        assert_eq!(poles.len(), pole_count / 2);
        assert!(
            cascade.max_pole_mag() < 1.0,
            "Stable cascade poles must lie inside unit circle"
        );

        // DC gain should be close to 0 dB
        let (dc_db, _) = cascade.eval_frequency_response(0.0001);
        assert!(
            (dc_db - 0.0).abs() < 0.5,
            "DC gain should be ~0 dB, got {}",
            dc_db
        );
    }

    // Compare roll-off slope at 2 octaves above cutoff (f = 0.32 vs fc = 0.08)
    let c2 = CascadeFilter::new(FilterType::Lowpass, 2, 0.08, 0.707, false);
    let c4 = CascadeFilter::new(FilterType::Lowpass, 4, 0.08, 0.707, false);
    let c8 = CascadeFilter::new(FilterType::Lowpass, 8, 0.08, 0.707, false);

    let (gain2, _) = c2.eval_frequency_response(2.0 * PI * 0.32);
    let (gain4, _) = c4.eval_frequency_response(2.0 * PI * 0.32);
    let (gain8, _) = c8.eval_frequency_response(2.0 * PI * 0.32);

    // 8-pole must attenuate significantly steeper than 4-pole, which attenuates steeper than 2-pole
    assert!(
        gain4 < gain2 - 15.0,
        "4-pole should attenuate at least 15 dB more than 2-pole at 4*fc: {} vs {}",
        gain4,
        gain2
    );
    assert!(
        gain8 < gain4 - 20.0,
        "8-pole should attenuate at least 20 dB more than 4-pole at 4*fc: {} vs {}",
        gain8,
        gain4
    );
}

// 19. Self-oscillation pole mapping and coefficient synthesis
#[test]
fn test_self_oscillation_mode() {
    use difference_equation_calc::filter::{pole_to_fc_q_ext, BiquadCoeffs, FilterType};

    // When allow_self_osc is false, max radius is strictly capped < 1.0
    let (_fc, q) = pole_to_fc_q_ext(0.8, 0.6, false); // mag = 1.0
    assert!(q <= 25.0);

    // When allow_self_osc is true, radius can reach into unstable region (r >= 1.0)
    let (fc_osc, q_osc) = pole_to_fc_q_ext(0.85, 0.65, true); // mag = 1.07
    assert!(
        q_osc > 25.0,
        "Expected Q in self-oscillation region (> 25.0), got {}",
        q_osc
    );
    assert!((fc_osc - 0.10).abs() < 0.05);

    // Biquad synthesis with allow_self_osc produces pole magnitude >= 1.0
    let coeffs = BiquadCoeffs::from_filter_params_ext(FilterType::Lowpass, 0.10, 40.0, true);
    let (p1, p2) = coeffs.poles();
    assert!(
        p1.mag() >= 1.0,
        "Self-oscillating biquad pole magnitude must be >= 1.0, got {}",
        p1.mag()
    );
    assert!(p2.mag() >= 1.0);
    assert!(
        coeffs.a2 >= 1.0,
        "Feedback coefficient a2 must be >= 1.0 for self-oscillation, got {}",
        coeffs.a2
    );
}

// 20. Cascade biquad document generation and simulation with soft saturation
#[test]
fn test_cascade_biquad_document_simulation() {
    use difference_equation_calc::filter::{create_cascade_biquad_doc, FilterType, StimulusType};
    use difference_equation_calc::sim::run_simulation;

    // 4-pole cascade with self-oscillation and soft saturation (tanh)
    let doc = create_cascade_biquad_doc(
        FilterType::Lowpass,
        4,
        0.05,
        40.0,
        StimulusType::Impulse,
        true,
        true,
    );

    let (eqs, errors) = doc.get_parsed_equations();
    assert!(
        errors.is_empty(),
        "4-pole cascade biquad equations parse error: {:?}",
        errors
    );

    let params = doc.get_parameters_map();
    let sim = run_simulation(&eqs, &doc.initial_conditions, &params, 100)
        .expect("Simulation of 4-pole cascade biquad failed");

    assert!(
        sim.failure.is_none(),
        "Cascade biquad simulation failure: {:?}",
        sim.failure
    );
    assert!(sim.series.contains_key("x"));
    assert!(sim.series.contains_key("y1"));
    assert!(sim.series.contains_key("y"));

    let y_vals = &sim.series.get("y").unwrap().values;
    assert_eq!(y_vals.len(), 100);
    for v in y_vals {
        assert!(v.is_finite());
        // Because of tanh saturation, values should stay comfortably bounded
        assert!(
            v.abs() <= 5.0,
            "Soft saturation should bound output, got {}",
            v
        );
    }
}

// 21. Cascade SVF document generation and simulation
#[test]
fn test_cascade_svf_document_simulation() {
    use difference_equation_calc::filter::{create_cascade_svf_doc, StimulusType};
    use difference_equation_calc::sim::run_simulation;

    // 4-pole SVF with self-oscillation and soft saturation
    let doc = create_cascade_svf_doc(4, 0.08, 35.0, StimulusType::Step, true, true);

    let (eqs, errors) = doc.get_parsed_equations();
    assert!(
        errors.is_empty(),
        "4-pole SVF equations parse error: {:?}",
        errors
    );

    let params = doc.get_parameters_map();
    let sim = run_simulation(&eqs, &doc.initial_conditions, &params, 100)
        .expect("Simulation of 4-pole SVF failed");

    assert!(
        sim.failure.is_none(),
        "Cascade SVF simulation failure: {:?}",
        sim.failure
    );
    assert!(sim.series.contains_key("lp1"));
    assert!(sim.series.contains_key("lp"));

    let lp_vals = &sim.series.get("lp").unwrap().values;
    assert_eq!(lp_vals.len(), 100);
    for v in lp_vals {
        assert!(v.is_finite());
    }
}

// 22. Phase portrait direction fields and nullclines (Feature 1)
#[test]
fn test_compute_phase_field() {
    use difference_equation_calc::document::{Document, DocumentState};
    use difference_equation_calc::sim::compute_phase_field;

    let doc = Document::new(DocumentState::victor_oscillator_demo());
    let (eqs, errors) = doc.state.get_parsed_equations();
    assert!(errors.is_empty());
    let params = doc.state.get_parameters_map();

    let field = compute_phase_field(
        &eqs,
        "a",
        "b",
        &doc.state.initial_conditions,
        &params,
        -1.0,
        1.0,
        -1.0,
        1.0,
        10,
        10,
    );

    assert_eq!(field.vectors.len(), 100);
    for pt in &field.vectors {
        assert!(pt.x >= -1.0 && pt.x <= 1.0);
        assert!(pt.y >= -1.0 && pt.y <= 1.0);
        assert!(pt.magnitude >= 0.0);
        assert!(pt.norm_dx.is_finite());
        assert!(pt.norm_dy.is_finite());
    }

    assert!(
        !field.x_nullclines.is_empty(),
        "Expected non-empty x-nullclines for Victor oscillator"
    );
    assert!(
        !field.y_nullclines.is_empty(),
        "Expected non-empty y-nullclines for Victor oscillator"
    );
}

// 23. Direct manipulation of Initial Conditions (Feature 4)
#[test]
fn test_direct_manipulation_initial_conditions() {
    use difference_equation_calc::document::{Document, DocumentState};
    use difference_equation_calc::sim::run_simulation;

    let mut doc = Document::new(DocumentState::victor_oscillator_demo());
    doc.state.set_initial_condition("a", 0.75);
    doc.state.set_initial_condition("b", -0.42);

    assert_eq!(doc.state.initial_conditions.get("a"), Some(&0.75));
    assert_eq!(doc.state.initial_conditions.get("b"), Some(&-0.42));

    let (eqs, _) = doc.state.get_parsed_equations();
    let params = doc.state.get_parameters_map();
    let sim = run_simulation(&eqs, &doc.state.initial_conditions, &params, 50).unwrap();

    let a_vals = &sim.series.get("a").unwrap().values;
    let b_vals = &sim.series.get("b").unwrap().values;
    assert_eq!(a_vals[0], 0.75);
    assert_eq!(b_vals[0], -0.42);
}

// 24. Parameter Family / Ensemble ribbon bundle (Feature 5)
#[test]
fn test_compute_parameter_family() {
    use difference_equation_calc::document::{Document, DocumentState};
    use difference_equation_calc::sweep::compute_parameter_family;

    let doc = Document::new(DocumentState::victor_oscillator_demo());
    let (eqs, _) = doc.state.get_parsed_equations();
    let params = doc.state.get_parameters_map();

    let family = compute_parameter_family(
        &std::sync::atomic::AtomicBool::new(false),
        &eqs,
        &doc.state.initial_conditions,
        &params,
        "k",
        0.05,
        0.25,
        6,
        80,
    );

    assert_eq!(family.param_name, "k");
    assert_eq!(family.members.len(), 6);
    for m in &family.members {
        assert!(m.param_value >= 0.05 && m.param_value <= 0.25);
        assert!(m.series.contains_key("a"));
        assert!(m.series.contains_key("b"));
        let a_trace = m.series.get("a").unwrap();
        assert_eq!(a_trace.len(), 80);
        for v in a_trace {
            assert!(v.is_finite());
        }
    }
}

// 25. Goal-Seeking / Inverse Parameter Manipulation (Feature 6)
#[test]
fn test_goal_seek_parameter() {
    use difference_equation_calc::document::{Document, DocumentState};
    use difference_equation_calc::sim::{goal_seek_parameter, run_simulation};

    let doc = Document::new(DocumentState::victor_oscillator_demo());
    let (eqs, _) = doc.state.get_parsed_equations();
    let params = doc.state.get_parameters_map();

    // Target: We want a[8] to be close to 0.40 by varying parameter k in [0.01, 0.4]
    let target_step = 8;
    let target_val = 0.40;

    let solved_k = goal_seek_parameter(
        &eqs,
        &doc.state.initial_conditions,
        &params,
        "k",
        0.01,
        0.4,
        "a",
        target_step,
        target_val,
        15,
    );

    assert!(solved_k.is_some(), "Goal seek failed to find k");
    let k_val = solved_k.unwrap();
    assert!((0.01..=0.4).contains(&k_val));

    let mut test_params = params.clone();
    test_params.insert("k".to_string(), k_val);
    let sim = run_simulation(&eqs, &doc.state.initial_conditions, &test_params, 20).unwrap();
    let actual_val = sim.get_value("a", target_step).unwrap();
    assert!(
        (actual_val - target_val).abs() < 0.05,
        "Goal seek error too large: expected {}, got {}",
        target_val,
        actual_val
    );
}

// 26. Clamping Mode & Parameter Hazard Zone Analysis
#[test]
fn test_clamping_mode_and_hazard_zones() {
    use difference_equation_calc::document::{ClampingMode, Document, DocumentState};
    use difference_equation_calc::sim::analyze_parameter_clamping_zones;

    let none_mode = ClampingMode::None;
    assert_eq!(none_mode.threshold(), None);
    assert!(!none_mode.is_enabled());
    assert_eq!(none_mode.clamp_val(2.5), 2.5);

    let unit_mode = ClampingMode::Unit;
    assert_eq!(unit_mode.threshold(), Some(1.0));
    assert!(unit_mode.is_enabled());
    assert_eq!(unit_mode.clamp_val(2.5), 1.0);
    assert_eq!(unit_mode.clamp_val(-2.5), -1.0);
    assert_eq!(unit_mode.clamp_val(0.4), 0.4);

    let custom_mode = ClampingMode::Custom(3.0);
    assert_eq!(custom_mode.threshold(), Some(3.0));
    assert!(custom_mode.is_enabled());
    assert_eq!(custom_mode.clamp_val(4.5), 3.0);
    assert_eq!(custom_mode.clamp_val(-5.0), -3.0);
    assert_eq!(custom_mode.clamp_val(2.1), 2.1);

    // Hazard zone analysis on Victor oscillator
    let doc = Document::new(DocumentState::victor_oscillator_demo());
    let (eqs, _) = doc.state.get_parsed_equations();
    let params = doc.state.get_parameters_map();

    // At threshold 0.5, the oscillator peak (initial condition is a=0.8) easily exceeds 0.5
    let zones = analyze_parameter_clamping_zones(
        &eqs,
        &doc.state.initial_conditions,
        &params,
        "k",
        0.01,
        0.3,
        0.5,
        16,
        40,
    );

    assert!(
        !zones.is_empty(),
        "Should detect clamping zones when threshold is 0.5"
    );
    for z in &zones {
        assert!(z.start_norm <= z.end_norm);
        assert!(z.max_peak >= 0.5);
    }

    // At huge threshold 100.0, no zones should be clamped
    let safe_zones = analyze_parameter_clamping_zones(
        &eqs,
        &doc.state.initial_conditions,
        &params,
        "k",
        0.01,
        0.3,
        100.0,
        16,
        40,
    );
    assert!(
        safe_zones.is_empty(),
        "No zones should exceed 100.0 threshold"
    );
}

#[test]
fn test_fir_filter_doc_simulation() {
    use difference_equation_calc::filter::{
        compute_fir_coeffs, create_fir_filter_doc, eval_fir_frequency_response, FilterType,
        FirWindow, NonLinearityKind, StimulusType,
    };
    use difference_equation_calc::sim::run_simulation;

    let taps = 31;
    let fc = 0.12;
    let coeffs = compute_fir_coeffs(FilterType::Lowpass, taps, fc, FirWindow::Hamming);
    assert_eq!(coeffs.len(), taps);

    // Symmetric FIR property: h[k] == h[M - 1 - k]
    for k in 0..taps / 2 {
        assert!(
            (coeffs[k] - coeffs[taps - 1 - k]).abs() < 1e-12,
            "FIR filter must have linear-phase symmetric coefficients"
        );
    }

    // DC gain should be approximately 1.0 (0 dB) for lowpass filter
    let (dc_db, _) = eval_fir_frequency_response(&coeffs, 0.0);
    assert!(
        (dc_db - 0.0).abs() < 0.5,
        "DC gain of lowpass FIR should be close to 0 dB, got {dc_db}"
    );

    // Stopband rejection at Nyquist (omega = PI) should be deep (> 40 dB)
    let (nyq_db, _) = eval_fir_frequency_response(&coeffs, std::f64::consts::PI);
    assert!(
        nyq_db < -35.0,
        "Stopband rejection at Nyquist should be deep, got {nyq_db} dB"
    );

    // Generate causal difference equation document for FIR
    let doc_state = create_fir_filter_doc(
        FilterType::Lowpass,
        taps,
        fc,
        FirWindow::Hamming,
        StimulusType::Impulse,
        NonLinearityKind::Clean,
        1.0,
    );

    let (eqs, _) = doc_state.get_parsed_equations();
    let params = doc_state.get_parameters_map();
    let sim = run_simulation(
        &eqs,
        &doc_state.initial_conditions,
        &params,
        doc_state.sample_count,
    )
    .expect("FIR simulation setup failed");

    assert!(
        sim.failure.is_none(),
        "FIR simulation failed: {:?}",
        sim.failure
    );

    // The impulse response of the causal filter should match coefficients h_k
    // Tap delay: impulse is at n=15 (x[16] = 1.0).
    // Tap 0 is x[n+1], so at step 16, y receives h_0 * x[16] = h_0.
    // At step 16 + k, y receives h_k.
    for (k, &coeff) in coeffs.iter().enumerate() {
        let step = 16 + k;
        let y_val = sim.get_value("y", step).expect("Expected value for y");
        assert!(
            (y_val - coeff).abs() < 1e-4,
            "Impulse response step {step} value {y_val} did not match coefficient h[{k}] = {}",
            coeff
        );
    }
}

#[test]
fn test_moog_ladder_simulation_and_resonance() {
    use difference_equation_calc::filter::{
        create_moog_ladder_doc, eval_moog_frequency_response, StimulusType,
    };
    use difference_equation_calc::sim::run_simulation;

    // Test Moog frequency response: resonance should produce a pronounced peak relative to non-resonant
    let mut clean_max = -120.0_f64;
    let mut res_max = -120.0_f64;
    for i in 1..80 {
        let omega = 2.0 * std::f64::consts::PI * (i as f64 / 80.0) * 0.25;
        let (c_db, _) = eval_moog_frequency_response(0.10, 0.0, omega);
        let (r_db, _) = eval_moog_frequency_response(0.10, 0.95, omega);
        if c_db > clean_max {
            clean_max = c_db;
        }
        if r_db > res_max {
            res_max = r_db;
        }
    }
    let (res_dc, _) = eval_moog_frequency_response(0.10, 0.95, 0.0);
    assert!(
        res_max > res_dc + 6.0,
        "Resonance should boost peak by > 6 dB above its DC passband, got DC {res_dc} dB vs peak {res_max} dB"
    );

    // Test Moog simulation with high resonance (self-oscillation)
    let doc_state = create_moog_ladder_doc(
        0.08,
        1.05, // r >= 1.0 -> self-oscillation
        1.0,
        StimulusType::Impulse,
    );

    let (eqs, _) = doc_state.get_parsed_equations();
    let params = doc_state.get_parameters_map();
    let sim = run_simulation(&eqs, &doc_state.initial_conditions, &params, 400)
        .expect("Moog simulation setup failed");

    assert!(
        sim.failure.is_none(),
        "Moog simulation failed: {:?}",
        sim.failure
    );

    // Ensure state stays bounded and non-exploding thanks to tanh saturation
    for step in 50..400 {
        let y4 = sim.get_value("y4", step).expect("Expected y4 value");
        assert!(y4.is_finite(), "y4 went non-finite at step {step}");
        assert!(y4.abs() <= 2.5, "y4 exploded beyond bound: {y4}");
    }

    // Check that self-oscillation is active (sustained non-zero amplitude long after impulse)
    let mut max_abs_tail = 0.0_f64;
    for step in 250..400 {
        let y4 = sim.get_value("y4", step).unwrap();
        if y4.abs() > max_abs_tail {
            max_abs_tail = y4.abs();
        }
    }
    assert!(
        max_abs_tail > 0.05,
        "Moog ladder should be self-oscillating in limit cycle at r=1.05, tail peak was {max_abs_tail}"
    );
}

#[test]
fn test_tb303_diode_ladder_simulation() {
    use difference_equation_calc::presets::{get_preset_by_kind, PresetKind};
    use difference_equation_calc::sim::run_simulation;

    let preset = get_preset_by_kind(PresetKind::Tb303DiodeLadder);
    let doc_state = (preset.state_builder)();

    let (eqs, _) = doc_state.get_parsed_equations();
    let params = doc_state.get_parameters_map();
    let sim = run_simulation(&eqs, &doc_state.initial_conditions, &params, 300)
        .expect("TB-303 simulation setup failed");

    assert!(
        sim.failure.is_none(),
        "TB-303 simulation failed: {:?}",
        sim.failure
    );

    let acid_vals = &sim.series.get("acid").expect("Expected acid trace").values;
    assert_eq!(acid_vals.len(), 300);

    for (step, &val) in acid_vals.iter().enumerate() {
        assert!(val.is_finite(), "TB-303 acid non-finite at step {step}");
        assert!(
            val.abs() <= 3.0,
            "TB-303 acid unbounded at step {step}: {val}"
        );
    }
}

#[test]
fn test_creative_nonlinear_options() {
    use difference_equation_calc::filter::{
        create_cascade_biquad_doc_ext, create_cascade_svf_doc_ext, create_fir_filter_doc,
        FilterType, FirWindow, NonLinearPlacement, NonLinearityKind, StimulusType,
    };
    use difference_equation_calc::sim::run_simulation;

    let test_nls = [
        NonLinearityKind::Tanh,
        NonLinearityKind::HardClip,
        NonLinearityKind::Wavefold,
        NonLinearityKind::SoftAlgebraic,
        NonLinearityKind::AsymmetricHarmonic,
        NonLinearityKind::Bitcrush,
    ];

    for nl in test_nls {
        // Test in Biquad feedback
        let biquad_doc = create_cascade_biquad_doc_ext(
            FilterType::Lowpass,
            2,
            0.15,
            12.0,
            StimulusType::Step,
            true,
            nl,
            1.8,
            NonLinearPlacement::FeedbackLoop,
        );
        let (eqs, _) = biquad_doc.get_parsed_equations();
        let params = biquad_doc.get_parameters_map();
        let sim = run_simulation(&eqs, &biquad_doc.initial_conditions, &params, 120)
            .expect("Biquad setup failed");
        assert!(
            sim.failure.is_none(),
            "Biquad with {nl:?} failed: {:?}",
            sim.failure
        );

        // Test in SVF between stages
        let svf_doc = create_cascade_svf_doc_ext(
            4,
            0.12,
            15.0,
            StimulusType::Step,
            true,
            nl,
            2.0,
            NonLinearPlacement::BetweenStages,
        );
        let (eqs, _) = svf_doc.get_parsed_equations();
        let params = svf_doc.get_parameters_map();
        let sim = run_simulation(&eqs, &svf_doc.initial_conditions, &params, 120)
            .expect("SVF setup failed");
        assert!(
            sim.failure.is_none(),
            "SVF with {nl:?} failed: {:?}",
            sim.failure
        );

        // Test in FIR output
        let fir_doc = create_fir_filter_doc(
            FilterType::Bandpass,
            15,
            0.20,
            FirWindow::Hann,
            StimulusType::Step,
            nl,
            2.5,
        );
        let (eqs, _) = fir_doc.get_parsed_equations();
        let params = fir_doc.get_parameters_map();
        let sim = run_simulation(&eqs, &fir_doc.initial_conditions, &params, 120)
            .expect("FIR setup failed");
        assert!(
            sim.failure.is_none(),
            "FIR with {nl:?} failed: {:?}",
            sim.failure
        );
    }
}

#[test]
fn test_extended_math_functions_and_constants() {
    use difference_equation_calc::parser::parse_equation_str;
    use difference_equation_calc::sim::run_simulation;

    let eqs = vec![
        parse_equation_str("a[n+1] = fract(a[n] + 0.25)").unwrap(),
        parse_equation_str("b[n+1] = lerp(0.0, 10.0, step(3.0, n)) + sign(a[n] - 0.5)").unwrap(),
        parse_equation_str(
            "c[n+1] = atan2(sin(tau * 0.1), cos(tau * 0.1)) + hypot(3.0, 4.0) + log10(100.0) + log2(8.0)",
        )
        .unwrap(),
        parse_equation_str("d[n+1] = asin(0.5) + acos(0.5)").unwrap(),
    ];

    let mut inits = HashMap::new();
    inits.insert("a".to_string(), 0.1);
    inits.insert("b".to_string(), 0.0);
    inits.insert("c".to_string(), 0.0);
    inits.insert("d".to_string(), 0.0);

    let params = HashMap::new();
    let sim = run_simulation(&eqs, &inits, &params, 20).expect("Simulation failed");
    assert!(sim.failure.is_none(), "Sim failed: {:?}", sim.failure);

    // Check fract wraps into [0, 1)
    for step in 0..20 {
        let a_val = sim.get_value("a", step).unwrap();
        assert!((0.0..1.0).contains(&a_val));
    }

    // Check c[1] = 2*pi*0.1 + 5.0 + 2.0 + 3.0 = 10.0 + 0.2*pi
    let c1 = sim.get_value("c", 1).unwrap();
    let expected_c1 = std::f64::consts::TAU * 0.1 + 5.0 + 2.0 + 3.0;
    assert!((c1 - expected_c1).abs() < 1e-9);

    // Check asin(0.5) + acos(0.5) == pi / 2
    let d1 = sim.get_value("d", 1).unwrap();
    assert!((d1 - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
}

#[test]
fn test_dynamical_measurements_and_fft_spectrum() {
    use difference_equation_calc::measure::{
        calculate_measurement, compute_spectrum, MeasurementSpec, MeasurementType,
    };
    use difference_equation_calc::parser::parse_equation_str;
    use difference_equation_calc::sim::run_simulation;

    // Pure sine wave at frequency f = 0.05 cycles/step (period = 20 steps)
    let eqs = vec![parse_equation_str("x[n+1] = sin(tau * 0.05 * (n + 1))").unwrap()];
    let mut inits = HashMap::new();
    inits.insert("x".to_string(), 0.0);
    let params = HashMap::new();

    let sim = run_simulation(&eqs, &inits, &params, 512).unwrap();
    assert!(sim.failure.is_none());

    let dom_freq = calculate_measurement(
        &MeasurementSpec::new("x", MeasurementType::DomFreq),
        &sim,
        0,
        511,
    )
    .unwrap();
    assert!(
        (dom_freq - 0.05).abs() < 0.002,
        "Expected DomFreq ~0.05, got {dom_freq}"
    );

    let std_dev = calculate_measurement(
        &MeasurementSpec::new("x", MeasurementType::StdDev),
        &sim,
        0,
        511,
    )
    .unwrap();
    assert!(
        (std_dev - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.02,
        "Expected sine StdDev ~0.7071, got {std_dev}"
    );

    let zc = calculate_measurement(
        &MeasurementSpec::new("x", MeasurementType::ZeroCrossings),
        &sim,
        0,
        200,
    )
    .unwrap();
    assert!(
        zc >= 19.0 && zc <= 21.0,
        "Expected ~20 zero crossings, got {zc}"
    );

    // FFT Spectrum peak frequency check
    let xs = &sim.series.get("x").unwrap().values;
    let spec = compute_spectrum(xs);
    assert!(
        (spec.peak_freq - 0.05).abs() < 0.002,
        "Expected FFT peak at 0.05, got {}",
        spec.peak_freq
    );
    assert!(
        (spec.peak_mag - 1.0).abs() < 0.05,
        "Expected FFT peak magnitude ~1.0, got {}",
        spec.peak_mag
    );
}

#[test]
fn test_2d_parameter_sweep_and_return_map_and_csv() {
    use difference_equation_calc::document::{Document, DocumentState};
    use difference_equation_calc::measure::{MeasurementSpec, MeasurementType};
    use difference_equation_calc::presets::{get_preset_by_kind, PresetKind};
    use difference_equation_calc::sim::{compute_return_map_curve, run_simulation};
    use difference_equation_calc::sweep::{execute_parameter_sweep_2d, Sweep2DConfig};

    let preset = get_preset_by_kind(PresetKind::VanDerPol);
    let doc = Document::new((preset.state_builder)());
    let orig_params = doc.state.get_parameters_map();
    let (eqs, _) = doc.state.get_parsed_equations();

    let cfg = Sweep2DConfig {
        param_x_name: "mu".to_string(),
        x_min: 0.2,
        x_max: 2.0,
        param_y_name: "dt".to_string(),
        y_min: 0.02,
        y_max: 0.08,
        cols: 6,
        rows: 5,
        measurement: MeasurementSpec::new("x", MeasurementType::Rms),
    };

    let res_2d = execute_parameter_sweep_2d(
        &cfg,
        &std::sync::atomic::AtomicBool::new(false),
        &eqs,
        &doc.state.initial_conditions,
        &orig_params,
        200,
        50,
        199,
    );

    assert_eq!(res_2d.grid.len(), 5);
    assert_eq!(res_2d.grid[0].len(), 6);
    assert!(res_2d.max_measure >= res_2d.min_measure);
    // Verify non-mutation of document parameters
    assert_eq!(doc.state.get_parameters_map(), orig_params);

    // Test 1D return map curve on Logistic map
    let log_doc = (get_preset_by_kind(PresetKind::LogisticMap).state_builder)();
    let (log_eqs, _) = log_doc.get_parsed_equations();
    let log_params = log_doc.get_parameters_map();
    let curve = compute_return_map_curve(
        &log_eqs,
        "x",
        &log_doc.initial_conditions,
        &log_params,
        0.0,
        1.0,
        21,
    );
    assert_eq!(curve.len(), 21);
    // At x = 0.5, x[n+1] = r * 0.5 * 0.5 = 0.25 * r
    let mid = curve[10];
    let r_val = log_params["r"];
    assert!((mid.0 - 0.5).abs() < 1e-9);
    assert!((mid.1 - 0.25 * r_val).abs() < 1e-9);

    // Test CSV export
    let osc = DocumentState::victor_oscillator_demo();
    let (osc_eqs, _) = osc.get_parsed_equations();
    let sim = run_simulation(
        &osc_eqs,
        &osc.initial_conditions,
        &osc.get_parameters_map(),
        10,
    )
    .unwrap();
    let csv = sim.to_csv(&["a".to_string(), "b".to_string()]);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "n,a,b");
    assert_eq!(lines.len(), 11);
}

#[test]
fn filter_curves_match_fourier_transform_of_generated_impulses() {
    use difference_equation_calc::filter::*;
    let verify = |mut doc: DocumentState, output: &str, expected: &dyn Fn(f64) -> (f64, f64)| {
        // A low input level tests the ladder at its linearization point.
        doc.equations[0].source = "x[n+1] = cond(n == 0, 0.00001, 0.0)".into();
        let (eqs, errors) = doc.get_parsed_equations();
        assert!(errors.is_empty(), "{errors:?}");
        let sim = run_simulation(
            &eqs,
            &doc.initial_conditions,
            &doc.get_parameters_map(),
            1024,
        )
        .unwrap();
        assert!(sim.failure.is_none());
        for w in [0., 0.18, 0.48, 0.8, 1.5] {
            let mut h = Complex::ZERO;
            for (i, &v) in sim.series[output].values[1..].iter().enumerate() {
                h = h + Complex::from_polar(v / 0.00001, -w * i as f64);
            }
            let (db, phase) = expected(w);
            if db <= -120. {
                assert!(h.mag() <= 1.00001e-6, "below the display floor");
                continue;
            }
            let target = Complex::from_polar(10f64.powf(db / 20.), phase);
            assert!(
                (h - target).mag() < 1e-7,
                "{output} w={w} measured {h:?} vs {target:?}"
            );
        }
    };
    let impulse = StimulusType::Impulse;
    for n in [2, 4] {
        let svf = CascadeFilter::svf(n, 0.08, 2., false);
        verify(
            create_cascade_svf_doc_ext(
                n,
                0.08,
                2.,
                impulse,
                false,
                NonLinearityKind::Clean,
                1.,
                NonLinearPlacement::Output,
            ),
            "lp",
            &|w| svf.eval_frequency_response(w),
        );
    }
    for kind in FilterType::ALL {
        let biquad = CascadeFilter::new(kind, 4, 0.08, 2., false);
        verify(
            create_cascade_biquad_doc_ext(
                kind,
                4,
                0.08,
                2.,
                impulse,
                false,
                NonLinearityKind::Clean,
                1.,
                NonLinearPlacement::Output,
            ),
            "y",
            &|w| biquad.eval_frequency_response(w),
        );
    }
    for drive in [0.5, 1.5] {
        verify(
            create_moog_ladder_doc(0.08, 0.06, drive, impulse),
            "y4",
            &|w| ladder_response(0.08, 0.06, drive, w),
        );
    }
}

#[test]
fn distortion_drive_scales_the_entire_sum_and_remains_editable() {
    use difference_equation_calc::filter::*;
    let doc = create_fir_filter_doc(
        FilterType::Lowpass,
        15,
        0.1,
        FirWindow::Hamming,
        StimulusType::Step,
        NonLinearityKind::Tanh,
        1.,
    );
    let (eqs, errors) = doc.get_parsed_equations();
    assert!(errors.is_empty());
    let mut params = doc.get_parameters_map();
    for drive in [0.4, 2.0] {
        params.insert("drive".to_string(), drive);
        let sim = run_simulation(&eqs, &doc.initial_conditions, &params, 64).unwrap();
        assert!((sim.get_value("y", 63).unwrap() - drive.tanh()).abs() < 1e-10);
    }
}

#[test]
fn spectrum_uses_one_window_and_counts_nyquist_once() {
    use difference_equation_calc::measure::compute_spectrum;
    let mut samples = vec![100.; 2048];
    samples.extend((0..2048).map(|i| if i % 2 == 0 { 3. } else { -1. }));
    let spec = compute_spectrum(&samples);
    assert_eq!(spec.dc_offset, 1.);
    assert!((spec.bins.last().unwrap().magnitude - 2.).abs() < 1e-10);
    assert_eq!(spec.peak_freq, 0.5);
    assert!((spec.peak_mag - 2.).abs() < 1e-10);
    assert!(compute_spectrum(&[0., 1., f64::NAN, 2., 3.])
        .bins
        .is_empty());
}

#[test]
fn pole_drag_round_trips_biquad_design() {
    use difference_equation_calc::filter::*;
    for (fc, q) in [(0.03, 1.), (0.25, 2.), (0.41, 5.)] {
        let p = BiquadCoeffs::from_filter_params(FilterType::Lowpass, fc, q)
            .poles()
            .0;
        let (frequency, resonance) = pole_to_fc_q(p.re, p.im);
        assert!((frequency - fc).abs() < 1e-10 && (resonance - q).abs() < 1e-10);
    }
}

#[test]
fn sweep_readout_does_not_interpolate_through_missing_results() {
    use difference_equation_calc::sweep::{SweepPoint, SweepResult};
    let points = [Some(1.), Some(4.), None, Some(10.)]
        .into_iter()
        .enumerate()
        .map(|(i, measurement_value)| SweepPoint {
            param_value: i as f64,
            measurement_value,
        })
        .collect();
    let line = SweepResult {
        points,
        config: Default::default(),
        min_measure: 1.,
        max_measure: 10.,
    };
    assert_eq!(line.interpolate(0.5), Some(2.5));
    assert_eq!(line.interpolate(1.5), None);
    assert_eq!(line.interpolate(2.5), None);
    assert_eq!(line.interpolate(3.), Some(10.));
    assert_eq!(line.interpolate(-0.1), None);
}
