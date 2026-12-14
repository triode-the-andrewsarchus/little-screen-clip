use super::{Zone, checkpoint, wave};
use quick_xml::escape::escape;
use std::{
    io::{self, Seek, Write},
    sync::atomic::AtomicBool,
};

pub(super) fn sfz(out: &mut impl Write, zones: &[Zone<'_>]) -> io::Result<()> {
    writeln!(out, "<group>")?;
    for z in zones {
        let [lo, hi] = z.keys;
        let [soft, loud] = z.velocities;
        write!(
            out,
            "<region> sample={} pitch_keycenter={} lokey={lo} hikey={hi} lovel={soft} hivel={loud} ampeg_release={:.5}",
            z.filename(),
            z.take.key,
            z.release()
        )?;
        if let Some((start, end)) = z.sustain() {
            writeln!(
                out,
                " loop_mode=loop_sustain loop_start={start} loop_end={}",
                end - 1
            )?;
        } else {
            writeln!(out, " loop_mode=no_loop")?;
        }
    }
    Ok(())
}

pub(super) fn decent(out: &mut impl Write, name: &str, zones: &[Zone<'_>]) -> io::Result<()> {
    writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;
    writeln!(
        out,
        r#"<DecentSampler name="{}"><groups loopDuringRelease="false"><group>"#,
        escape(name)
    )?;
    for z in zones {
        let [lo, hi] = z.keys;
        let [soft, loud] = z.velocities;
        write!(
            out,
            r#"  <sample path="{}" rootNote="{}" loNote="{lo}" hiNote="{hi}" loVel="{soft}" hiVel="{loud}" release="{:.5}""#,
            z.filename(),
            z.take.key,
            z.release()
        )?;
        if let Some((start, end)) = z.sustain() {
            writeln!(
                out,
                r#" loopEnabled="true" loopStart="{start}" loopEnd="{}"/>"#,
                end - 1
            )?;
        } else {
            writeln!(out, r#" loopEnabled="false"/>"#)?;
        }
    }
    writeln!(out, "</group></groups></DecentSampler>")
}

pub(super) fn bitwig(
    out: &mut (impl Write + Seek),
    name: &str,
    zones: &[Zone<'_>],
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut archive = zip::ZipWriter::new(out);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    archive.start_file("multisample.xml", options)?;
    writeln!(archive, r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;
    writeln!(
        archive,
        r#"<multisample name="{}"><generator>Little Screen Clip</generator><category/><creator/>"#,
        escape(name)
    )?;
    for z in zones {
        let [lo, hi] = z.keys;
        let [soft, loud] = z.velocities;
        writeln!(
            archive,
            r#"  <sample file="{}" sample-start="0" sample-stop="{}">"#,
            z.filename(),
            z.frames().len()
        )?;
        writeln!(
            archive,
            r#"    <key root="{}" low="{lo}" high="{hi}" track="1"/>"#,
            z.take.key
        )?;
        writeln!(archive, r#"    <velocity low="{soft}" high="{loud}"/>"#)?;
        writeln!(archive, r#"    <select low="1" high="127"/>"#)?;
        if let Some((start, end)) = z.sustain() {
            writeln!(
                archive,
                r#"    <loop mode="loop" start="{start}" stop="{end}"/>"#
            )?;
        }
        writeln!(archive, "  </sample>")?;
    }
    writeln!(archive, "</multisample>")?;
    for z in zones {
        checkpoint(cancel)?;
        archive.start_file(z.filename(), options)?;
        wave::write(&mut archive, z, cancel)?;
    }
    archive.finish()?;
    Ok(())
}
