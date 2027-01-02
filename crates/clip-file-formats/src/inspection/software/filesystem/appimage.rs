//! Read only the first desktop entry and plausible PNG icons. Never extract
//! directories, resolve links, run AppRun or pass desktop command lines on.
use super::super::{desktop_fields, icon, icon_rank};
use super::{AtomicBool, File, ImageThumbnail, Instant, Ordering, Package, command, sandbox};

struct Member {
    path: String,
    size: u64,
}

#[derive(Default)]
pub(super) struct Selection {
    desktop: Option<Member>,
    icons: Vec<(u8, Member)>,
}

impl Selection {
    pub(super) fn consider(&mut self, path: &str, name: &str, size: u64) {
        // The console listing decodes invalid UTF-8 lossily. Do not guess
        // which source member a replacement character came from.
        if path.contains('�') || name.starts_with(['-', '@']) {
            return;
        }
        let member = || Member {
            path: path.to_owned(),
            size,
        };
        if name.ends_with(".desktop") {
            self.desktop.get_or_insert_with(member);
        } else {
            let rank = icon_rank(name);
            if rank > 0 {
                self.icons.push((rank, member()));
            }
        }
    }

    pub(super) fn extract(
        self,
        file: &File,
        package: &mut Package,
        cancel: &AtomicBool,
        deadline: Instant,
        with_icon: bool,
    ) -> Result<Option<ImageThumbnail>, String> {
        let read = |item: &Member, package: &mut Package| -> Result<Option<Vec<u8>>, String> {
            if cancel.load(Ordering::Relaxed) {
                return Err("AppImage inspection cancelled".into());
            }
            match item.contents(file, cancel, deadline) {
                Ok(data) => Ok(Some(data)),
                Err(e) if cancel.load(Ordering::Relaxed) => Err(e),
                Err(_) => {
                    package.limited = true;
                    Ok(None)
                }
            }
        };
        if let Some(desktop) = self.desktop
            && let Some(data) = read(&desktop, package)?
        {
            desktop_fields(package, &String::from_utf8_lossy(&data), "Name");
        }
        if !with_icon {
            return Ok(None);
        }
        let mut rank = 0;
        let mut attempts = 0;
        let mut image = None;
        for (priority, member) in self.icons {
            if priority <= rank || attempts >= 8 {
                continue;
            }
            attempts += 1;
            if let Some(data) = read(&member, package)?
                && data.starts_with(b"\x89PNG\r\n\x1a\n")
                && let Some(decoded) = icon(&data)
            {
                image = Some(decoded);
                rank = priority;
            }
        }
        Ok(image)
    }
}

impl Member {
    fn contents(
        &self,
        file: &File,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<Vec<u8>, String> {
        // Disable wildcard matching, option parsing and list files. The
        // retained output must match the size of exactly one listed member.
        let request = command(file, deadline)?
            .args(["x", "-so", "-tSquashFS", "-spd", "--", "/input", &self.path])
            .max_output_bytes(self.size as usize);
        let data = sandbox::output(request, cancel)?;
        if data.len() as u64 != self.size {
            return Err("Short AppImage member".into());
        }
        Ok(data)
    }
}
