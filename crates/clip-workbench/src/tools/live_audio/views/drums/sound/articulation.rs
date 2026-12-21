//! Resolve a playing gesture once. A recorded brush retains its own path
//! even when the active pad, tempo or strike angle changes during replay.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Contact {
    pub id: usize,
    pub action: Action,
    angle: f32,
    radius: f32,
    strength: f32,
    duplicate: bool,
}

impl Contact {
    pub(super) fn resolve(play: &Play, action: Action, offset: f32, duplicate: bool) -> Self {
        let id = match action {
            Action::Hit(i, ..) | Action::Region(i, ..) | Action::Choke(i) => i,
            Action::SecondPedal(..) => KICK,
            Action::Sweep { .. } => play.selected,
            Action::Foot(_) | Action::Pedal { .. } | Action::Shoulder(..) => HAT,
            _ => SNARE,
        };
        let mut angle = play.angle[id] + offset;
        let mut radius = play.radius[id];
        let mut strength = play.strength;
        match action {
            Action::Circle { phase } => {
                let (sin, cos) = phase.sin_cos();
                let (x, y) = (-0.34 + 0.23 * cos, 0.48 * sin);
                let speed = (0.23 * sin).hypot(0.48 * cos) * play.bpm / 40.;
                angle = y.atan2(x);
                radius = x.hypot(y);
                strength *= (0.19 + 0.055 * cos * cos) * speed.sqrt();
            }
            Action::BrushTap { .. } => angle = offset,
            Action::SecondPedal(..) => angle += std::f32::consts::PI,
            _ => {}
        }
        Self {
            id,
            action,
            angle,
            radius,
            strength,
            duplicate,
        }
    }

    pub(super) fn excite(self, voice: &mut Voice, mut p: Piece) {
        let a = self.angle;
        match self.action {
            Action::Sweep { speed } => voice.sweep(p, self.radius, a, self.strength, speed),
            Action::Circle { .. } => {
                p.stick = p.stick.max(BRUSH);
                voice.circle(p, self.radius, a, self.strength);
            }
            Action::BrushTap { radius, velocity } => {
                p.stick = p.stick.max(BRUSH);
                voice.hit(p, radius, velocity, a);
            }
            Action::Region(_, r, angle, v) => voice.hit(p, r, v, angle),
            Action::Hit(_, r, v) | Action::SecondPedal(r, v) => voice.hit(p, r, v, a),
            Action::Press(buzz, r, v) => voice.buzz(p, r, v, a, buzz),
            Action::Rim { side, velocity } => voice.rim(p, side, velocity, a),
            Action::Shoulder(r, v) => {
                if p.stick < 4 {
                    p.tip = SHOULDER;
                }
                voice.hit(p, r, v, a);
            }
            // A CC4 press can already have produced the foot impulse.
            Action::Foot(speed) if !self.duplicate => voice.foot(speed),
            Action::Choke(_) => voice.choke(),
            Action::Pedal { .. } | Action::Foot(_) => {}
        }
    }
}

impl Engine {
    pub(super) fn articulate(&mut self, action: Action, offset: f32, duplicate: bool) {
        self.perform(Contact::resolve(
            &self.state.play,
            action,
            offset,
            duplicate,
        ));
    }

    pub(super) fn perform(&mut self, strike: Contact) {
        let id = strike.id;
        if !self.state.kit.has(id) {
            return;
        }
        self.contacts.add(strike, &self.state);
        strike.excite(
            &mut self.voices[id],
            self.release[id].playing(self.state.kit.pieces[id]),
        );
        if !matches!(
            strike.action,
            Action::Circle { .. } | Action::Choke(_) | Action::Pedal { .. }
        ) {
            self.lights.fetch_or(1 << id, Relaxed);
        }
    }
}
