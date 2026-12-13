//! Separate dependencies for history, search, and exploration. Keep at most
//! one active job per stage and coalesce edits while it runs.
use crate::BackgroundJobs;
use difference_equation_calc::{
    ast::Equation,
    document::DocumentState,
    measure::{MeasurementSpec, MeasurementType, calculate_measurement},
    parser::parse_expression_str,
    query::{SearchResult, execute_search},
    sim::{SimulationResult, SimulationSetupError, run_simulation},
    sweep::*,
};
use little_clip_core::jobs::task::Task;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub struct Cache<K, V> {
    pending: Option<(K, Task<Result<V, String>>)>,
    ready: Option<(K, Result<V, String>)>,
}
impl<K, V> Default for Cache<K, V> {
    fn default() -> Self {
        Self {
            pending: None,
            ready: None,
        }
    }
}
impl<K: PartialEq + Clone + Send + 'static, V: Send + 'static> Cache<K, V> {
    pub fn cancel(&mut self) {
        self.pending = None;
    }
    pub fn updating(&self) -> Option<(&K, &V)> {
        self.pending.as_ref()?;
        let (key, result) = self.ready.as_ref()?;
        Some((key, result.as_ref().ok()?))
    }
    pub fn get(
        &mut self,
        ui: &mut egui::Ui,
        immediate: bool,
        key: K,
        run: fn(K, &AtomicBool) -> Result<V, String>,
    ) -> Option<&V> {
        if let Some((k, task)) = &self.pending
            && let Some(result) = task.poll()
        {
            if *k == key && !task.token.load(Ordering::Relaxed) {
                self.ready = Some((k.clone(), result.unwrap_or_else(|e| Err(e.to_string()))));
            }
            self.pending = None;
        }
        if let Some((k, task)) = &self.pending
            && *k != key
        {
            task.token.store(true, Ordering::Relaxed);
        }
        if immediate && self.ready.as_ref().is_none_or(|(k, _)| *k != key) {
            self.pending = None;
            self.ready = Some((key.clone(), run(key.clone(), &AtomicBool::new(false))));
        }
        if let Some((_, result)) = self.ready.as_ref().filter(|(k, _)| *k == key) {
            return match result {
                Ok(value) => Some(value),
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                    None
                }
            };
        }
        if self.pending.is_none() {
            self.pending = Some((
                key.clone(),
                Task::start_unbounded(BackgroundJobs::global(), move |cancel| run(key, cancel)),
            ));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(12));
        None
    }
}

pub struct History {
    pub eqs: Vec<Equation>,
    pub names: Vec<String>,
    pub sim: Arc<SimulationResult>,
    pub peaks: Vec<f64>,
    pub colors: Vec<usize>,
    pub family: Option<ParameterFamilyResult>,
}
#[derive(Clone, PartialEq)]
pub struct Model(pub DocumentState, pub bool);
impl Model {
    pub fn new(state: &DocumentState, family: bool) -> Self {
        let mut s = state.clone();
        s.selection = None;
        s.clamping_mode = difference_equation_calc::document::ClampingMode::None;
        s.search_query.clear();
        if !family {
            s.sweep_config = Default::default();
        }
        Self(s, family)
    }

    pub fn simulate(self, cancel: &AtomicBool) -> Result<History, String> {
        let Self(s, family) = self;
        let (eqs, errors) = s.get_parsed_equations();
        for (i, row) in s.equations.iter().enumerate() {
            if let Some(e) = errors.get(&row.id) {
                return Err(format!("Equation {} · {e}", i + 1));
            }
        }
        if eqs.is_empty() {
            return Err("Enter a recurrence such as x[n+1] = 0.9 * x[n]".into());
        }
        if let Some(eq) = eqs.iter().find(|eq| eq.target_offset != 1) {
            return Err(format!(
                "Use {}[n+1] on the left side of the equation.",
                eq.target_var
            ));
        }
        let params = s.get_parameters_map();
        let sim =
            run_simulation(&eqs, &s.initial_conditions, &params, s.sample_count).map_err(|e| {
                match e {
                    SimulationSetupError::Dependency(e) => e.to_string(),
                    SimulationSetupError::NoEquations => "Enter an equation".into(),
                }
            })?;
        let names: Vec<_> = eqs.iter().map(|e| e.target_var.clone()).collect();
        let peaks = names
            .iter()
            .map(|n| {
                sim.series[n]
                    .values
                    .iter()
                    .fold(0.0_f64, |a, v| a.max(v.abs()))
            })
            .collect();
        let c = &s.sweep_config;
        let family = family.then(|| {
            compute_parameter_family(
                cancel,
                &eqs,
                &s.initial_conditions,
                &params,
                &c.parameter_name,
                c.min_val,
                c.max_val,
                7,
                s.sample_count,
            )
        });
        Ok(History {
            eqs,
            names,
            sim: Arc::new(sim),
            peaks,
            colors: s
                .equations
                .iter()
                .filter(|r| !r.source.trim().is_empty())
                .map(|r| r.color_idx)
                .collect(),
            family,
        })
    }
}

#[derive(Default)]
pub struct Search {
    previous: Option<(Arc<SimulationResult>, String)>,
    pub result: SearchResult,
    pub error: Option<String>,
}
impl Search {
    pub fn refresh(&mut self, h: &History, s: &DocumentState) {
        let q = s.search_query.trim();
        if self
            .previous
            .as_ref()
            .is_some_and(|(sim, last)| Arc::ptr_eq(sim, &h.sim) && last == q)
        {
            return;
        }
        self.previous = Some((h.sim.clone(), q.into()));
        self.error = None;
        self.result = if q.is_empty() {
            SearchResult::empty(h.sim.sample_count)
        } else {
            match parse_expression_str(q) {
                Ok(expr) => execute_search(&expr, &h.sim, &s.get_parameters_map()),
                Err(e) => {
                    self.error = Some(e.to_string());
                    SearchResult::empty(h.sim.sample_count)
                }
            }
        }
    }
}

pub fn interval(s: &DocumentState) -> (usize, usize) {
    s.selection.unwrap_or((0, s.sample_count - 1))
}

pub type Table = Vec<Vec<Option<f64>>>;
pub fn measure(h: &History, s: &DocumentState) -> Table {
    let (lo, hi) = interval(s);
    MeasurementType::ALL
        .iter()
        .map(|&kind| {
            h.names
                .iter()
                .map(|name| {
                    calculate_measurement(&MeasurementSpec::new(name, kind), &h.sim, lo, hi).ok()
                })
                .collect()
        })
        .collect()
}

#[derive(Clone, PartialEq)]
pub struct Exploration {
    pub state: DocumentState,
    pub mode: SweepMode,
    pub variable: String,
    pub y: String,
}
pub enum Chart {
    Line(SweepResult),
    Orbit(AttractorSweepResult),
    Map(Sweep2DResult),
}
impl Exploration {
    pub fn run(self, cancel: &AtomicBool) -> Result<Chart, String> {
        let s = self.state;
        let c = &s.sweep_config;
        let (lo, hi) = interval(&s);
        let (eqs, _) = s.get_parsed_equations();
        let params = s.get_parameters_map();
        let init = &s.initial_conditions;
        if c.max_val <= c.min_val {
            return Err("Increase the upper sweep limit.".into());
        }
        match self.mode {
            SweepMode::Measurement => Ok(Chart::Line(execute_parameter_sweep(
                c,
                cancel,
                &eqs,
                init,
                &params,
                hi + 1,
                lo,
                hi,
            ))),
            SweepMode::AttractorBifurcation => Ok(Chart::Orbit(execute_attractor_sweep(
                &AttractorSweepConfig {
                    parameter_name: c.parameter_name.clone(),
                    variable_name: self.variable,
                    min_val: c.min_val,
                    max_val: c.max_val,
                    slices: 160,
                    total_steps: 300,
                    tail_steps: 70,
                },
                cancel,
                &eqs,
                init,
                &params,
            ))),
            SweepMode::Heatmap2D => {
                let y = s
                    .parameters
                    .iter()
                    .find(|p| p.name == self.y && p.name != c.parameter_name)
                    .ok_or("Select two different parameters for the map.")?;
                Ok(Chart::Map(execute_parameter_sweep_2d(
                    &Sweep2DConfig {
                        param_x_name: c.parameter_name.clone(),
                        x_min: c.min_val,
                        x_max: c.max_val,
                        param_y_name: self.y,
                        y_min: y.min,
                        y_max: y.max,
                        cols: 28,
                        rows: 16,
                        measurement: c.measurement.clone(),
                    },
                    cancel,
                    &eqs,
                    init,
                    &params,
                    hi + 1,
                    lo,
                    hi,
                )))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_and_search_only_change_the_analysis() {
        let mut s = DocumentState::default();
        let model = Model::new(&s, false);
        let h = model.clone().simulate(&AtomicBool::new(false)).unwrap();
        s.selection = Some((0, 0));
        s.search_query = "a[n] > 0".into();
        let mut search = Search::default();
        search.refresh(&h, &s);
        assert!(search.result.mask[0]);
        assert!(search.result.total_matches < h.sim.sample_count);
        assert_eq!(measure(&h, &s)[0][0], Some(1.0));
        assert!(model == Model::new(&s, false));
        s.parameters[0].value *= 2.;
        assert!(model != Model::new(&s, false));
    }
    #[test]
    fn invalid_recurrences_report_errors_without_partial_history() {
        let mut s = DocumentState::default();
        s.equations[1].source = "b[n+1] = (".into();
        assert!(
            Model::new(&s, false)
                .simulate(&AtomicBool::new(false))
                .err()
                .unwrap()
                .contains("Equation 2")
        );
        s.equations[1].source = "b[n+1] = clamp(b[n],1,0)".into();
        let h = Model::new(&s, false)
            .simulate(&AtomicBool::new(false))
            .unwrap();
        assert_eq!(h.sim.failure.as_ref().unwrap().step, 1);
        assert!(parse_expression_str(&"(".repeat(1024)).is_err());
    }
    #[test]
    fn sweep_respects_cancellation_and_range() {
        let key = Exploration {
            state: DocumentState::default(),
            mode: SweepMode::Measurement,
            variable: "a".into(),
            y: String::new(),
        };
        let Chart::Line(line) = key.clone().run(&AtomicBool::new(true)).unwrap() else {
            panic!()
        };
        assert!(line.points.is_empty());
        let Chart::Line(line) = key.run(&AtomicBool::new(false)).unwrap() else {
            panic!()
        };
        assert_eq!(line.points.len(), 120);
        assert_eq!(line.points[0].measurement_value, Some(1.));
    }
}
