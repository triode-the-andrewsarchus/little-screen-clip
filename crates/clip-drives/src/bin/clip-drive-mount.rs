//! Owned FUSE helper; never runs filesystem operations in the clipboard daemon.
fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args
        .first()
        .is_some_and(|arg| arg == "--unmount-partition" || arg == "--mount-partition")
    {
        let result = (|| -> clip_drives::Result<()> {
            use std::io::Read;
            if args.len() != 1 {
                return Err("Expected the admitted partition on standard input".into());
            }
            let mut bytes = Vec::new();
            std::io::stdin()
                .take(64 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 64 * 1024 {
                return Err("Admitted partition record exceeds the size limit".into());
            }
            if args[0] == "--mount-partition" {
                clip_drives::authorized_partition_mount(&bytes)
            } else {
                let (drive, mount_id) = serde_json::from_slice(&bytes)?;
                clip_drives::authorized_partition_unmount(&drive, mount_id)
            }
        })();
        if let Err(error) = result {
            eprintln!("Partition action failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    if args.len() != 3 {
        eprintln!("Usage: clip-drive-mount STATE_DIRECTORY CATALOG_ID MOUNT_DIRECTORY");
        std::process::exit(2);
    }
    let Some(id) = args[1].to_str() else {
        eprintln!("Invalid catalog identifier");
        std::process::exit(2);
    };
    if let Err(error) = clip_drives::mount_catalog(
        std::path::Path::new(&args[0]),
        id,
        std::path::Path::new(&args[2]),
    ) {
        eprintln!("Catalog mount failed: {error}");
        std::process::exit(1);
    }
}
