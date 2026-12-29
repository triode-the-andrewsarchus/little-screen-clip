use super::*;
use flate2::{Compression, write::GzEncoder};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

const IPC: &[u8] = br#"<?xml version="1.0"?>
<IPC-2581 xmlns="http://webstds.ipc.org/2581" revision="C">
 <Content><DictionaryStandard units="MILLIMETER">
  <EntryStandard id="p"><RectRound width="2" height="1"/></EntryStandard>
 </DictionaryStandard></Content>
 <Ecad><CadHeader units="MILLIMETER"/><CadData>
 <Step name="demo"><Component refDes="D4"><Location x="1" y="1"/></Component>
 <LayerFeature layerRef="F.Cu"><Set>
 <Pad><Xform rotation="90"/><Location x="4" y="4"/><StandardPrimitiveRef id="p"/></Pad>
 <Features><Line startX="1" startY="1" endX="2" endY="2"/></Features>
 </Set></LayerFeature></Step></CadData></Ecad></IPC-2581>"#;

const JOB: &[(&str, &[u8])] = &[
    ("board/matrix/matrix", b"STEP {\n COL=1\n NAME=PCB\n}\n"),
    (
        "board/steps/pcb/layers/f.cu/features",
        b"UNITS=MM\n$0 r400\nL 1 1 5 1 0 P 0\nP 2 1 0 P 0 0\n",
    ),
    (
        "board/steps/pcb/profile",
        b"UNITS=MM\nOB 0 0 I\nOS 10 0\nOS 10 8\nOS 0 8\nOE\n",
    ),
];

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut writer = GzEncoder::new(Vec::new(), Compression::fast());
    writer.write_all(bytes).unwrap();
    writer.finish().unwrap()
}

#[test]
fn ipc_requires_root_and_resolves_pad_dictionary_in_plain_and_compressed_snapshots() {
    for (name, data) in [
        ("a.cvg", IPC.to_vec()),
        ("a.xml.gz", gzip(IPC)),
        ("a.zip", zip(&[("part.xml", IPC)])),
    ] {
        let path = Path::new(name);
        assert_eq!(detect(path, &data), Some("IPC-2581"));
        let drawing = read(path, &data, &AtomicBool::new(false))
            .unwrap()
            .finish(&data)
            .unwrap();
        assert_eq!(drawing.title, "demo");
        assert_eq!(drawing.layers["F.Cu"], 2);
        assert_eq!(drawing.layers["Components"], 1);
        assert_eq!(drawing.bounds, [1., -5., 4.5, -1.]);
    }
    assert!(detect(Path::new("a.xml"), b"<outer><IPC-2581/></outer>").is_none());
    let fake = zip(&[("part.xml", b"<unrelated/>")]);
    assert!(detect(Path::new("a.zip"), &fake).is_none());
}

#[test]
fn odb_matrix_profiles_pads_and_traces_agree_across_archives() {
    let mut tar = tar::Builder::new(Vec::new());
    for (name, data) in JOB {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_cksum();
        tar.append_data(&mut h, name, *data).unwrap();
    }
    let tar = tar.into_inner().unwrap();
    for (name, data) in [
        ("test.zip", zip(JOB)),
        ("test.tgz", gzip(&tar)),
        ("test.tar", tar),
    ] {
        let path = Path::new(name);
        assert_eq!(detect(path, &data), Some("ODB++"));
        let drawing = read(path, &data, &AtomicBool::new(false))
            .unwrap()
            .finish(&data)
            .unwrap();
        assert_eq!(drawing.layers["Board profile"], 4);
        assert_eq!(drawing.layers["f.cu"], 2);
        assert_eq!(drawing.bounds, [0., -8., 10., 0.]);
    }
}

#[test]
fn ambiguous_and_incomplete_jobs_do_not_merge_steps() {
    let path = Path::new("board.zip");
    let mut entries = JOB.to_vec();
    entries.push(("other/matrix/matrix", JOB[0].1));
    assert!(read(path, &zip(&entries), &AtomicBool::new(false)).is_err());
    assert!(read(path, &zip(&JOB[1..]), &AtomicBool::new(false)).is_err());
    assert!(read(path, &zip(JOB), &AtomicBool::new(true)).is_err());
}
