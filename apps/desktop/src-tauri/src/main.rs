#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]
//! A single IPC client drives both the window and the native tray. No SSH ownership here.
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, WindowEvent,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::{mpsc, oneshot};
use tunnelx_core::State;
use tunnelx_ipc::{self as ipc, Command, Snapshot};

#[cfg(windows)]
mod windows;

type ResultView = Result<Snapshot, String>;
struct Request {
    command: Command,
    reconnect: bool,
    response: Option<oneshot::Sender<ResultView>>,
}
impl Request {
    // A delayed webview mount is just a read. Only the first native snapshot
    // and the user's reconnect action may activate the Windows login daemon.
    fn may_launch(&self, initial: &mut bool) -> bool {
        self.command == Command::Desktop && (std::mem::take(initial) || self.reconnect)
    }
}

struct Client {
    sender: mpsc::Sender<Request>,
    notifications: AtomicBool,
}

#[tauri::command]
async fn dispatch(
    client: tauri::State<'_, Client>,
    command: Command,
    reconnect: bool,
) -> ResultView {
    let (tx, rx) = oneshot::channel();
    client
        .sender
        .try_send(Request {
            command,
            reconnect,
            response: Some(tx),
        })
        .map_err(|_| "BUSY")?;
    rx.await.map_err(|_| "OFFLINE")?
}

#[tauri::command]
fn notifications(client: tauri::State<'_, Client>, enabled: bool) {
    client.notifications.store(enabled, Ordering::Relaxed);
}

#[tauri::command]
fn quit_gui(app: AppHandle) {
    app.exit(0)
}

fn open(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main")
        && window
            .show()
            .and_then(|_| window.unminimize())
            .and_then(|_| window.set_focus())
            .is_err()
    {
        eprintln!("Unable to restore TunnelX window");
    }
}

fn action(id: &str) -> Option<Command> {
    match id {
        "start-all" => Some(Command::StartAll),
        "stop-all" => Some(Command::StopAll),
        _ => match id.split_once(':') {
            Some(("start", id)) => Some(Command::Start(id.into())),
            Some(("stop", id)) => Some(Command::Stop(id.into())),
            _ => None,
        },
    }
}
fn on_menu(app: &AppHandle, event: tauri::menu::MenuEvent) {
    match event.id().as_ref() {
        "show" => open(app),
        "quit" => app.exit(0),
        id => {
            if let Some(command) = action(id)
                && app
                    .state::<Client>()
                    .sender
                    .try_send(Request {
                        command,
                        reconnect: false,
                        response: None,
                    })
                    .is_err()
            {
                open(app);
                let _ = app.emit("tray-error", "BUSY");
            }
        }
    }
}

#[derive(Default, PartialEq, Eq)]
struct TrayState {
    online: bool,
    running: usize,
    tunnels: Vec<(String, State, bool)>,
}
impl TrayState {
    fn from_view(view: &Snapshot) -> Self {
        Self {
            online: true,
            running: view
                .tunnels
                .iter()
                .filter(|s| s.state == State::Running)
                .count(),
            tunnels: view
                .tunnels
                .iter()
                .map(|s| {
                    let enabled = view
                        .desktop
                        .as_ref()
                        .and_then(|d| d.document.tunnels.get(&s.id))
                        .is_some_and(|r| r.enabled());
                    (s.id.clone(), s.state, enabled)
                })
                .collect(),
        }
    }
    fn menu(&self, app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
        let menu = Menu::new(app)?;
        let item = |id: &str, text: &str, enabled: bool| {
            MenuItem::with_id(app, id, text, enabled, None::<&str>)
        };
        menu.append(&item("show", "打开 TunnelX", true)?)?;
        let title = if self.online {
            format!(
                "后台服务在线 · {} / {} 运行中",
                self.running,
                self.tunnels.len()
            )
        } else {
            "后台服务未连接".into()
        };
        menu.append(&item("status", &title, false)?)?;
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        let list = Submenu::new(app, "隧道控制", !self.tunnels.is_empty())?;
        let mut can_start = false;
        let mut can_stop = false;
        for (id, state, enabled) in &self.tunnels {
            let start = matches!(state, State::Stopped | State::Failed);
            let (verb, label) = if start {
                ("start", "启动")
            } else {
                ("stop", "停止")
            };
            can_start |= start && *enabled;
            can_stop |= !start;
            list.append(&item(
                &format!("{verb}:{id}"),
                &format!("{label}  {id}"),
                *enabled,
            )?)?;
        }
        menu.append(&list)?;
        menu.append(&item("start-all", "全部启动", can_start)?)?;
        menu.append(&item("stop-all", "全部停止", can_stop)?)?;
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        menu.append(&item("quit", "退出界面（保留隧道）", true)?)?;
        Ok(menu)
    }
}

async fn request(socket: &std::path::Path, command: Command, _may_launch: bool) -> ResultView {
    let exchange = async {
        #[cfg(windows)]
        if command == Command::Desktop && std::env::var_os("TUNNELX_SOCKET").is_none() {
            return windows::desktop(socket, _may_launch).await;
        }
        ipc::call(socket, command).await
    };
    tokio::time::timeout(Duration::from_secs(5), exchange)
        .await
        .map_err(|_| "OFFLINE")?
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::PermissionDenied => "ACCESS_DENIED".into(),
            std::io::ErrorKind::Other => err.to_string(),
            _ => "OFFLINE".into(),
        })
}

// Serializing calls also orders snapshots across menu clicks and window actions.
async fn drive(app: AppHandle, mut queue: mpsc::Receiver<Request>, socket: PathBuf) {
    let mut old = TrayState::default();
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    // The first tick is immediate, even if WebView2 is still initializing.
    let mut initial = true;
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let pending = tokio::select! {
            _ = tick.tick() => Request { command: Command::Desktop, reconnect: false, response: None },
            message = queue.recv() => match message {
                Some(request) => request,
                None => return,
            },
        };
        let may_launch = pending.may_launch(&mut initial);
        let mut result = request(&socket, pending.command, may_launch).await;
        if matches!(&result, Ok(s) if s.desktop.is_none()) {
            result = request(&socket, Command::Desktop, false).await;
        }
        let next = match &result {
            Ok(snapshot) => {
                let _ = app.emit("desktop-snapshot", snapshot);
                TrayState::from_view(snapshot)
            }
            Err(reason)
                if matches!(
                    reason.as_str(),
                    "OFFLINE"
                        | "WINDOWS_OFFLINE"
                        | "ACCESS_DENIED"
                        | "Method not found"
                        | "Incompatible API version"
                ) =>
            {
                let _ = app.emit("desktop-offline", reason);
                TrayState::default()
            }
            Err(reason) => {
                if pending.response.is_none() {
                    open(&app);
                    let _ = app.emit("tray-error", reason);
                }
                reply(pending.response, result);
                continue;
            }
        };
        if next != old {
            if app.state::<Client>().notifications.load(Ordering::Relaxed) && old.online {
                for (id, state, _) in &next.tunnels {
                    if let Some((_, prev, _)) = old.tunnels.iter().find(|(key, _, _)| key == id)
                        && state != prev
                        && matches!(state, State::Failed | State::Reconnecting | State::Running)
                    {
                        let message = match state {
                            State::Running => "正在运行",
                            State::Reconnecting => "正在重连",
                            _ => "启动失败",
                        };
                        if app
                            .notification()
                            .builder()
                            .title("TunnelX")
                            .body(format!("{id} · {message}"))
                            .show()
                            .is_err()
                        {
                            eprintln!("Unable to display notification");
                        }
                    }
                }
            }
            if let Some(icon) = app.tray_by_id("tunnelx") {
                match next.menu(&app).and_then(|m| icon.set_menu(Some(m))) {
                    Ok(()) => old = next,
                    Err(err) => eprintln!("Tray update failed: {err}"),
                }
            }
        }
        reply(pending.response, result);
    }
}
fn reply(sender: Option<oneshot::Sender<ResultView>>, result: ResultView) {
    if let Some(tx) = sender {
        let _ = tx.send(result);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (sender, queue) = mpsc::channel(8);
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| open(app)))
        .plugin(tauri_plugin_notification::init())
        .manage(Client {
            sender,
            notifications: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![dispatch, notifications, quit_gui])
        .setup(|app| {
            let menu = TrayState::default().menu(app.handle())?;
            let icon = app
                .default_window_icon()
                .ok_or("missing application icon")?
                .clone();
            TrayIconBuilder::with_id("tunnelx")
                .icon(icon)
                .tooltip("TunnelX")
                .menu(&menu)
                .on_menu_event(on_menu)
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.hide().is_ok()
            {
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())?;
    let socket = ipc::socket_path(std::env::var_os("TUNNELX_SOCKET").map(PathBuf::from));
    let task = tauri::async_runtime::spawn(drive(app.handle().clone(), queue, socket));
    app.run(move |_handle, event| {
        #[cfg(target_os = "macos")]
        if matches!(event, RunEvent::Reopen { .. }) {
            open(_handle)
        }
        if matches!(event, RunEvent::Exit) {
            task.abort()
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_startup_and_explicit_reconnect_are_the_only_launch_requests() {
        let mut initial = true;
        let mut poll = Request {
            command: Command::Desktop,
            reconnect: false,
            response: None,
        };
        assert!(poll.may_launch(&mut initial));
        assert!(!poll.may_launch(&mut initial));
        poll.response = Some(oneshot::channel().0);
        assert!(!poll.may_launch(&mut initial));
        poll.reconnect = true;
        assert!(poll.may_launch(&mut initial));
        poll.command = Command::StopAll;
        assert!(!poll.may_launch(&mut initial));
    }

    #[test]
    fn exit_and_show_do_not_send_lifecycle_commands() {
        assert_eq!(action("quit"), None);
        assert_eq!(action("show"), None);
        assert_eq!(action("start:db"), Some(Command::Start("db".into())));
        assert_eq!(action("stop:db"), Some(Command::Stop("db".into())));
        assert_eq!(action("stop-all"), Some(Command::StopAll));
    }
}
