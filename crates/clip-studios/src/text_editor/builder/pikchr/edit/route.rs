//! Keep names at the ends of a path. A dragged bend changes only literal
//! waypoints, so subsequent moves still follow both referenced objects.
use super::*;

impl Item {
    fn endpoint(&self, key: Kw) -> Option<&str> {
        let i = if key == Kw::To {
            self.attrs
                .iter()
                .rposition(|t| matches!(t, Token::Kw(Kw::To, _)))?
        } else {
            self.keyword(&[key])?
        } + 1;
        let Token::Placename(t) = self.attrs.get(i)? else {
            return None;
        };
        Some(&t.text)
    }
    pub fn path(&self) -> Option<(&str, &str)> {
        Some((self.endpoint(Kw::From)?, self.endpoint(Kw::To)?))
    }

    pub fn via(&self, s: &str, pt: Vec2) -> Option<String> {
        self.path()?;
        let to = self.keyword(&[Kw::To])?;
        if self
            .keyword(&[Kw::Then, Kw::Left, Kw::Right, Kw::Up, Kw::Down])
            .is_some()
        {
            return None;
        }
        let at = span(&self.attrs[to]).start;
        Some(replace(s, at..at, &format!("to {} then ", coord(pt))))
    }
    pub fn straighten(&self, s: &str) -> Option<String> {
        let mut i = self.keyword(&[Kw::To])?;
        let mut edits = vec![];
        while let Some((_, end)) = self.point(s, i + 1) {
            if !matches!(
                self.attrs.get(end..end + 2),
                Some([Token::Kw(Kw::Then, _), Token::Kw(Kw::To, _)])
            ) {
                break;
            }
            let span = span(&self.attrs[i]).start..span(&self.attrs[end]).end;
            if ["/*", "//", "#"]
                .iter()
                .any(|x| s[span.clone()].contains(x))
            {
                return None;
            }
            edits.push((span, String::new()));
            i = end + 1;
        }
        (!edits.is_empty()).then(|| patches(s, edits))
    }
    pub fn waypoint(&self, s: &str, index: usize, next: Vec2) -> Option<String> {
        let mut edits = vec![];
        self.waypoints(s).get(index)?.changes(next, &mut edits);
        Some(patches(s, edits))
    }
    fn path_place(&self, s: &str, i: usize) -> Option<Range<usize>> {
        let token = self.attrs.get(i)?;
        if let Some((_, end)) = self.point(s, i) {
            return Some(span(token).start..span(&self.attrs[end - 1]).end);
        }
        let Token::Placename(name) = token else {
            return None;
        };
        let end = match &self.attrs[i + 1..] {
            [
                Token::DotE(_),
                Token::Kw(Kw::Edgept | Kw::Center | Kw::Start | Kw::End, _),
                ..,
            ] => i + 3,
            [Token::DotE(_), ..] => return None,
            _ => i + 1,
        };
        self.boundary(end)
            .then(|| name.start..span(&self.attrs[end - 1]).end)
    }

    pub fn reverse(&self, s: &str) -> Option<String> {
        if self
            .keyword(&[Kw::Left, Kw::Right, Kw::Up, Kw::Down, Kw::Go, Kw::Heading])
            .is_some()
        {
            return None;
        }
        let from = self.keyword(&[Kw::From])?;
        let mut legs = vec![self.path_place(s, from + 1)?];
        for (i, t) in self.attrs.iter().enumerate() {
            if matches!(t, Token::Kw(Kw::To, _)) {
                legs.push(self.path_place(s, i + 1)?);
            }
        }
        let edits = legs
            .iter()
            .zip(legs.iter().rev())
            .map(|(a, b)| (a.clone(), s[b.clone()].to_owned()))
            .collect();
        (legs.len() > 1).then(|| patches(s, edits))
    }
}

/// A line segment and a box intersect iff their x and y projections and
/// their projections onto the segment normal all overlap.
fn crosses(a: Pos2, b: Pos2, r: Rect) -> bool {
    if !Rect::from_two_pos(a, b).intersects(r) {
        return false;
    }
    let normal = (b - a).rot90();
    (r.center() - a).dot(normal).abs() <= normal.abs().dot(r.size()) * 0.5
}

impl Figure {
    pub fn route(&self, from: usize, to: usize) -> Option<Vec<Vec2>> {
        if from == to || self.items[from].line() || self.items[to].line() {
            return None;
        }
        if self.add.direct {
            return Some(vec![]);
        }
        let a = self.items[from].bounds?.center();
        let b = self.items[to].bounds?.center();
        let (obstacles, count) = self.tracks(from, to);
        let adjacent = self.flow && from.abs_diff(to) == 2;
        if count == 0 && !adjacent && !obstacles.iter().any(|&r| crosses(a, b, r)) {
            return Some(vec![]);
        }
        let sign = if from > to { -1. } else { 1. };
        Some(detour(a, b, &obstacles, sign, count))
    }

    fn tracks(&self, from: usize, to: usize) -> (Vec<Rect>, usize) {
        let (start, end) = (&self.names[from], &self.names[to]);
        let mut obstacles = Vec::new();
        let mut count = 0;
        for (i, item) in self.items.iter().enumerate() {
            if i == from || i == to {
                continue;
            }
            if let Some((p, q)) = item.path() {
                if (p == start && q == end) || (p == end && q == start) {
                    count += 1;
                }
            } else if !item.line()
                && let Some(bounds) = item.bounds
            {
                obstacles.push(bounds.expand(0.09));
            }
        }
        (obstacles, count)
    }

    pub fn connect(&self, s: &str, from: usize, to: usize) -> Option<String> {
        let mut way = String::new();
        for pt in self.route(from, to)? {
            way.push_str(&format!(" to {} then", coord(pt)));
        }
        let base = if self.flow {
            self.pin(s, None)?
        } else {
            patches(
                s,
                [from, to]
                    .iter()
                    .filter_map(|&i| self.items[i].name_change(&self.names[i]))
                    .collect(),
            )
        };
        let body = self
            .add
            .link(&self.names[from], &self.names[to], &way, " chop");
        Some(insert(&base, base.len(), &body))
    }
}

fn detour(a: Pos2, b: Pos2, obstacles: &[Rect], sign: f32, count: usize) -> Vec<Vec2> {
    // Route around either side, keeping the approach perpendicular to
    // the dominant direction. A second arrow gets a separate track.
    let d = b - a;
    let normal = if d.x.abs() >= d.y.abs() {
        Vec2::Y
    } else {
        Vec2::X
    };

    let mut best = (usize::MAX, vec![]);
    for j in 0..16 {
        let distance = 0.65 + 0.25 * ((j / 2) + count.min(4)) as f32;
        let target = (a.to_vec2() + d * 0.5).dot(normal)
            + distance * sign * if j % 2 == 0 { 1. } else { -1. };
        let leg = |pt: Pos2| pt + normal * (target - pt.to_vec2().dot(normal));
        let points = [a, leg(a), leg(b), b];
        let cost = obstacles
            .iter()
            .filter(|&&r| points.windows(2).any(|pair| crosses(pair[0], pair[1], r)))
            .count();
        if cost < best.0 {
            best = (cost, vec![points[1].to_vec2(), points[2].to_vec2()]);
        }
        if cost == 0 {
            break;
        }
    }

    best.1
}
