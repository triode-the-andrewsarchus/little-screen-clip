#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "Process fixtures run subprocesses and test the production runner independently"
    )
)]
//! Command-line control utility for Little Screen Clip daemon (`clipctl`).
//!
//! Provides CLI commands to inspect slots, push text, swap cards, run transformations,
//! execute pipeline recipes, and simulate capture/paste actions.

mod copy;
mod drives;

use clap::{Parser, Subcommand};
use colored::*;
use little_clip_core::ipc::{IpcRequest, IpcResponse, MAX_IPC_REQUEST_BYTES, RuntimeDirectory};
use little_clip_core::{
    HandSide, SlotId, copy_bytes_to_system_clipboard, copy_text_to_system_clipboard,
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

const IPC_IO_TIMEOUT: Duration = Duration::from_secs(30);
const IPC_OPERATION_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_IPC_RESPONSE_BYTES: u64 = 64 * 1024 * 1024;

/// Top-level CLI arguments parser for `clipctl`.
#[derive(Parser)]
#[command(name = "clipctl", about = "Control Little Screen Clip daemon")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

/// Available CLI subcommands for controlling daemon state and operations.
#[derive(Subcommand)]
enum Commands {
    /// Manage portable drives, RAM copies, backups, folder sync and offline catalogs
    Drives {
        /// Reuse this identity when retrying the same operation after a lost reply
        #[arg(long, global = true)]
        request_id: Option<uuid::Uuid>,
        #[command(subcommand)]
        action: drives::DriveCommand,
    },
    /// Show current slots state across both hands and stacks
    Status,
    /// Push text to a hand (left or right, defaults to left)
    Push {
        text: String,
        #[arg(long, default_value = "left")]
        hand: String,
    },
    /// Swap two slots (e.g. "left" and "right", or "lh" and "l1")
    Swap { a: String, b: String },
    /// Undo last Left Hand operation
    Undo,
    /// Clear a slot
    Clear { slot: String },
    /// Execute an operation on the Left Hand or on explicitly selected slots
    Op {
        name: String,
        /// Secondary operand when the Left Hand is the primary operand
        #[arg(short, long, value_parser = parse_slot_str, conflicts_with = "slots")]
        slot: Option<SlotId>,
        /// Comma-separated input slots, in the order the operation should use them
        #[arg(long, value_delimiter = ',', value_parser = parse_slot_str)]
        slots: Vec<SlotId>,
        #[arg(long)]
        sep: Option<String>,
    },
    /// Manage and run visual pipeline recipes
    Recipe {
        #[command(subcommand)]
        action: RecipeAction,
    },
    /// Re-run or inspect the last executed operation or recipe
    Last {
        /// Show the recorded action without running it
        #[arg(long, conflicts_with = "prompt")]
        show: bool,
        /// Optional prompt text to pass when re-running the action
        #[arg(short, long)]
        prompt: Option<String>,
    },
    /// Inspect and configure automatic clipboard actions
    AutoActions {
        #[command(subcommand)]
        action: AutoActionCommand,
    },
    /// Force screen redraw
    Refresh,
    /// Reload configuration file and re-render screen
    Reload,
    /// Capture currently selected text/item from active window to a hand (defaults to right)
    Copy {
        #[arg(long, default_value = "right")]
        hand: String,
        /// Do not restore the OS clipboard to Left Hand afterwards
        #[arg(long)]
        no_restore: bool,
    },
    /// Paste content from a hand slot into the active window (defaults to right)
    Paste {
        #[arg(long, default_value = "right")]
        hand: String,
    },
    /// Blank/turn off the screen display for screen-saver or lock
    Lock,
    /// Restore the screen display upon unlock
    Unlock,
    /// Check whether the screen display is currently blanked/locked
    IsLocked,
    /// Capture a temporary WAV snapshot of the rolling system audio buffer
    RollingAudio,
}

/// Subcommands for inspecting and executing pipeline recipes.
#[derive(Subcommand)]
enum RecipeAction {
    /// List all discovered recipes
    List,
    /// Run a recipe by name
    Run { name: String },
}

/// Subcommands for the daemon's automatic clipboard actions.
#[derive(Subcommand)]
enum AutoActionCommand {
    /// List available actions and their current settings
    List,
    /// Enable or disable one action
    Set {
        key: String,
        #[arg(action = clap::ArgAction::Set)]
        enabled: bool,
    },
}

/// Sends a bounded JSON request and waits for the daemon's response.
async fn send_ipc_req(
    writer: &mut OwnedWriteHalf,
    reader: &mut BufReader<OwnedReadHalf>,
    request: &IpcRequest,
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    let bytes = little_clip_core::ipc::transport::encode_request(request, MAX_IPC_REQUEST_BYTES)?;
    tokio::time::timeout(IPC_IO_TIMEOUT, writer.write_all(&bytes))
        .await
        .map_err(|_| "Timed out sending IPC request")??;

    let response_timeout = match request {
        IpcRequest::ExecuteOp { .. }
        | IpcRequest::ExecuteRecipe { .. }
        | IpcRequest::ExecuteRecipeWithPrompt { .. }
        | IpcRequest::ExecuteLastAction { .. } => IPC_OPERATION_TIMEOUT,
        _ => IPC_IO_TIMEOUT,
    };
    tokio::time::timeout(
        response_timeout,
        read_ipc_response(reader, MAX_IPC_RESPONSE_BYTES),
    )
    .await
    .map_err(|_| "Timed out waiting for the daemon. The request may still complete.")?
}

async fn read_ipc_response(
    reader: &mut (impl tokio::io::AsyncBufRead + Unpin),
    limit: u64,
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_until(b'\n', &mut bytes).await?;
    little_clip_core::ipc::transport::decode_response(&bytes, limit)
}

async fn copy_item_to_os_clipboard(
    item: little_clip_core::ClipItem,
) -> Result<(), Box<dyn std::error::Error>> {
    tokio::task::spawn_blocking(move || {
        if let Some(text) = item.to_clipboard_text() {
            copy_text_to_system_clipboard(&text)
        } else if let little_clip_core::ClipPayload::Image { bytes, mime, .. } = item.payload {
            copy_bytes_to_system_clipboard(&bytes, &mime)
        } else {
            Err(little_clip_core::ClipboardError::Failed(
                "Selected item has no clipboard representation".into(),
            ))
        }
    })
    .await??;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if little_clip_core::notebook::run_worker_cli() {
        return Ok(());
    }
    run_cli()
}

fn check_daemon_pid(stream: &UnixStream, expected: i32) -> std::io::Result<()> {
    let peer = stream.peer_cred()?;
    if peer.pid() != Some(expected) {
        return Err(std::io::Error::other(format!(
            "Daemon socket is not owned by the expected process (PID {expected})"
        )));
    }
    Ok(())
}

#[tokio::main]
async fn run_cli() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let sock_path = get_socket_path();

    let connect = async {
        let runtime = RuntimeDirectory::open()?;
        UnixStream::connect(runtime.socket_path()).await
    };
    let stream = match tokio::time::timeout(IPC_IO_TIMEOUT, connect)
        .await
        .map_err(|_| "Timed out connecting to daemon")?
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!(
                "{}: Cannot connect to daemon at {}: {}",
                "Error".red().bold(),
                sock_path.display(),
                e
            );
            eprintln!("Is {} running?", "little-clipd".yellow().bold());
            std::process::exit(1);
        }
    };

    if let Ok(expected) = std::env::var("LITTLE_CLIP_EXPECT_DAEMON_PID") {
        check_daemon_pid(&stream, expected.parse()?)?;
    }
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);

    let request = match cli.command {
        Commands::Copy { hand, no_restore } => {
            let hand_side = if hand.to_lowercase().starts_with('l') {
                HandSide::Left
            } else {
                HandSide::Right
            };

            copy::copy_to_hand(&mut writer, &mut reader, hand_side, !no_restore).await?;
            return Ok(());
        }
        Commands::Paste { hand } => {
            let slot = if hand.to_lowercase().starts_with('l') {
                SlotId::LeftHand
            } else {
                SlotId::RightHand
            };

            let get_req = IpcRequest::GetSlotItem(slot);
            let resp = send_ipc_req(&mut writer, &mut reader, &get_req).await?;
            if let IpcResponse::SlotItem(Some(item)) = resp {
                copy_item_to_os_clipboard(item).await?;

                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                let pasted = tokio::task::spawn_blocking(|| {
                    little_clip_core::send_clipboard_shortcut(
                        little_clip_core::ClipboardShortcutAction::Paste,
                        true,
                    )
                })
                .await?;

                if slot == SlotId::RightHand {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    let left_req = IpcRequest::GetSlotItem(SlotId::LeftHand);
                    if let Ok(IpcResponse::SlotItem(Some(left_item))) =
                        send_ipc_req(&mut writer, &mut reader, &left_req).await
                        && let Err(error) = copy_item_to_os_clipboard(left_item).await
                    {
                        eprintln!("Could not restore the desktop clipboard: {error}");
                    }
                }

                pasted?;
                println!("{}: Pasted from {}", "Success".green().bold(), slot.label());
                return Ok(());
            } else {
                println!("{}: {} is empty.", "Warning".yellow().bold(), slot.label());
                return Ok(());
            }
        }
        Commands::Drives { action, request_id } => {
            let request = action.request();
            if request_id.is_some() && !request.is_operation() {
                return Err("--request-id applies only to retained drive operations".into());
            }
            IpcRequest::drive(request, request_id.unwrap_or_else(uuid::Uuid::new_v4))
        }
        Commands::Status => IpcRequest::GetState,
        Commands::Push { text, hand } => {
            let hand_side = if hand.to_lowercase().starts_with('r') {
                HandSide::Right
            } else {
                HandSide::Left
            };
            IpcRequest::PushText {
                text,
                hand: hand_side,
            }
        }
        Commands::Swap { a, b } => {
            let slot_a = parse_slot_str(&a)?;
            let slot_b = parse_slot_str(&b)?;
            IpcRequest::SwapSlots(slot_a, slot_b)
        }
        Commands::Undo => IpcRequest::Undo,
        Commands::Clear { slot } => {
            let s = parse_slot_str(&slot)?;
            IpcRequest::Clear(s)
        }
        Commands::Op {
            name,
            slot,
            slots,
            sep,
        } => IpcRequest::ExecuteOp {
            op_name: name,
            secondary_slot: slot,
            selected_slots: (!slots.is_empty()).then_some(slots),
            separator: sep,
        },
        Commands::Recipe { action } => match action {
            RecipeAction::List => IpcRequest::ListRecipes,
            RecipeAction::Run { name } => IpcRequest::ExecuteRecipe { recipe_name: name },
        },
        Commands::Last { show: true, .. } => IpcRequest::GetLastAction,
        Commands::Last { prompt, .. } => IpcRequest::ExecuteLastAction {
            prompt_text: prompt,
        },
        Commands::AutoActions { action } => match action {
            AutoActionCommand::List => IpcRequest::GetAutoActions,
            AutoActionCommand::Set { key, enabled } => IpcRequest::SetAutoAction { key, enabled },
        },
        Commands::Refresh => IpcRequest::ForceRefreshDisplay,
        Commands::Reload => IpcRequest::ReloadConfig,
        Commands::Lock => IpcRequest::Lock,
        Commands::Unlock => IpcRequest::Unlock,
        Commands::IsLocked => IpcRequest::GetLockStatus,
        Commands::RollingAudio => IpcRequest::GetRollingAudio,
    };

    let resp = send_ipc_req(&mut writer, &mut reader, &request).await.map_err(|error| {
        match &request {
            IpcRequest::SubmitDrive { request_id, .. } => format!("Drive admission reply unavailable: {error}. Retry the same command with --request-id {request_id}; inspect its status before starting new work"),
            _ => error.to_string(),
        }
    })?;
    match resp {
        IpcResponse::Drives(reply) => println!("{}", serde_json::to_string_pretty(&reply)?),
        IpcResponse::State(mgr) => {
            println!("{}", "=== LITTLE SCREEN CLIP SLOTS ===".cyan().bold());
            print_slot(SlotId::Undo, mgr.get(SlotId::Undo));
            print_slot(SlotId::LeftHand, mgr.get(SlotId::LeftHand));
            print_slot(SlotId::LeftPrior1, mgr.get(SlotId::LeftPrior1));
            print_slot(SlotId::LeftPrior2, mgr.get(SlotId::LeftPrior2));
            print_slot(SlotId::LeftPrior3, mgr.get(SlotId::LeftPrior3));
            print_slot(SlotId::RightPrior2, mgr.get(SlotId::RightPrior2));
            print_slot(SlotId::RightPrior1, mgr.get(SlotId::RightPrior1));
            print_slot(SlotId::RightHand, mgr.get(SlotId::RightHand));
        }
        IpcResponse::StateSummary(_) => {
            eprintln!("Received a polling-only state summary where full state was expected.");
            std::process::exit(1);
        }
        IpcResponse::RecipeList(recipes) => {
            println!("{}", "=== LITTLE SCREEN CLIP RECIPES ===".cyan().bold());
            if recipes.is_empty() {
                println!("  No recipes found in ~/.config/little-screen-clip/recipes/");
            } else {
                for r in recipes {
                    println!("  {} {}", "*".magenta(), r.bold());
                }
            }
        }
        IpcResponse::LastAction(action) => match action {
            Some(little_clip_core::ipc::LastAction::Op { op_name, .. }) => {
                println!("Last action was operation: {}", op_name.bold());
            }
            Some(little_clip_core::ipc::LastAction::Recipe { recipe_name }) => {
                println!("Last action was recipe: {}", recipe_name.bold());
            }
            None => {
                println!("No prior action recorded.");
            }
        },
        IpcResponse::NeedsPrompt { message, .. } => {
            println!("{}: {}", "Prompt Required".yellow().bold(), message);
        }
        IpcResponse::ClipboardRoute { status, .. } => println!("Clipboard route: {status:?}"),
        IpcResponse::Success { message } => {
            println!("{}: {}", "Success".green().bold(), message);
        }
        IpcResponse::OpResult { item } => {
            println!("{}: Transformed -> {}", "Result".green().bold(), item.title);
            println!("  Subtitle: {}", item.subtitle.dimmed());
        }
        IpcResponse::PipelineExecuted {
            node_previews,
            output_title,
            duration_ms,
        } => {
            println!(
                "{} in {}ms{}",
                "Pipeline executed".green().bold(),
                duration_ms,
                output_title
                    .as_deref()
                    .map(|title| format!("; output: {title}"))
                    .unwrap_or_default()
            );
            if !node_previews.is_empty() {
                println!("  Node previews:");
                let mut previews: Vec<_> = node_previews.into_iter().collect();
                previews.sort_unstable_by_key(|(id, _)| *id);
                for (id, preview) in previews {
                    let truncated = preview.chars().count() > 120;
                    let preview = preview.chars().take(120).collect::<String>();
                    println!(
                        "    {}: {}{}",
                        id,
                        preview,
                        if truncated { "…" } else { "" }
                    );
                }
            }
        }
        IpcResponse::LockStatus(locked) => {
            if locked {
                println!("{}", "LOCKED (Screen blanked)".yellow().bold());
            } else {
                println!("{}", "UNLOCKED (Screen active)".green().bold());
            }
        }
        IpcResponse::RollingAudio {
            path,
            duration_secs,
            sample_rate,
            channels,
        } => {
            println!(
                "{}: {:.2}s ({}Hz, {}ch) -> {}",
                "Rolling Audio Snapshot".cyan().bold(),
                duration_secs,
                sample_rate,
                channels,
                path.display()
            );
        }
        IpcResponse::SlotItem(item) => {
            if let Some(i) = item {
                println!("Item: {} ({})", i.title.bold(), i.subtitle.dimmed());
            } else {
                println!("<EMPTY>");
            }
        }
        IpcResponse::AutoActions(actions) => {
            println!("{}", "=== AUTO-ACTIONS ===".cyan().bold());
            for (k, v) in actions {
                let st = if v {
                    "ENABLED".green().bold()
                } else {
                    "DISABLED".yellow()
                };
                println!("  {} : {}", k.bold(), st);
            }
        }
        IpcResponse::Capabilities { .. } => return Err("Unexpected daemon capabilities".into()),
        IpcResponse::ScenePreviews(_) => return Err("Unexpected scene preview response".into()),
        IpcResponse::Error { error } => {
            eprintln!("{}: {}", "Error".red().bold(), error);
            std::process::exit(1);
        }
    }

    Ok(())
}

/// Prints a formatted status line for a single slot and its contents.
fn print_slot(slot: SlotId, item: Option<&little_clip_core::ClipItem>) {
    let lbl_str = match slot {
        SlotId::Undo => format!("[{:^10}]", slot.label()).bold().yellow(),
        SlotId::LeftHand => format!("[{:^10}]", slot.label()).bold().bright_magenta(),
        SlotId::LeftPrior1 | SlotId::LeftPrior2 | SlotId::LeftPrior3 => {
            format!("[{:^10}]", slot.label()).bold().bright_cyan()
        }
        SlotId::RightPrior2 | SlotId::RightPrior1 => {
            format!("[{:^10}]", slot.label()).bold().bright_blue()
        }
        SlotId::RightHand => format!("[{:^10}]", slot.label()).bold().bright_green(),
    };

    if let Some(item) = item {
        println!(
            "{} {} ({})",
            lbl_str,
            item.title.bold(),
            item.subtitle.dimmed()
        );
    } else {
        println!("{} {}", lbl_str, "<EMPTY>".dimmed());
    }
}

/// Parses user slot name input loosely into a [`SlotId`].
fn parse_slot_str(s: &str) -> Result<SlotId, String> {
    SlotId::from_str_loose(s).ok_or_else(|| {
        format!(
            "Invalid slot identifier: '{}'. Expected 'undo', 'left', 'l1', 'l2', 'l3', 'r2', 'r1', 'right'",
            s
        )
    })
}

/// Returns the active daemon Unix socket path (`$XDG_RUNTIME_DIR/little-screen-clip.sock`).
use little_clip_core::ipc::socket_path as get_socket_path;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn startup_probe_requires_the_socket_peer_to_match_the_daemon_pid() {
        let (client, _server) = UnixStream::pair().unwrap();
        let daemon_pid = i32::try_from(std::process::id()).unwrap();
        assert!(check_daemon_pid(&client, daemon_pid).is_ok());
        assert!(check_daemon_pid(&client, daemon_pid + 1).is_err());
    }

    #[test]
    fn get_policy_reads_an_exact_folder_without_submitting_a_mutation() {
        for (args, expected) in [
            (vec!["clipctl", "drives", "get-policy", "part:owned"], ""),
            (
                vec!["clipctl", "drives", "get-policy", "part:owned", "folder"],
                "folder",
            ),
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            let Commands::Drives { action, .. } = cli.command else {
                panic!("expected drives");
            };
            let envelope = IpcRequest::drive(action.request(), uuid::Uuid::new_v4());
            assert!(
                matches!(envelope, IpcRequest::Drives(little_clip_core::drives::DriveRequest::GetRule { relative, .. }) if relative == std::path::Path::new(expected))
            );
        }
    }

    #[test]
    fn catalog_cli_keeps_defaults_and_sends_only_explicit_overrides() {
        use little_clip_core::drives::{CatalogLimitOverrides, DriveRequest};
        for (flags, explicit) in [
            (vec![], false),
            (
                vec!["--max-entries", "1000000", "--max-bytes", "1073741824"],
                true,
            ),
        ] {
            let cli = Cli::try_parse_from(
                [vec!["clipctl", "drives", "catalog", "part:owned"], flags].concat(),
            )
            .unwrap();
            let Commands::Drives { action, .. } = cli.command else {
                panic!("expected drives")
            };
            match action.request() {
                DriveRequest::Catalog { drive } => {
                    assert!(!explicit);
                    assert_eq!(drive, "part:owned");
                }
                DriveRequest::CatalogWithLimits { drive, limits } => {
                    assert!(explicit);
                    assert_eq!(drive, "part:owned");
                    assert_eq!(
                        limits,
                        CatalogLimitOverrides {
                            entries: Some(1_000_000),
                            bytes: Some(1_073_741_824),
                            ..Default::default()
                        }
                    );
                }
                _ => panic!("expected catalog request"),
            }
        }
    }

    #[test]
    fn whole_partition_pair_and_policy_commands_accept_omitted_subtrees() {
        for args in [
            vec!["clipctl", "drives", "pair", "part:owned", "/owned/local"],
            vec![
                "clipctl",
                "drives",
                "policy",
                "part:owned",
                "--catalog",
                "false",
                "--index",
                "true",
            ],
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            let Commands::Drives { action, .. } = cli.command else {
                panic!("expected drives");
            };
            match action.request() {
                little_clip_core::drives::DriveRequest::Pair { relative, .. }
                | little_clip_core::drives::DriveRequest::Rule { relative, .. } => {
                    assert!(relative.as_os_str().is_empty())
                }
                _ => panic!("expected pair or policy"),
            }
        }
        assert!(
            Cli::try_parse_from([
                "clipctl",
                "drives",
                "policy",
                "part:owned",
                "--index",
                "false"
            ])
            .is_err()
        );
        assert!(
            Cli::try_parse_from([
                "clipctl",
                "drives",
                "policy",
                "part:owned",
                "--catalog",
                "true"
            ])
            .is_err()
        );
    }

    #[test]
    fn drive_request_identity_can_be_reused_before_or_after_the_operation_subcommand() {
        let id = uuid::Uuid::new_v4();
        let text = id.to_string();
        for args in [
            vec![
                "clipctl",
                "drives",
                "--request-id",
                &text,
                "backup",
                "part:owned",
            ],
            vec![
                "clipctl",
                "drives",
                "backup",
                "part:owned",
                "--request-id",
                &text,
            ],
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            let Commands::Drives {
                request_id: Some(restored),
                action,
            } = cli.command
            else {
                panic!("expected identified drive command")
            };
            assert_eq!(restored, id);
            assert!(
                matches!(IpcRequest::drive(action.request(), restored), IpcRequest::SubmitDrive { request_id, .. } if request_id == id)
            );
        }
        assert!(
            Cli::try_parse_from([
                "clipctl",
                "drives",
                "backup",
                "part:owned",
                "--request-id",
                "invalid"
            ])
            .is_err()
        );
    }

    #[test]
    fn op_accepts_ordered_slots_and_rejects_ambiguous_operands() {
        let cli =
            Cli::try_parse_from(["clipctl", "op", "concat", "--slots", "l3,right,left"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Op { slot: None, slots, .. }
                if slots == [SlotId::LeftPrior3, SlotId::RightHand, SlotId::LeftHand]
        ));
        assert!(
            Cli::try_parse_from([
                "clipctl", "op", "concat", "--slot", "right", "--slots", "left,l1",
            ])
            .is_err()
        );
        assert!(
            Cli::try_parse_from(["clipctl", "op", "concat", "--slots", "left,unknown"]).is_err()
        );
    }

    #[tokio::test]
    async fn ipc_request_rejects_oversized_escaped_text_before_writing() {
        let (client, server) = UnixStream::pair().unwrap();
        let (reader, mut writer) = client.into_split();
        // The text itself fits, but JSON escaping expands each control character.
        let request = IpcRequest::PushText {
            text: "\0".repeat(MAX_IPC_REQUEST_BYTES / 4),
            hand: HandSide::Right,
        };
        let error = send_ipc_req(&mut writer, &mut BufReader::new(reader), &request)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("IPC request exceeds"));
        assert_eq!(
            server.try_read(&mut [0]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[tokio::test]
    async fn ipc_response_enforces_its_limit_and_preserves_following_lines() {
        let mut reader = BufReader::new(&b"{\"LockStatus\":true}\n{\"LockStatus\":false}\n"[..]);
        assert!(matches!(
            read_ipc_response(&mut reader, 20).await.unwrap(),
            IpcResponse::LockStatus(true)
        ));
        assert!(matches!(
            read_ipc_response(&mut reader, 21).await.unwrap(),
            IpcResponse::LockStatus(false)
        ));
        let mut reader = BufReader::new(&b"too much text"[..]);
        let error = read_ipc_response(&mut reader, 4).await.unwrap_err();
        assert!(error.to_string().contains("Daemon response exceeds"));
    }

    #[tokio::test]
    async fn ipc_request_reports_peer_closure_instead_of_silent_success() {
        let (client, server) = UnixStream::pair().unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);
        let peer = tokio::spawn(async move {
            let mut requests = BufReader::new(server).lines();
            let request = requests.next_line().await.unwrap().unwrap();
            assert!(matches!(
                serde_json::from_str::<IpcRequest>(&request).unwrap(),
                IpcRequest::GetState
            ));
        });
        let error = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            send_ipc_req(&mut writer, &mut reader, &IpcRequest::GetState),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("closed connection without responding")
        );
        peer.await.unwrap();
    }

    #[tokio::test]
    async fn clipboard_item_copy_preserves_image_bytes_and_mime_for_paste_and_restore() {
        use std::os::unix::fs::PermissionsExt;
        if let Some(directory) = std::env::var_os("CLIPCTL_TEST_CLIPBOARD") {
            let directory = std::path::PathBuf::from(directory);
            for mime in ["image/png", "image/webp"] {
                let bytes = vec![0, 255, 128, 1, 0];
                copy_item_to_os_clipboard(little_clip_core::ClipItem::from_image(
                    bytes.clone(),
                    1,
                    1,
                    mime,
                ))
                .await
                .unwrap();
                assert_eq!(std::fs::read(directory.join("bytes")).unwrap(), bytes);
                assert_eq!(
                    std::fs::read_to_string(directory.join("mime")).unwrap(),
                    mime
                );
            }
            copy_item_to_os_clipboard(little_clip_core::ClipItem::from_text("restored text"))
                .await
                .unwrap();
            assert_eq!(
                std::fs::read(directory.join("bytes")).unwrap(),
                b"restored text"
            );
            assert_eq!(
                std::fs::read_to_string(directory.join("mime")).unwrap(),
                "text/plain;charset=utf-8"
            );
            return;
        }
        // Only the isolated child sees the fake adapter. No host clipboard or input is touched.
        let directory = tempfile::tempdir().unwrap();
        let adapter = directory.path().join("wl-copy");
        std::fs::write(&adapter, "#!/bin/sh\nprintf '%s' \"$2\" > \"$CLIPCTL_TEST_CLIPBOARD/mime\"\n/bin/cat > \"$CLIPCTL_TEST_CLIPBOARD/bytes\"\n").unwrap();
        std::fs::set_permissions(&adapter, std::fs::Permissions::from_mode(0o700)).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::clipboard_item_copy_preserves_image_bytes_and_mime_for_paste_and_restore",
                "--test-threads=1",
            ])
            .env("CLIPCTL_TEST_CLIPBOARD", directory.path())
            .env("PATH", directory.path())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
