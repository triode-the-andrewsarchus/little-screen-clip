//! Full-resolution track metrics. Gaps, waypoints and untimed lines must not
//! turn into spurious speed, climbing or descent measurements.
use super::{DateTime, Node, Point, Utc, children, clip};

/// Extrema and sample mean of readings present in the recording.
#[derive(Default)]
pub struct Readings {
    count: usize,
    total: f64,
    peak: Option<f64>,
}

impl Readings {
    pub(super) fn add(&mut self, v: f64) {
        if v.is_finite() && v >= 0. {
            self.total += v;
            self.count += 1;
            self.peak = Some(self.peak.map_or(v, |p| p.max(v)));
        }
    }

    pub fn mean(&self) -> Option<f64> {
        (self.count > 0).then(|| self.total / self.count as f64)
    }

    pub fn maximum(&self) -> Option<f64> {
        self.peak
    }
    pub fn sum(&self) -> Option<f64> {
        self.peak.map(|_| self.total)
    }
}

/// Recorded sample metrics, independent of whether a GPS fix was available.
#[derive(Default)]
pub struct Sensors {
    pub sports: Vec<String>,
    pub heart: Readings,
    pub cadence: Readings,
    pub power: Readings,
    pub speed: Readings,
    pub calories: Readings,
    pub moving_seconds: Readings,
}

impl Sensors {
    pub(super) fn sport(&mut self, sport: &str) {
        let name = clip(sport.trim(), 96);
        if !name.is_empty() && self.sports.len() < 16 && !self.sports.contains(&name) {
            self.sports.push(name);
        }
    }

    pub(super) fn tcx_lap(&mut self, lap: Node<'_, '_>) {
        for calories in children(lap, "Calories") {
            read_into(calories, &mut self.calories);
        }
        for point in children(lap, "Track").flat_map(|t| children(t, "Trackpoint")) {
            for item in point.children().filter(Node::is_element) {
                match item.tag_name().name() {
                    "HeartRateBpm" => {
                        for n in children(item, "Value") {
                            read_into(n, &mut self.heart);
                        }
                    }
                    "Cadence" => read_into(item, &mut self.cadence),
                    "Extensions" => self.extensions(item),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn gpx_track(&mut self, track: Node<'_, '_>) {
        if let Some(kind) = children(track, "type").next().and_then(|e| e.text()) {
            self.sport(kind);
        }
        for group in children(track, "trkseg")
            .flat_map(|s| children(s, "trkpt"))
            .flat_map(|p| children(p, "extensions"))
        {
            self.extensions(group);
        }
    }

    fn extensions(&mut self, node: Node<'_, '_>) {
        for n in node.descendants().filter(Node::is_element) {
            match n.tag_name().name() {
                "hr" => read_into(n, &mut self.heart),
                "cad" | "RunCadence" => read_into(n, &mut self.cadence),
                "power" | "Watts" => read_into(n, &mut self.power),
                "speed" | "Speed" => read_into(n, &mut self.speed),
                _ => {}
            }
        }
    }
}

fn read_into(node: Node<'_, '_>, readings: &mut Readings) {
    if let Some(v) = node.text().and_then(|v| v.trim().parse().ok()) {
        readings.add(v);
    }
}

/// Aggregates computed before simplification, with no joins across separate paths.
#[derive(Default)]
pub struct TrackStats {
    pub sensors: Sensors,
    /// Positive ascent and descent magnitudes, in meters.
    pub climb: Option<[f64; 2]>,
    timed_m: f64,
    duration_s: f64,
    moving_s: f64,
    top_mps: Option<f64>,
}

impl TrackStats {
    pub(super) fn observe(
        &mut self,
        a: &Point,
        b: &Point,
        dist: f64,
        times: [Option<DateTime<Utc>>; 2],
    ) {
        if let (Some(a), Some(b)) = (a.elevation, b.elevation) {
            let [up, down] = self.climb.get_or_insert([0.; 2]);
            *up += (b - a).max(0.);
            *down += (a - b).max(0.);
        }
        let [Some(a), Some(b)] = times else {
            return;
        };
        let Some(us) = (b - a).num_microseconds().filter(|v| *v > 0) else {
            return;
        };
        let seconds = us as f64 / 1e6;
        let speed = dist / seconds;
        self.timed_m += dist;
        self.duration_s += seconds;
        self.top_mps = Some(self.top_mps.map_or(speed, |p| p.max(speed)));
        if speed >= 0.5 {
            self.moving_s += seconds;
        }
    }

    /// Prefer device-reported moving time, otherwise count consecutive timed
    /// intervals at least 0.5 m/s to exclude standing GPS jitter.
    pub fn moving_seconds(&self) -> Option<f64> {
        self.sensors
            .moving_seconds
            .sum()
            .or_else(|| (self.duration_s > 0.).then_some(self.moving_s))
    }

    pub fn mean_mps(&self) -> Option<f64> {
        if self.duration_s > 0. {
            Some(self.timed_m / self.duration_s)
        } else {
            self.sensors.speed.mean()
        }
    }

    pub fn max_mps(&self) -> Option<f64> {
        self.sensors.speed.maximum().or(self.top_mps)
    }
}
