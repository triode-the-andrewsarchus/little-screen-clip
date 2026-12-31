//! Borrow unused stdin for close-on-exec files. A single input goes directly
//! on stdin. Multiple files (e.g. a document and its scratch-space lease)
//! travel together in one queued packet on an unnamed socket pair.
use rustix::{
    fs::{FileType, OFlags, fcntl_getfl, fstat},
    io::{FdFlags, fcntl_dupfd_cloexec, fcntl_setfd},
    net::{
        RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
        SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
    },
};
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, IoSlice, IoSliceMut},
    mem::MaybeUninit,
    os::{
        fd::{AsFd, AsRawFd, OwnedFd, RawFd},
        unix::net::UnixDatagram,
    },
    process::Stdio,
};

const MAX_INPUTS: usize = 8;
const SPACE: usize = rustix::cmsg_space!(ScmRights(MAX_INPUTS));

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Invalid preview input descriptors",
    )
}

fn check_file(file: impl AsFd) -> io::Result<()> {
    if fcntl_getfl(&file)?.intersects(OFlags::ACCMODE | OFlags::PATH)
        || FileType::from_raw_mode(fstat(file)?.st_mode) != FileType::RegularFile
    {
        return Err(invalid());
    }
    Ok(())
}

/// Queue the original open file descriptions before starting the child.
/// A failed setup lets the host use its ordinary direct launch path.
///
/// # Errors
/// Rejects unsupported input sets and reports duplication or socket errors.
pub fn forward_inputs(files: &[impl AsFd]) -> io::Result<(Vec<RawFd>, Stdio)> {
    if files.is_empty() || files.len() > MAX_INPUTS {
        return Err(invalid());
    }
    let mut targets = Vec::with_capacity(files.len());
    for file in files {
        let fd = file.as_fd().as_raw_fd();
        if fd < 3 || targets.contains(&fd) {
            return Err(invalid());
        }
        check_file(file)?;
        targets.push(fd);
    }
    if let [file] = files {
        return Ok((targets, Stdio::from(fcntl_dupfd_cloexec(file, 3)?)));
    }
    let (sender, receiver) = UnixDatagram::pair()?;
    let fds = files.iter().map(AsFd::as_fd).collect::<Vec<_>>();
    let mut space = [MaybeUninit::uninit(); SPACE];
    let mut control = SendAncillaryBuffer::new(&mut space);
    let count = [files.len() as u8];
    if !control.push(SendAncillaryMessage::ScmRights(&fds))
        || sendmsg(
            sender,
            &[IoSlice::new(&count)],
            &mut control,
            SendFlags::DONTWAIT | SendFlags::NOSIGNAL,
        )? != 1
    {
        return Err(invalid());
    }
    Ok((targets, Stdio::from(OwnedFd::from(receiver))))
}

fn receive(count: usize, spare: RawFd) -> io::Result<Vec<OwnedFd>> {
    let mut space = [MaybeUninit::uninit(); SPACE];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut byte = [0];
    let packet = recvmsg(
        io::stdin(),
        &mut [IoSliceMut::new(&mut byte)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT,
    )?;
    if packet.bytes != 1
        || usize::from(byte[0]) != count
        || packet
            .flags
            .intersects(ReturnFlags::TRUNC | ReturnFlags::CTRUNC)
    {
        return Err(invalid());
    }
    let mut messages = control.drain();
    let Some(RecvAncillaryMessage::ScmRights(files)) = messages.next() else {
        return Err(invalid());
    };
    // recvmsg may assign 3 and 4 when the requested slots are 4 and 3.
    // Free every received slot before restoring even the first target.
    let copies = files
        .map(|fd| fcntl_dupfd_cloexec(fd, spare))
        .collect::<Result<Vec<_>, _>>()?;
    if copies.len() != count || messages.next().is_some() {
        return Err(invalid());
    }
    Ok(copies)
}

fn restore_at(source: impl AsFd, target: RawFd) -> io::Result<File> {
    let file = File::from(fcntl_dupfd_cloexec(source, target)?);
    if file.as_raw_fd() != target {
        return Err(invalid());
    }
    check_file(&file)?;
    fcntl_setfd(&file, FdFlags::empty())?;
    Ok(file)
}

/// In the single-threaded launcher only, restore the numbers used in argv.
/// Keep the returned files alive until exec.
///
/// # Errors
/// Rejects invalid transfers, unavailable slots and non-read-only files.
pub fn restore_inputs(header: &OsStr) -> io::Result<Vec<File>> {
    if header == "0" {
        return Ok(Vec::new());
    }
    let mut targets = Vec::new();
    for field in header.to_str().ok_or_else(invalid)?.split(',') {
        let target = field.parse::<RawFd>().map_err(|_| invalid())?;
        if target < 3 || targets.len() == MAX_INPUTS || targets.contains(&target) {
            return Err(invalid());
        }
        targets.push(target);
    }
    if let [target] = targets[..] {
        return Ok(vec![restore_at(io::stdin(), target)?]);
    }
    let spare = targets
        .iter()
        .max()
        .and_then(|v| v.checked_add(1))
        .ok_or_else(invalid)?;
    let sources = receive(targets.len(), spare)?;
    sources
        .into_iter()
        .zip(targets)
        .map(|(fd, target)| restore_at(fd, target))
        .collect()
}
