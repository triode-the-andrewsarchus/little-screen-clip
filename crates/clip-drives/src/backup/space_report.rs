//! A bounded metadata sample for file-backup review.
use super::*;
use crate::FileBackupEstimate;

pub(crate) fn estimate_files(
    source: &Root,
    destination: &Root,
    cancel: &AtomicBool,
) -> Result<FileBackupEstimate> {
    estimate(
        source,
        destination,
        cancel,
        &Limits {
            hashes: false,
            entries: 4096,
            bytes: 4 * 1024 * 1024,
            timeout: Duration::from_secs(1),
            ..Default::default()
        },
    )
}

fn estimate(
    source: &Root,
    destination: &Root,
    cancel: &AtomicBool,
    limits: &Limits,
) -> Result<FileBackupEstimate> {
    let scratch = Store::in_memory()?;
    let scan_id = "file-backup-estimate";
    let coverage = scan::scan(&scratch, source, scan_id, limits, cancel, |_, _| {})?;
    let (_, stats) = destination.writable_directory()?;
    let unit = stats.f_frsize.max(1);
    let mut estimate = FileBackupEstimate {
        observed_entries: coverage.count,
        observed_files: 0,
        logical_bytes: 0,
        full_copy_payload_bytes: 0,
        largest_file_bytes: coverage.largest_file_bytes,
        max_destination_file_bytes: destination.max_file_bytes()?,
        complete: coverage.complete,
    };
    for entry in scan::Cursor::new(&scratch, scan_id) {
        let entry = entry?;
        if entry.kind == "file" {
            estimate.observed_files += 1;
            estimate.logical_bytes = estimate.logical_bytes.saturating_add(entry.size);
            estimate.full_copy_payload_bytes = estimate
                .full_copy_payload_bytes
                .saturating_add(entry.size.div_ceil(unit).saturating_mul(unit));
        }
    }
    Ok(estimate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inventory_budget_discloses_partial_file_allocation() {
        let fixture = super::super::tests::FileFixture::new(b"one");
        fs::write(fixture.source.path.join("other"), b"two").unwrap();
        let result = estimate(
            &fixture.source,
            &fixture.destination,
            &fixture.cancel,
            &Limits {
                entries: 1,
                hashes: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!result.complete);
        assert_eq!(result.observed_entries, 1);
        assert_eq!(result.observed_files, 1);
        assert_eq!(result.logical_bytes, 3);
        assert_eq!(result.largest_file_bytes, 3);
    }
}
