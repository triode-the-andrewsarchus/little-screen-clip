//! A transparent Wayland buffer can still have an opaque compositor-drawn
//! background. On Niri, park only our popup off the visible workspace while
//! copying the screen. Keep all compositor IPC off the UI thread.
use super::{NiriResponse, niri_request, workbench_window};
use serde::Deserialize;
use serde_json::json;
use std::{thread, time::Duration};

#[derive(Deserialize)]
pub(super) struct Workspace {
    id: u64,
    output: Option<String>,
    is_active: bool,
    is_focused: bool,
    active_window_id: Option<u64>,
}
fn spare(workspaces: &[Workspace], home: u64) -> Option<u64> {
    let output = workspaces
        .iter()
        .find(|w| w.id == home && w.is_active)?
        .output
        .as_ref()?;
    workspaces
        .iter()
        .find(|w| !w.is_active && w.output.as_ref() == Some(output) && w.active_window_id.is_none())
        .map(|w| w.id)
}

fn workspaces() -> Result<Vec<Workspace>, String> {
    match niri_request(&json!("Workspaces"), 1024 * 1024)? {
        NiriResponse::Workspaces(list) => Ok(list),
        _ => Err("Missing Niri workspace list".into()),
    }
}

fn focus_if_current(window: u64, home: u64) {
    if workspaces().is_ok_and(|ws| ws.iter().any(|w| w.id == home && w.is_focused)) {
        super::niri_action("FocusWindow", window);
    }
}

// Closing a fullscreen overlay can return keyboard focus to the tiled
// window below our floating popup. Let the compositor retire the overlay first.
pub(crate) fn refocus_after_overlay() {
    if !super::has_env("NIRI_SOCKET") {
        return;
    }
    thread::spawn(|| {
        for _ in 0..10 {
            thread::sleep(Duration::from_millis(25));
            let Ok(NiriResponse::Windows(windows)) = niri_request(&json!("Windows"), 1024 * 1024)
            else {
                return;
            };
            let pid = Some(std::process::id());
            if windows
                .iter()
                .any(|w| w.pid == pid && w.app_id.as_deref() == Some("little-clip-art"))
            {
                continue;
            }
            if let Some(popup) = workbench_window(windows, pid, None)
                && let Some(home) = popup.workspace_id
            {
                focus_if_current(popup.id, home);
            }
            return;
        }
    });
}

struct HiddenPopup {
    window: u64,
    home: u64,
    focused: bool,
}
impl HiddenPopup {
    fn move_to(&self, workspace: u64) -> Result<(), String> {
        let request = json!({"Action":{"MoveWindowToWorkspace":{
            "window_id":self.window,"reference":{"Id":workspace},"focus":false
        }}});
        match niri_request(&request, 4096)? {
            NiriResponse::Handled => Ok(()),
            _ => Err("Unexpected response moving the workbench".into()),
        }
    }
}
impl Drop for HiddenPopup {
    fn drop(&mut self) {
        // Returning to a workspace by ID is idempotent, including after a lost reply.
        for _ in 0..3 {
            if self.move_to(self.home).is_ok() {
                // Wayland cannot restore focus through winit. Never switch the
                // user back if they left for another output or workspace.
                if self.focused {
                    focus_if_current(self.window, self.home);
                }
                return;
            }
            thread::sleep(Duration::from_millis(40));
        }
        tracing::error!("Could not return the workbench to its original workspace");
    }
}

// A stalled Wayland read must not strand the popup on a hidden workspace.
// The scope joins the restorer before publishing any captured image.
pub(crate) fn while_hidden<T>(
    timeout: Duration,
    capture: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let Some(popup) = hide_for_capture()? else {
        return capture();
    };
    thread::scope(|scope| {
        let (done, wait) = std::sync::mpsc::channel::<()>();
        scope.spawn(move || {
            let _ = wait.recv_timeout(timeout);
            drop(popup);
        });
        let result = capture();
        drop(done);
        result
    })
}

fn hide_for_capture() -> Result<Option<HiddenPopup>, String> {
    if !super::has_env("NIRI_SOCKET") {
        return Ok(None);
    }
    // A nested compositor can inherit NIRI_SOCKET without owning our popup.
    let Ok(NiriResponse::Windows(windows)) = niri_request(&json!("Windows"), 1024 * 1024) else {
        return Ok(None);
    };
    let Some(popup) = workbench_window(windows, Some(std::process::id()), None) else {
        return Ok(None);
    };
    let home = popup
        .workspace_id
        .ok_or("Workbench workspace unavailable")?;
    let workspaces = workspaces()?;
    let away = spare(&workspaces, home)
        .ok_or("No empty background workspace available for screen capture")?;
    let guard = HiddenPopup {
        window: popup.id,
        focused: workspaces
            .iter()
            .any(|w| w.is_focused && w.active_window_id == Some(popup.id)),
        home,
    };
    guard.move_to(away)?;
    Ok(Some(guard))
}

#[test]
fn only_parks_on_an_unused_hidden_workspace_of_the_same_output() {
    let workspace = |id, output: &str, is_active, active_window_id| Workspace {
        id,
        output: Some(output.to_owned()),
        is_active,
        is_focused: is_active,
        active_window_id,
    };
    let list = [
        workspace(1, "DP-1", true, Some(17)),
        workspace(2, "DP-2", false, None),
        workspace(3, "DP-1", false, Some(22)),
        workspace(4, "DP-1", false, None),
    ];
    assert_eq!(spare(&list, 1), Some(4));
    assert_eq!(spare(&list[..3], 1), None);
    assert_eq!(spare(&list, 3), None);
}
