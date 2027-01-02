use anyhow::{Context, Result, bail, ensure};
use effekt::{
    core::{PluginCore, PluginEditor, WindowHandle},
    vst2::Vst2Plugin,
};
use manguebyte_core::ParamId;
use manguebyte_host::{
    any::Plugin,
    clap,
    editor::{EditorRequest, EditorSize, FdInterest, FdWatch, ParentWindow},
    vst3,
};
use std::{io, num::NonZeroU32};

use super::display::{Display, MAX_HEIGHT, MAX_WIDTH};

pub enum Instance<'a> {
    Native(&'a mut Plugin),
    Legacy(&'a mut Vst2Plugin),
}

impl Instance<'_> {
    pub fn open(&mut self, window: NonZeroU32) -> Result<EditorSize> {
        let parent = ParentWindow::X11 { window };
        match self {
            Self::Native(plugin) => {
                if let Some(p) = plugin.as_clap_mut() {
                    return Ok(p.open_editor(parent, None)?);
                }
                let p = plugin
                    .as_vst3_mut()
                    .context("LV2 native editors are unavailable")?;
                Ok(p.open_editor(parent, None)?)
            }
            Self::Legacy(p) => {
                let ui = p.editor().context("No VST2 editor")?;
                ui.open(WindowHandle::X11(window.get().into()), 1.)?;
                ui.size()
                    .map(|(w, h)| EditorSize::new(w, h))
                    .context("VST2 editor has no dimensions")
            }
        }
    }

    pub fn close(&mut self) {
        match self {
            Self::Native(plugin) => {
                if let Some(p) = plugin.as_clap_mut() {
                    p.close_editor()
                }
                if let Some(p) = plugin.as_vst3_mut() {
                    p.close_editor()
                }
            }
            Self::Legacy(p) => p.close(),
        }
    }

    pub fn value(&self, id: u32) -> Option<f64> {
        match self {
            Self::Native(p) => p.param_value(ParamId(id)),
            Self::Legacy(p) => p.parameter_value(id as usize).ok(),
        }
    }

    pub fn snapshot(&mut self) -> Option<Vec<u8>> {
        match self {
            Self::Native(p) => p.save_state().ok(),
            Self::Legacy(p) => p.save_state().ok(),
        }
    }

    pub fn resize(&mut self, display: &mut Display, wanted: EditorSize) -> Result<()> {
        if wanted.width > MAX_WIDTH || wanted.height > MAX_HEIGHT || wanted == display.size {
            return Ok(());
        }
        let Self::Native(plugin) = self else {
            return Ok(());
        };
        let accepted = if let Some(p) = plugin.as_clap_mut() {
            p.can_resize_editor()
                .then(|| p.set_editor_size(wanted).ok())
                .flatten()
        } else if let Some(p) = plugin.as_vst3_mut() {
            p.can_resize_editor()
                .then(|| p.set_editor_size(wanted).ok())
                .flatten()
        } else {
            None
        };
        if let Some(size) = accepted {
            display.resize(size)?;
        }
        Ok(())
    }

    pub fn pump(&mut self, display: &mut Display) -> Result<()> {
        let requests: Vec<EditorRequest> = match self {
            Self::Legacy(p) => {
                p.on_idle();
                if let Some(size) = p.size() {
                    display.resize(EditorSize::new(size.0, size.1))?
                }
                return Ok(());
            }
            Self::Native(plugin) => {
                if let Some(p) = plugin.as_clap_mut() {
                    dispatch_ready(p.editor_fds(), |fd, ready| p.editor_fd_ready(fd, ready))?;
                    p.pump()
                        .into_iter()
                        .filter_map(|event| match event {
                            clap::HostEvent::Editor(request) => Some(request),
                            _ => None,
                        })
                        .collect()
                } else {
                    let p = plugin.as_vst3_mut().context("Missing editor")?;
                    dispatch_ready(p.editor_fds(), |fd, ready| p.editor_fd_ready(fd, ready))?;
                    p.pump()
                        .into_iter()
                        .filter_map(|event| match event {
                            vst3::HostEvent::Editor(request) => Some(request),
                            _ => None,
                        })
                        .collect()
                }
            }
        };
        for request in requests {
            match request {
                EditorRequest::Resize(size) => self.resize(display, size)?,
                EditorRequest::Closed | EditorRequest::Hide => bail!("Plug-in closed its editor"),
                _ => {}
            }
        }
        Ok(())
    }
}

// File numbers come from the plug-in. They can be invalid or disappear
// between calls, so never construct BorrowedFd or assume ownership of them.
fn dispatch_ready(watches: Vec<FdWatch>, mut notify: impl FnMut(i32, FdInterest)) -> Result<()> {
    if watches.is_empty() {
        return Ok(());
    }
    ensure!(watches.len() <= 64, "Too many editor watches");
    let mut fds: Vec<_> = watches
        .into_iter()
        .map(|w| libc::pollfd {
            fd: w.fd,
            events: (i16::from(w.interest.read) * libc::POLLIN)
                | (i16::from(w.interest.write) * libc::POLLOUT),
            revents: 0,
        })
        .collect();
    // SAFETY: the nonempty Vec is an exclusive, initialized array of
    // libc::pollfd. Its length is at most 64 and fits Linux nfds_t. poll
    // uses the array only during the call and reports invalid FDs via
    // revents. No callback can mutate the array until poll returns.
    #[allow(unsafe_code)]
    let count = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 0) };
    if count < 0 {
        return Err(io::Error::last_os_error().into());
    }
    for fd in fds.into_iter().filter(|fd| fd.revents != 0) {
        notify(
            fd.fd,
            FdInterest {
                read: fd.revents & libc::POLLIN != 0,
                write: fd.revents & libc::POLLOUT != 0,
                error: fd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0,
            },
        );
    }
    Ok(())
}
