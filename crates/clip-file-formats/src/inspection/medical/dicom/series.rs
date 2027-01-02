//! Group compatible slices by series identity, order by the physical slice
//! normal, and never silently interpolate missing or duplicate positions.
use super::{
    AtomicBool, Budget, Buffer, DocumentResources, File, FileSource, Frames, Image, Plan, Study,
    Volume, append, check, finish, single, tags,
};
use crate::inspection::medical::Space;
use glam::Vec3;
use std::{collections::BTreeMap, path::Path};

const MAX_MEMBERS: usize = 1024;
const MAX_SERIES: usize = 12;

pub(super) struct Member {
    name: String,
    source: FileSource,
    pub(super) image: Image,
}

impl Member {
    fn inspect(root: &DocumentResources, name: String) -> Result<Self, String> {
        let file = root
            .open_reference_no_links(&name)
            .map_err(|e| e.to_string())?;
        let source = FileSource::capture_file(&file)?;
        let image = Image::read(&file)?;
        source.check_file(&file)?;
        Ok(Self {
            name,
            source,
            image,
        })
    }
    /// Reopen only the selected slice for extra fields. Other members of the
    /// group never need their descriptive tags read.
    pub(super) fn attributes(
        &self,
        root: &DocumentResources,
        columns: &[super::DicomColumn],
    ) -> Result<super::header::Attributes, String> {
        let f = self.open(root)?;
        let attributes = super::header::read(&f, columns)?;
        self.source.check_file(&f)?;
        Ok(attributes)
    }

    fn open(&self, root: &DocumentResources) -> Result<File, String> {
        let f = root
            .open_reference_no_links(&self.name)
            .map_err(|e| e.to_string())?;
        self.source.check_file(&f)?;
        Ok(f)
    }
}

fn group_key(im: &Image) -> (&str, &str, &str, usize, usize) {
    (
        im.identifier(tags::STUDY_INSTANCE_UID),
        im.identifier(tags::SERIES_INSTANCE_UID),
        im.identifier(tags::FRAME_OF_REFERENCE_UID),
        im.format.width,
        im.format.height,
    )
}

/// A retained directory is the entire search scope. Names inside DICOMDIR,
/// referenced images and nested subdirectories are never followed.
fn names(root: &DocumentResources) -> Result<(Vec<String>, bool), String> {
    let directory = root.directory_reference(".").map_err(|e| e.to_string())?;
    let mut names = vec![];
    let entries = std::fs::read_dir(directory.anchor()).map_err(|e| e.to_string())?;
    let mut limit = false;
    for (count, entry) in entries.enumerate() {
        if count >= 4096 || names.len() >= MAX_MEMBERS {
            limit = true;
            break;
        }
        let Ok(entry) = entry else {
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with('.') && little_clip_core::file_format::is_dicom(Path::new(&name)) {
            names.push(name);
        }
    }
    names.sort();
    Ok((names, limit))
}

pub(super) fn including(
    root: &DocumentResources,
    file: &File,
    info: Image,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Study, String> {
    let selected = FileSource::capture_file(file)?;
    let mut group = Vec::new();
    if let Ok((names, false)) = names(root) {
        for name in names {
            check(cancel)?;
            if let Ok(member) = Member::inspect(root, name)
                && group_key(&info) == group_key(&member.image)
                && member.image.frames == 1
            {
                group.push(member);
            }
        }
    }
    // A file opened via an alias, without a matching direct sibling, has
    // single-file scope. Never substitute another image from the same UID.
    let related = group.len() > 1 && group.iter().any(|m| m.source == selected);
    if related && let Ok(volume) = stack(root, &mut group, Some(&selected), limit, false, cancel) {
        return Ok(Study {
            volumes: vec![volume],
            partial: false,
        });
    }
    check(cancel)?;
    let mut volume = single(&info, file, limit, false, cancel)?;
    if related {
        volume.notice = Some("Inconsistent series geometry · showing the selected file only");
    }
    Ok(Study {
        volumes: vec![volume],
        partial: related,
    })
}

pub(super) fn groups(
    root: &DocumentResources,
    cancel: &AtomicBool,
) -> Result<(Vec<Vec<Member>>, bool), String> {
    let (names, mut partial) = names(root)?;
    let mut groups = BTreeMap::new();
    for name in names {
        check(cancel)?;
        let Ok(member) = Member::inspect(root, name) else {
            partial = true;
            continue;
        };
        let (study, id, frame, w, h) = group_key(&member.image);
        let separate = if id.is_empty() || member.image.frames > 1 {
            member.name.clone()
        } else {
            String::new()
        };
        let key = (
            study.to_owned(),
            id.to_owned(),
            frame.to_owned(),
            w,
            h,
            separate,
        );
        groups.entry(key).or_insert_with(Vec::new).push(member);
    }
    let mut groups = groups.into_values().collect::<Vec<_>>();
    groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
    Ok((groups, partial))
}

pub(in crate::inspection::medical) fn directory(
    root: &DocumentResources,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Study, String> {
    let (groups, mut partial) = groups(root, cancel)?;
    let max = if strip { 1 } else { MAX_SERIES };
    let per_series = if strip {
        768 << 10
    } else {
        (24 << 20) / groups.len().clamp(1, max)
    };
    partial |= groups.len() > max;
    let mut volumes = Vec::new();
    for mut group in groups.into_iter().take(max) {
        check(cancel)?;
        match load(root, &mut group, per_series, strip, cancel) {
            Ok(v) => volumes.push(v),
            Err(_) => partial = true,
        }
    }
    check(cancel)?;
    if volumes.is_empty() {
        return Err("No readable DICOM series in this directory".into());
    }
    Ok(Study { volumes, partial })
}

fn load(
    root: &DocumentResources,
    group: &mut [Member],
    limit: usize,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Volume, String> {
    if group.len() > 1
        && let Ok(v) = stack(root, group, None, limit, strip, cancel)
    {
        return Ok(v);
    }
    check(cancel)?;
    let member = &group[0];
    let f = member.open(root)?;
    let mut volume = single(&member.image, &f, limit, strip, cancel)?;
    member.source.check_file(&f)?;
    if group.len() > 1 {
        volume.notice = Some("Series could not be combined · showing one image");
    }
    Ok(volume)
}

fn stack(
    root: &DocumentResources,
    group: &mut [Member],
    selected: Option<&FileSource>,
    limit: usize,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Volume, String> {
    let space = order(group)?;
    let head = &group[0].image;
    let f = head.format;
    let plan = Plan::new([f.width, f.height, group.len()], 1, strip, limit)?;
    let buffer = read_slices(root, group, &plan, strip, cancel)?;
    let mut v = finish(head, plan, space, buffer)?;
    if let Some(at) = group.iter().position(|m| Some(&m.source) == selected)
        && let Some(axis) = space.order().iter().position(|i| *i == 2)
    {
        let n = v.grid.size[axis];
        let slice = at * n / group.len();
        v.start[axis] = if space.anatomical && space.axes[2][axis] < 0. {
            n - 1 - slice
        } else {
            slice
        };
    }
    Ok(v)
}

fn read_slices(
    root: &DocumentResources,
    group: &[Member],
    plan: &Plan,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Buffer, String> {
    let mut buffer = Buffer::new(plan, group[0].image.format.rgb());
    let mut budget = Budget::new(strip);
    for z in 0..plan.size[2] {
        check(cancel)?;
        let member = &group[plan.source(2, z)];
        let file = member.open(root)?;
        let image = &member.image;
        let frames = Frames::read(&file, image)?;
        let bytes = budget.frame(&file, image, &frames, 0, cancel)?;
        append(image, &bytes, plan, &mut buffer, cancel)?;
        member.source.check_file(&file)?;
    }
    for member in group.iter() {
        check(cancel)?;
        member.source.check()?;
    }
    Ok(buffer)
}

fn compatible(a: &Image, b: &Image) -> bool {
    let same_axes = (0..2).all(|i| a.space.axes[i].abs_diff_eq(b.space.axes[i], 0.0001));
    same_axes
        && a.positioned == b.positioned
        && a.oriented == b.oriented
        && a.space.mm == b.space.mm
        && a.format.color == b.format.color
        && a.name() == b.name()
        && b.frames == 1
}

pub(super) fn order(group: &mut [Member]) -> Result<Space, String> {
    let first = &group[0].image;
    if !group.iter().all(|m| compatible(first, &m.image)) {
        return Err("Inconsistent DICOM series".into());
    }
    let mut space = first.space;
    if first.positioned && first.oriented {
        let normal = space.axes[2].normalize();
        let value = |m: &Member| normal.dot(m.image.space.origin);
        group.sort_by(|a, b| value(a).total_cmp(&value(b)));
        space.origin = group[0].image.space.origin;
        let delta = group[1].image.space.origin - space.origin;
        verify_interval(group, normal, delta)?;
        space.axes[2] = delta;
    } else {
        let instance = |m: &Member| m.image.a.number::<i32>(tags::INSTANCE_NUMBER);
        group.sort_by_key(instance);
        let mut last = None;
        for m in group.iter() {
            let n = instance(m).ok_or("Missing DICOM slice order")?;
            if last.is_some_and(|prev: i32| prev.checked_add(1) != Some(n)) {
                return Err("Discontinuous DICOM instances".into());
            }
            last = Some(n);
        }
        // Instance numbers alone give an order, not a spatial registration.
        space = Space::simple(space.axes.map(Vec3::length), false);
        space.axes[1] *= -1.;
    }
    if !space.valid() {
        return Err("Invalid DICOM slice spacing".into());
    }
    Ok(space)
}

fn verify_interval(group: &[Member], normal: Vec3, delta: Vec3) -> Result<(), String> {
    if delta.dot(normal) < 0.0001 {
        return Err("Coincident DICOM slices".into());
    }
    let tolerance = (delta.length() * 0.01).max(0.001);
    if group.windows(2).any(|pair| {
        let step = pair[1].image.space.origin - pair[0].image.space.origin;
        !step.abs_diff_eq(delta, tolerance)
    }) {
        return Err("Nonuniform DICOM slice spacing".into());
    }
    Ok(())
}
