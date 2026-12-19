use super::*;
use clip_optics::fresnel::layers::{Layer, solve};

pub(super) fn cases() -> Vec<Value> {
    let mut rows = Vec::new();
    let complex = |z: C| [z.re, z.im];
    for (incident, substrate) in [
        (1., C::from(1.52)),
        (1.64, C::from(1.)),
        (1.61, C::from(1.72)),
        (1., C::new(0.24, 3.45)),
    ] {
        for losses in [false, true] {
            let layers = [
                [1.35, 0., 98.],
                [1.09, 0.03, 74.],
                [0.67, 3.1, 22.],
                [2.3, 0., 85.],
            ]
            .map(|[n, k, d]| Layer {
                index: C::new(n, if losses { k } else { 0. }),
                thickness_nm: d,
            });
            for degrees in [0.0f64, 29., 45., 67., 83.] {
                for nm in [436., 546.1, 656.3] {
                    let response =
                        solve(incident, substrate, layers, degrees.to_radians().cos(), nm);
                    rows.push(json!({
                        "a":incident,"b":complex(substrate),"angle":degrees,"nm":nm,
                        "indices":layers.map(|l|complex(l.index)),
                        "depths":layers.map(|l|l.thickness_nm),
                        "r":response.ports.r.map(complex),"t":response.ports.t.map(complex),
                        "heat":response.absorption,"substrate":response.substrate,
                    }));
                }
            }
        }
    }
    rows
}
