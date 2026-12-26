use super::super::{FieldCell, Landing, bilerp};
use super::*;

#[test]
#[ignore = "requires a hardware wgpu compute adapter"]
fn gpu_raster_matches_clipped_rotated_folded_and_point_footprints() {
    let device = Device::shared().expect("hardware GPU initialization");
    let cancel = AtomicBool::new(false);
    let size = [16, 16];
    let mut source = vec![[0.; 4]; 16 * 16];
    let mut mesh = FieldMesh {
        denom: 16,
        cells: Vec::new(),
    };
    let mut expected = vec![0.; 16 * 16];

    for (i, quad) in [
        [[-1.2, 1.1], [1.4, 1.1], [1.4, 2.6], [-1.2, 2.6]],
        [[3.3, 0.4], [5.4, 2.2], [4.3, 3.8], [2.2, 1.9]],
        [[6., 4.], [8., 6.], [8., 4.], [6., 6.]],
        [[10.; 2]; 4],
        [[12.3, 11.5], [16.8, 11.5], [16.8, 17.], [12.3, 17.]],
    ]
    .into_iter()
    .enumerate()
    {
        let corners = quad.map(|[x, y]| Landing {
            x: x - 0.5,
            y: y - 0.5,
            valid: 1.,
            weight: [0.5, 2., 0., 0.],
        });
        let stokes = [1., if i.is_multiple_of(2) { 0.5 } else { -0.5 }, 0., 0.];
        source[i] = stokes;
        mesh.cells.push(FieldCell {
            qu0: i,
            qv0: 0,
            span: 1,
            corners: vec![corners],
            slides: Vec::new(),
        });
        bilerp(&corners, 0.5, 0.5).deposit_quad(quad, stokes, &mut expected, 16);
    }

    let source = super::super::Channel {
        angular: None,
        data: source,
        slides: [None; 2],
        band: 0,
    };
    let config = batch::RasterConfig {
        size,
        max_cells: mesh.cells.len(),
        depth_layers: 1,
        general: true,
        slides: false,
    };
    let mut batch = batch::Batch::new(&device, config, &source, &[], &cancel).unwrap();
    batch.dispatch(&mesh, &[], false, false, &cancel).unwrap();
    // Two arms of the same pupil sample add their energy, but a source
    // pixel can only contribute to coverage once.
    batch.dispatch(&mesh, &[], true, true, &cancel).unwrap();
    batch.dispatch(&mesh, &[], true, true, &cancel).unwrap();
    batch.reduce_coverage(&cancel).unwrap();
    batch.reduce_coverage(&cancel).unwrap();
    let (even, odd, covered) = batch.read(&cancel).unwrap();
    assert_eq!(covered, 10.);
    for ((even, odd), expected) in even.into_iter().zip(odd).zip(expected) {
        assert!((even - expected).abs() < 2e-5, "{even} vs {expected}");
        assert!((odd - expected * 2.).abs() < 4e-5);
    }
}
