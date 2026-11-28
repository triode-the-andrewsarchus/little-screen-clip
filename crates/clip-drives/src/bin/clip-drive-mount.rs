//! Owned FUSE helper; never runs filesystem operations in the clipboard daemon.
fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|arg| arg == "--unmount-partition") {
        let result = (|| -> clip_drives::Result<()> {
            if args.len() != 3 {
                return Err("Expected an admitted partition record and mount ID".into());
            }
            let json = args[1].to_str().ok_or("Invalid partition record")?;
            let drive = serde_json::from_str(json)?;
            let mount_id = args[2]
                .to_str()
                .and_then(|value| value.parse().ok())
                .ok_or("Invalid admitted mount ID")?;
            clip_drives::authorized_partition_unmount(&drive, mount_id)
        })();
        if let Err(error) = result {
            eprintln!("Partition unmount failed: {error}");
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
