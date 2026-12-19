use super::super::super::{Kind::*, Part, Project};
use Param::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Param {
    Axial,
    Decenter,
    Tilt,
    Opening,
    Focal,
    Thickness,
    Radius,
    Index,
    Face(usize),
    Conic(usize),
    Axis,
    AxisSlope,
    Delay,
    DelaySlope,
    PlateThickness,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Variable {
    pub part: usize,
    pub param: Param,
    pub extent: f64,
    pub enabled: bool,
}
impl Variable {
    pub fn label(self) -> String {
        format!("{}  {}", self.part + 1, self.name())
    }
    pub fn name(self) -> String {
        match self.param {
            Face(i) => format!("R{} · mm", i + 1),
            Conic(i) => format!("K{}", i + 1),
            Axial => "X · mm".into(),
            Decenter => "Y · mm".into(),
            Tilt => "Tilt · °".into(),
            Opening => "Aperture · mm".into(),
            Focal => "Focal · mm".into(),
            Thickness => "Thickness · mm".into(),
            Radius => "Radius · mm".into(),
            Index => "Δn".into(),
            Axis => "Axis · °".into(),
            AxisSlope => "Axis at edge ± · °".into(),
            Delay => "Delay · nm".into(),
            DelaySlope => "Delay at edge ± · nm".into(),
            PlateThickness => "Wave plate · µm".into(),
        }
    }
    fn entry(self, p: &mut Part) -> &mut f64 {
        match self.param {
            Axial => &mut p.pos.x,
            Decenter => &mut p.pos.y,
            Tilt => &mut p.angle,
            Opening => &mut p.half,
            Focal => &mut p.focal,
            Thickness => &mut p.thick,
            Radius => &mut p.radius,
            Index => &mut p.index_offset,
            Axis => &mut p.light.axis,
            AxisSlope | DelaySlope => &mut p.light.gradient,
            Delay => &mut p.light.delay,
            PlateThickness => &mut p.light.thickness_um,
            Face(i) => &mut p.lens.as_mut().unwrap().faces[i].radius,
            Conic(i) => &mut p.lens.as_mut().unwrap().faces[i].conic,
        }
    }
    pub fn value(self, p: &Project) -> f64 {
        let mut part = p.scene[self.part].clone();
        *self.entry(&mut part)
    }
    pub fn set(self, p: &mut Project, value: f64) -> bool {
        let part = &mut p.scene[self.part];
        *self.entry(part) = value;
        match self.param {
            Axial | Decenter => value.abs() <= 10000.,
            Tilt => value.abs() < 89.,
            Axis => value.abs() <= 180.,
            AxisSlope | DelaySlope => value.abs() <= 4000.,
            Delay => (0.0..=10000.).contains(&value),
            PlateThickness => value > 0. && value <= 5000.,
            Opening => (1.0..=500.).contains(&value),
            Focal => (5.0..=2000.).contains(&value),
            Thickness => (1.0..=200.).contains(&value),
            Radius => (5.0..=5000.).contains(&value),
            Index => (part.min_index_offset()..=0.1).contains(&value) && part.ior(780.) >= 1.,
            Face(_) => value.abs() <= 50000.,
            Conic(_) => value.abs() <= 100.,
        }
    }
    pub fn list(p: &Project, tolerance: bool) -> Vec<Self> {
        let mut vars = vec![];
        for (part, element) in p
            .scene
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.muted && !matches!(p.kind, Source | Probe))
        {
            let mut add = |param, range, tol| {
                vars.push(Self {
                    part,
                    param,
                    extent: if tolerance { tol } else { range },
                    enabled: if tolerance {
                        matches!(
                            param,
                            Axial
                                | Thickness
                                | Tilt
                                | Decenter
                                | Radius
                                | Face(_)
                                | Index
                                | Focal
                                | Axis
                                | Delay
                                | PlateThickness
                        )
                    } else {
                        param == Axial && element.kind == Plate
                    },
                })
            };
            add(Axial, 25., 0.1);
            add(Decenter, 3., 0.05);
            add(Tilt, 8., 0.1);
            match element.kind {
                Rotator | Polarizer => {
                    add(Axis, 45., 0.1);
                    add(AxisSlope, 45., 0.1);
                }
                Retarder => {
                    add(Axis, 45., 0.1);
                    if element.light.stress.is_none() {
                        if element.light.thickness_um > 0. {
                            add(
                                PlateThickness,
                                element.light.thickness_um * 0.2,
                                element.light.thickness_um * 0.001,
                            );
                        } else {
                            add(Delay, 275., 1.);
                        }
                        add(DelaySlope, 550., 1.);
                    }
                }
                Thin => add(Focal, 20., 0.3),
                Stop => add(Opening, 5., 0.1),
                Thick | Slab => {
                    add(Thickness, 5., 0.05);
                    add(Index, 0.02, 0.0005);
                    if let Some(lens) = element.lens {
                        for (i, face) in lens.faces.iter().enumerate().take(lens.layers + 1) {
                            let r = face.radius.abs();
                            if r > 0. {
                                add(Face(i), r * 0.25, r * 0.001);
                                add(Conic(i), 1., 0.005);
                            }
                        }
                    } else if element.kind == Thick {
                        add(Radius, element.radius * 0.25, element.radius * 0.001);
                    }
                }
                _ => {}
            }
        }
        vars
    }
}
