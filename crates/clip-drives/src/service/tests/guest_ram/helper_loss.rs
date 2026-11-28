//! Unexpected helper death must not become a successful flush or discard.
use super::*;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

fn helper(session: &RamSession) -> std::os::fd::OwnedFd {
    crate::require_disposable_guest();
    let mut children = std::collections::HashSet::new();
    for thread in fs::read_dir("/proc/self/task").unwrap().flatten() {
        let observed = fs::read_to_string(thread.path().join("children")).unwrap_or_default();
        children.extend(observed.split_whitespace().map(str::to_owned));
    }
    let expected = format!("fsname=little-clip-ram:{}", session.id);
    let mut matches: Vec<_> = children
        .into_iter()
        .filter_map(|child| {
            let pid = Pid::from_raw(child.parse().ok()?)?;
            // Capture the lifetime before inspecting command metadata. A reused
            // numeric PID can never redirect the later signal to another child.
            let handle = pidfd_open(pid, PidfdFlags::empty()).ok()?;
            let command = fs::read(format!("/proc/{child}/cmdline")).ok()?;
            command
                .split(|byte| *byte == 0 || *byte == b',')
                .any(|argument| argument == expected.as_bytes())
                .then_some(handle)
        })
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "Expected exactly the owned session helper"
    );
    matches.pop().unwrap()
}

fn paused_ram_with_independent_pair() -> (TestDrives, Service, RamSession, PathBuf) {
    let fixture = TestDrives::new(0);
    let service = fixture.start_configured(config(), None, fixture.image_authority());
    let ram = paused_copy(&service);
    let small = fixture.pair(&service, "small", "");
    (fixture, service, ram, small)
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest; kills only its owned RAM helper through a pidfd"]
fn live_helper_loss_retains_dirty_ram_and_recovers_without_claiming_a_media_flush() {
    let (fixture, service, ram, small) = paused_ram_with_independent_pair();
    failed(
        &service,
        DriveRequest::DiscardRam {
            session: ram.id.clone(),
            confirmed: false,
        },
        "Confirm discarding",
    );
    let mut held = File::create(ram.path.join("report.txt")).unwrap();
    let local = b"acknowledged while the RAM file remains open";
    held.write_all(local).unwrap();
    // Neither close nor an explicit fsync may be needed to preserve a write
    // already acknowledged by the helper's durable write implementation.
    let returned = fixture.drives.lock().unwrap().clone();
    fixture
        .drives
        .lock()
        .unwrap()
        .retain(|drive| drive.id != ram.drive);
    let handle = helper(&ram);
    pidfd_send_signal(&handle, Signal::KILL).unwrap();
    let stopped = wait_ram(&service, &ram.id, |session| {
        session.status.contains("RAM filesystem stopped") && !session.browsable()
    });
    assert_eq!(stopped.last_flushed, ram.last_flushed);
    assert!(crate::ram::open(stopped.backing.as_ref().unwrap()).is_ok());
    assert_eq!(status(&service).ram.len(), 1);
    assert!(
        status(&service)
            .pairs
            .iter()
            .any(|pair| pair.id == ram.id && pair.paused)
    );
    fs::write(
        small.join("independent"),
        b"sync survives another helper's death",
    )
    .unwrap();
    wait_contents(
        &fixture.temp.path().join("small/independent"),
        b"sync survives another helper's death",
    );
    let export = fixture.temp.path().join("recovered-export");
    finish(
        &service,
        DriveRequest::SaveRam {
            session: ram.id.clone(),
            destination: export.clone(),
        },
    );
    let recovered = wait_ram(&service, &ram.id, RamSession::browsable);
    let exported = &recovered.last_saved.as_ref().unwrap().path;
    assert!(exported.starts_with(&export));
    assert_eq!(fs::read(exported.join("report.txt")).unwrap(), local);
    assert_eq!(fs::read(ram.path.join("report.txt")).unwrap(), local);
    assert_eq!(
        fs::read(ram.path.join("acknowledged")).unwrap(),
        b"retained RAM edit"
    );
    assert_eq!(recovered.last_flushed, ram.last_flushed);
    assert!(recovered.last_saved.is_some());
    assert!(
        held.write_all(b"must not reach the replacement view")
            .is_err()
    );
    drop(held);
    fs::write(
        ram.path.join("continued-offline"),
        b"new view remains editable",
    )
    .unwrap();
    let portable = b"portable edit while the helper was absent";
    fs::write(fixture.temp.path().join("large/report.txt"), portable).unwrap();
    *fixture.drives.lock().unwrap() = returned;
    finish(
        &service,
        DriveRequest::Pause {
            pair: ram.id.clone(),
            paused: false,
        },
    );
    finish(
        &service,
        DriveRequest::FlushRam {
            session: ram.id.clone(),
        },
    );
    for root in [&ram.path, &fixture.temp.path().join("large")] {
        assert_eq!(fs::read(root.join("report.local.txt")).unwrap(), local);
        assert_eq!(
            fs::read(root.join("report.portable.txt")).unwrap(),
            portable
        );
        assert_eq!(
            fs::read(root.join("continued-offline")).unwrap(),
            b"new view remains editable"
        );
    }
    assert!(
        status(&service)
            .conflicts
            .iter()
            .any(|conflict| conflict.pair == ram.id)
    );
    discard_ram(&service, &recovered);
    service.shutdown().unwrap();
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest; suspends only an owned RAM helper"]
fn discard_retains_stopped_helper_off_coordinator_and_reports_completed_removal() {
    struct Resume(std::os::fd::OwnedFd);
    impl Drop for Resume {
        fn drop(&mut self) {
            let _ = pidfd_send_signal(&self.0, Signal::CONT);
        }
    }
    let (fixture, service, ram, small) = paused_ram_with_independent_pair();
    let resume = Resume(helper(&ram));
    pidfd_send_signal(&resume.0, Signal::STOP).unwrap();
    {
        use rustix::process::{WaitId, WaitIdOptions, waitid};
        use std::os::fd::AsFd;
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(stopped) = waitid(
                WaitId::PidFd(resume.0.as_fd()),
                WaitIdOptions::STOPPED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG,
            )
            .unwrap()
            {
                assert_eq!(stopped.stopping_signal(), Some(libc::SIGSTOP));
                break;
            }
            assert!(Instant::now() < deadline, "Owned RAM helper did not stop");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let operation = accept(
        &service,
        DriveRequest::DiscardRam {
            session: ram.id.clone(),
            confirmed: true,
        },
    );
    wait_operation(&service, &operation, |op| op.state == "running");
    // The stopped server cannot handle SIGTERM until resumed. Its owner waits
    // before forcing exit; unrelated configuration and sync must keep ticking.
    assert_configuration_responsive(&service);
    fs::write(
        small.join("during-discard"),
        b"independent sync remains live",
    )
    .unwrap();
    wait_contents(
        &fixture.temp.path().join("small/during-discard"),
        b"independent sync remains live",
    );
    assert_unfinished(&service, &operation);
    service
        .request(DriveRequest::Cancel {
            operation: operation.clone(),
        })
        .unwrap();
    let closing = shutdown_while_held(&service);
    drop(resume);
    finish_held_shutdown(closing);
    let result = wait_operation(&service, &operation, |op| op.finished.is_some());
    assert_eq!(result.state, "complete", "{}", result.message);
    assert!(result.message.contains("RAM copy discarded"));
    assert!(!ram.path.exists());
    assert!(!ram.backing.as_ref().unwrap().directory.exists());
    assert!(
        !status(&service)
            .ram
            .iter()
            .any(|session| session.id == ram.id)
    );
    assert!(!status(&service).pairs.iter().any(|pair| pair.id == ram.id));
}

#[test]
#[ignore = "requires the disposable vm_ram.sh guest; gates only owned RAM unmount cleanup"]
fn dead_helper_retirement_keeps_controls_sync_and_shutdown_owned() {
    crate::require_disposable_guest();
    crate::test_child::held_tool_probe(
        "fusermount3",
        "service::tests::guest_ram::helper_loss::dead_helper_retirement_probe",
        "LITTLE_CLIP_RAM_RETIREMENT_FIXTURE",
        Duration::from_secs(60),
    );
}

#[test]
#[ignore = "internal child of dead_helper_retirement_keeps_controls_sync_and_shutdown_owned"]
fn dead_helper_retirement_probe() {
    let (fixture, service, ram, small) = paused_ram_with_independent_pair();
    let control = PathBuf::from(std::env::var_os("LITTLE_CLIP_RAM_RETIREMENT_FIXTURE").unwrap());
    fs::write(control.join("armed"), b"arm").unwrap();
    let release = crate::test_child::Release(control.join("release"));
    pidfd_send_signal(helper(&ram), Signal::KILL).unwrap();
    wait_contents(&control.join("entered"), b"ready");
    assert_configuration_responsive(&service);
    fs::write(small.join("during-retirement"), b"sync while unmount waits").unwrap();
    wait_contents(
        &fixture.temp.path().join("small/during-retirement"),
        b"sync while unmount waits",
    );
    let retained = status(&service)
        .ram
        .into_iter()
        .find(|session| session.id == ram.id)
        .unwrap();
    assert!(!retained.browsable());
    assert_eq!(retained.last_flushed, ram.last_flushed);
    let conflicting = accept(
        &service,
        DriveRequest::FlushRam {
            session: ram.id.clone(),
        },
    );
    assert_unfinished(&service, &conflicting);
    let closing = shutdown_while_held(&service);
    drop(release);
    finish_held_shutdown(closing);
    assert_eq!(
        wait_operation(&service, &conflicting, |op| op.finished.is_some()).state,
        "cancelled"
    );
    assert!(crate::ram::open(ram.backing.as_ref().unwrap()).is_ok());
    fs::remove_file(control.join("armed")).unwrap();
    let restarted = fixture.start_configured(config(), None, fixture.image_authority());
    let recovered = wait_ram(&restarted, &ram.id, RamSession::browsable);
    assert_eq!(recovered.last_flushed, ram.last_flushed);
    assert_eq!(
        fs::read(recovered.path.join("acknowledged")).unwrap(),
        b"retained RAM edit"
    );
    discard_ram(&restarted, &recovered);
    restarted.shutdown().unwrap();
}
