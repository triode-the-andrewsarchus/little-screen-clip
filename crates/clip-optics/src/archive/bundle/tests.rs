use super::*;
use crate::{
    C, archive,
    field::{Field, Grid},
};
use std::sync::atomic::Ordering;

fn layout() -> (Role, Asset<'static>) {
    (
        Role::Layout,
        Asset::Layout(b"{\"version\":1}".as_slice().into()),
    )
}

fn write(assets: &[(Role, Asset<'_>)]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    encode(&mut bytes, assets, &false.into())?;
    Ok(bytes)
}

fn read(mut bytes: &[u8]) -> Result<Vec<(Role, Asset<'static>)>, String> {
    let n = bytes.len() as u64;
    let mut assets = Vec::new();
    decode(&mut bytes, n, &false.into(), |role, item| {
        assets.push((role, item));
        Ok(())
    })?;
    assert!(bytes.is_empty());
    Ok(assets)
}

#[test]
fn portable_project_keeps_pixel_types_phase_and_straight_alpha() {
    let g = Grid::new(64, 0.003, 650.).unwrap();
    let f = Field::generate(g, C::new);
    let bytes = archive::encode_field(&f, None, "pupil").unwrap();
    let native = [0.0, 1.25, -0.03].repeat(541 * 40);
    let assets = [
        (Role::Preview, Asset::Rgba([1, 1], vec![1, 2, 3, 0].into())),
        layout(),
        (
            Role::Photo,
            Asset::Rgba([1, 2], vec![1, 2, 3, 0, 11, 23, 33, 123].into()),
        ),
        (
            Role::Camera,
            Asset::Native {
                size: [3, 2],
                linear: false,
                pixels: Pixels::Word(vec![65377; 18].into()),
            },
        ),
        (
            Role::WavePhoto,
            Asset::Native {
                size: [541, 40],
                linear: true,
                pixels: Pixels::Float(native.into()),
            },
        ),
        (Role::Field, Asset::Optical(bytes.into())),
    ];
    let data = write(&assets).unwrap();
    let mut input = data.as_slice();
    let entries = inspect(&mut input, data.len() as u64).unwrap();
    assert_eq!(entries.len(), 6);
    assert_eq!(entries[0].storage, Storage::Rgba { size: [1, 1] });
    assert_eq!(&input[..4], &[1, 2, 3, 0]);
    assert_eq!(read(&data).unwrap(), assets);
}

#[test]
fn reject_extra_duplicate_misbound_or_unbounded_inputs() {
    assert!(write(&[]).is_err());
    assert!(write(&[layout(), layout()]).is_err());
    for (role, asset) in [
        (Role::Preview, Asset::Rgba([1, 1], vec![0; 4].into())),
        (
            Role::Mask,
            Asset::Rgba([u32::MAX, u32::MAX], vec![1].into()),
        ),
        (Role::WavePhoto, Asset::Rgba([1, 1], vec![0; 4].into())),
        (Role::Photo, Asset::Rgba([2, 1], vec![0; 7].into())),
        (
            Role::Camera,
            Asset::Native {
                size: [2, 2],
                linear: true,
                pixels: Pixels::Float(vec![f32::INFINITY; 12].into()),
            },
        ),
        (
            Role::Detector,
            Asset::Optical(write(&[layout()]).unwrap().into()),
        ),
    ] {
        assert!(write(&[layout(), (role, asset)]).is_err(), "{role:?}");
    }
    let layout = Entry {
        role: Role::Layout,
        storage: Storage::Layout { bytes: 8 },
    };
    let mut entry = Entry {
        role: Role::Angles,
        storage: Storage::Optical { bytes: 100 },
    };
    assert!(Directory(vec![layout, entry]).length(80).is_err());
    entry.role = Role::Field;
    entry.storage = Storage::Optical { bytes: MAX_BYTES };
    assert!(Directory(vec![layout, entry]).length(80).is_err());
}

#[test]
fn a_changed_layout_truncation_and_cancellation_prevent_commit() {
    let data = write(&[
        layout(),
        (
            Role::Mask,
            Asset::Rgba([256, 256], vec![127; 256 * 256 * 4].into()),
        ),
    ])
    .unwrap();
    let mut changed = data.clone();
    let offset = 12 + u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
    changed[offset + 11] = b'2';
    assert!(read(&changed).unwrap_err().contains("checksum"));
    assert!(read(&data[..data.len() - 1]).is_err());
    assert!(read(&[&data[..], &[0]].concat()).is_err());
    let cancel = AtomicBool::new(false);
    let mut roles = Vec::new();
    assert!(
        decode(
            &mut data.as_slice(),
            data.len() as u64,
            &cancel,
            |role, _| {
                roles.push(role);
                cancel.store(true, Ordering::Relaxed);
                Ok(())
            }
        )
        .is_err()
    );
    assert_eq!(roles, [Role::Layout]);
}
