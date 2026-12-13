use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_notification::NotificationExt;

struct Backend(Arc<Mutex<Option<Child>>>);
struct BackendInfo {
    port: u16,
}
struct NotifStore(Mutex<NotificationStateData>);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct NotificationStateData {
    wanted: Option<bool>,
    deliverable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

impl NotificationStateData {
    fn initial() -> Self {
        Self {
            wanted: None,
            deliverable: true,
            reason: None,
        }
    }
}

#[derive(Serialize)]
struct NotifyOutcome {
    delivered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Serialize)]
struct SignInResult {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

// KDE resolves a Wayland window's decoration icon by app_id in the icon
// theme; an AppImage carries no installed theme entry, so plant one on first
// run. The name must match bundle.identifier in tauri.conf.json.
fn install_theme_icon(app: &AppHandle) {
    let resource_dir = app.path().resource_dir().unwrap_or_default();
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut candidates = vec![resource_dir.join("icons/icon.png")];
    let exe = std::env::current_exe().unwrap_or_default();
    if let Some(exe_dir) = exe.parent() {
        candidates.push(exe_dir.join("resources/icons/icon.png"));
    }
    let mut dir = cwd.as_path();
    loop {
        candidates.push(dir.join("src-tauri/icons/icon.png"));
        if let Some(parent) = dir.parent() {
            dir = parent;
        } else {
            break;
        }
    }
    let Some(src) = candidates.into_iter().find(|p| p.exists()) else {
        return;
    };
    let Some(home) = app.path().home_dir().ok() else {
        return;
    };
    let dest_dir = home.join(".local/share/icons/hicolor/512x512/apps");
    if std::fs::create_dir_all(&dest_dir).is_ok() {
        // app_id name for the KWin decoration, desktop-file Icon= name for the panel button.
        for name in ["com.dishylink.app.png", "dishylink.png"] {
            let _ = std::fs::copy(&src, dest_dir.join(name));
        }
    }
    // KWin takes a window's decoration icon from the .desktop entry matching
    // the window class (the binary basename), and an AppImage's bundled entry
    // is not in KSycoca. Plant one entry; Exec is rewritten each launch
    // because the AppImage mount path changes between runs.
    let apps_dir = home.join(".local/share/applications");
    if std::fs::create_dir_all(&apps_dir).is_ok() {
        let exe = std::env::current_exe().unwrap_or_default();
        for (file, class) in [("dishylink.desktop", "dishylink")] {
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName=Dishylink\nExec={}\nIcon=dishylink\nStartupWMClass={}\nCategories=Utility;Network;\nTerminal=false\n",
                exe.display(),
                class
            );
            let _ = std::fs::write(apps_dir.join(file), entry);
        }
    }
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        // A forwarded second-instance launch carries no Wayland activation
        // token, so set_focus alone may not raise the window over the
        // current one; the attention request at least pulses the taskbar.
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
}

fn kill_backend(app: &AppHandle) {
    if let Some(state) = app.try_state::<Backend>() {
        if let Some(mut child) = state.0.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn notif_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .unwrap()
        .join("notifications.json")
}

fn persist_notif(app: &AppHandle, state: &NotificationStateData) {
    if let Ok(text) = serde_json::to_string(state) {
        let _ = std::fs::write(notif_path(app), text);
    }
}

fn push_notif_state(app: &AppHandle, state: &NotificationStateData) {
    let _ = app.emit("dishylink:notification-state", state.clone());
}

#[tauri::command]
fn notification_state(state: State<'_, NotifStore>) -> NotificationStateData {
    state.0.lock().unwrap().clone()
}

#[tauri::command]
fn set_notifications_wanted(
    app: AppHandle,
    state: State<'_, NotifStore>,
    wanted: bool,
) -> NotificationStateData {
    let snapshot = {
        let mut guard = state.0.lock().unwrap();
        guard.wanted = Some(wanted);
        guard.clone()
    };
    persist_notif(&app, &snapshot);
    push_notif_state(&app, &snapshot);
    snapshot
}

#[tauri::command]
fn notify_alert(
    app: AppHandle,
    state: State<'_, NotifStore>,
    title: String,
    body: String,
) -> NotifyOutcome {
    match app
        .notification()
        .builder()
        .title(&title)
        .body(&body)
        .show()
    {
        Ok(()) => {
            let snapshot = {
                let mut guard = state.0.lock().unwrap();
                guard.deliverable = true;
                guard.reason = None;
                guard.clone()
            };
            persist_notif(&app, &snapshot);
            push_notif_state(&app, &snapshot);
            NotifyOutcome {
                delivered: true,
                reason: None,
            }
        }
        Err(_) => {
            let reason = "System notifications are unavailable.".to_string();
            let snapshot = {
                let mut guard = state.0.lock().unwrap();
                guard.deliverable = false;
                guard.reason = Some(reason.clone());
                guard.clone()
            };
            persist_notif(&app, &snapshot);
            push_notif_state(&app, &snapshot);
            NotifyOutcome {
                delivered: false,
                reason: Some(reason),
            }
        }
    }
}

// Minimal HTTP client for the loopback backend: status line plus a crude
// body scan is all the sign-in flow needs. The Origin header is required:
// the backend refuses cloud writes from non-local origins.
fn http_request(port: u16, method: &str, path: &str, body: Option<&str>) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nConnection: close\r\n"
    );
    if let Some(body) = body {
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    request.push_str("\r\n");
    if let Some(body) = body {
        request.push_str(body);
    }
    stream.write_all(request.as_bytes()).ok()?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).ok()?;
    let status: u16 = raw.split_whitespace().nth(1)?.parse().ok()?;
    let text = raw
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or(raw);
    Some((status, text))
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

fn extract_message(body: &str) -> Option<String> {
    let start = body.find("\"message\"")? + "\"message\"".len();
    let rest = &body[start..];
    let quote = rest.find('"')? + 1;
    let mut out = String::new();
    let mut chars = rest[quote..].chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => break,
            },
            _ => out.push(ch),
        }
    }
    None
}

#[tauri::command]
async fn starlink_signin(
    app: AppHandle,
    backend: State<'_, BackendInfo>,
) -> Result<SignInResult, SignInResult> {
    eprintln!("dishylink: starlink_signin invoked");
    let port = backend.port;
    // A session the backend already holds needs no window at all.
    let existing = http_request(port, "GET", "/cloud/account", None).map(|(s, _)| s);
    eprintln!("dishylink: existing session status: {existing:?}");
    if existing == Some(200) {
        return Ok(SignInResult {
            ok: true,
            message: None,
        });
    }
    let window = match app.get_webview_window("starlink-login") {
        Some(existing) => {
            let _ = existing.show();
            let _ = existing.set_focus();
            existing
        }
        None => {
            let url = tauri::Url::parse("https://www.starlink.com/account").unwrap();
            match WebviewWindowBuilder::new(&app, "starlink-login", WebviewUrl::External(url))
                .title("Entrar na Starlink")
                .inner_size(1124.0, 800.0)
                .build()
            {
                Ok(window) => window,
                Err(error) => {
                    eprintln!("dishylink: login window build failed: {error}");
                    return Ok(SignInResult {
                        ok: false,
                        message: Some("Não foi possível abrir a janela de login.".into()),
                    });
                }
            }
        }
    };
    if let Some(icon) = app.default_window_icon() {
        let _ = window.set_icon(icon.clone());
    }
    let mut rejected = 0u32;
    loop {
        tokio::time::sleep(Duration::from_millis(700)).await;
        if app.get_webview_window("starlink-login").is_none() {
            return Ok(SignInResult {
                ok: false,
                message: Some("Sign-in was cancelled.".into()),
            });
        }
        let cookies =
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| window.cookies())) {
                Ok(Ok(cookies)) => cookies,
                Ok(Err(error)) => {
                    eprintln!("dishylink: cookies() failed: {error}");
                    Vec::new()
                }
                Err(payload) => {
                    let detail = payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| payload.downcast_ref::<String>().map(|s| s.as_str()))
                        .unwrap_or("unknown panic");
                    eprintln!("dishylink: cookies() panicked: {detail}");
                    return Ok(SignInResult {
                        ok: false,
                        message: Some(format!("cookies() panicked: {detail}")),
                    });
                }
            };
        let is_starlink =
            |domain: &str| domain == "starlink.com" || domain.ends_with(".starlink.com");
        let has_sso = cookies
            .iter()
            .any(|c| c.name() == "Starlink.Com.Sso" && is_starlink(c.domain().unwrap_or("")));
        if !has_sso {
            continue;
        }
        let cookie_header = cookies
            .iter()
            .filter(|c| is_starlink(c.domain().unwrap_or("")))
            .map(|c| format!("{}={}", c.name(), c.value()))
            .collect::<Vec<_>>()
            .join("; ");
        let payload = format!("{{\"cookie\":\"{}\"}}", json_escape(&cookie_header));
        match http_request(port, "POST", "/cloud/session", Some(&payload)) {
            Some((200, _)) => {
                eprintln!("dishylink: session accepted by the backend");
                let _ = window.close();
                return Ok(SignInResult {
                    ok: true,
                    message: None,
                });
            }
            Some((502, _)) => continue,
            Some((status, resp_body)) => {
                eprintln!("dishylink: session connect rejected: HTTP {status}");
                rejected += 1;
                if rejected >= 3 {
                    let message = extract_message(&resp_body).unwrap_or_else(|| {
                        format!("Starlink rejected the session (HTTP {status}).")
                    });
                    let _ = window.close();
                    return Ok(SignInResult {
                        ok: false,
                        message: Some(message),
                    });
                }
            }
            None => continue,
        }
    }
}

// The window loads from the backend's loopback origin, and browsers key
// localStorage by origin (port included): a random port per launch would
// orphan every stored preference (prompt retirement, TLE cache, theme)
// under a fresh origin each time. Prefer one stable port, fall back to any
// free one only when it is taken.
const PREFERRED_PORT: u16 = 47821;

fn free_port() -> u16 {
    if TcpListener::bind(("127.0.0.1", PREFERRED_PORT)).is_ok() {
        return PREFERRED_PORT;
    }
    TcpListener::bind("127.0.0.1:0")
        .expect("bind loopback for a free port")
        .local_addr()
        .unwrap()
        .port()
}

fn wait_ready(port: u16) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = stream.write_all(b"GET /api/health HTTP/1.0\r\n\r\n");
            let mut buf = [0u8; 512];
            if let Ok(n) = stream.read(&mut buf) {
                if String::from_utf8_lossy(&buf[..n]).contains("200") {
                    return true;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn first_existing(candidates: Vec<PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|p| p.exists())
}

fn resolve_backend(app: &AppHandle) -> (PathBuf, PathBuf) {
    let resource_dir = app.path().resource_dir().unwrap_or_default();
    let cwd = std::env::current_dir().unwrap_or_default();
    let exe = std::env::current_exe().unwrap_or_default();

    let mut bundle_candidates = vec![
        resource_dir.join("backend/browserHost.mjs"),
        resource_dir.join("resources/backend/browserHost.mjs"),
    ];
    let mut dist_candidates = vec![
        resource_dir.join("dist"),
        resource_dir.join("resources/dist"),
        cwd.join("dist"),
    ];
    // Installed layout (Arch package): binary and resources side by side
    // under /usr/lib/<pkg>/; current_exe is canonical after the /usr/bin symlink.
    let exe_dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    bundle_candidates.push(exe_dir.join("resources/backend/browserHost.mjs"));
    dist_candidates.push(exe_dir.join("resources/dist"));
    // Dev fallback (cargo run from the repo root): resources live in the tree.
    for base in [cwd.clone(), exe] {
        let mut dir = base.as_path();
        loop {
            bundle_candidates.push(dir.join("src-tauri/resources/backend/browserHost.mjs"));
            if let Some(parent) = dir.parent() {
                dir = parent;
            } else {
                break;
            }
        }
    }
    let bundle = first_existing(bundle_candidates)
        .expect("browserHost.mjs not found: run node scripts/prepare-tauri.mjs");
    if let Some(root) = bundle.parent().and_then(|p| p.parent()) {
        dist_candidates.insert(0, root.join("dist"));
    }
    let dist = first_existing(dist_candidates).expect("dist/ not found: run npm run build");
    (bundle, dist)
}

fn create_app() -> tauri::Result<tauri::App> {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_window(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            notification_state,
            set_notifications_wanted,
            notify_alert,
            starlink_signin
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let port = free_port();
            let (bundle, dist) = resolve_backend(&handle);
            install_theme_icon(&handle);
            let data_dir = handle.path().app_data_dir().unwrap();
            std::fs::create_dir_all(&data_dir).unwrap();
            let protoset = bundle.with_file_name("dish.protoset");

            let child = match Command::new("node")
                .arg(&bundle)
                // The AppImage exports bundled GTK libraries on LD_LIBRARY_PATH;
                // the system Node must not inherit them (version skew breaks it).
                .env_remove("LD_LIBRARY_PATH")
                .env_remove("LD_PRELOAD")
                .env("BROWSER_HOST_PORT", port.to_string())
                .env("BROWSER_DIST", &dist)
                .env("HISTORIAN_DATA_DIR", data_dir.join("data"))
                .env("HISTORIAN_PROTOSET", &protoset)
                .env(
                    "STARLINK_COOKIE_FILE",
                    data_dir.join(".starlink-cookie"),
                )
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .spawn()
            {
                Ok(child) => child,
                Err(error) => {
                    eprintln!("dishylink: failed to start the local backend ({error}). Is Node.js 22+ installed and on PATH?");
                    std::process::exit(1);
                }
            };
            app.manage(Backend(Arc::new(Mutex::new(Some(child)))));
            app.manage(BackendInfo { port });
            let initial_notif = std::fs::read_to_string(data_dir.join("notifications.json"))
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_else(NotificationStateData::initial);
            app.manage(NotifStore(Mutex::new(initial_notif)));

            if !wait_ready(port) {
                eprintln!("dishylink: local backend did not answer on port {port} within 30s");
                kill_backend(&handle);
                std::process::exit(1);
            }

            let url = tauri::Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("Dishylink")
                .inner_size(1500.0, 980.0)
                .min_inner_size(800.0, 700.0)
                .build()?;
            if let Some(icon) = app.default_window_icon() {
                let _ = window.set_icon(icon.clone());
            }
            let win = window.clone();
            window.on_window_event(move |event| {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = win.hide();
                }
            });

            let open_item = MenuItem::with_id(app, "open", "Abrir o Dishylink", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;
            let open_id = open_item.id().clone();
            let quit_id = quit_item.id().clone();
            let menu = Menu::with_items(app, &[&open_item, &quit_item])?;
            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Dishylink")
                .on_menu_event(move |app, event| {
                    if *event.id() == open_id {
                        show_window(app);
                    } else if *event.id() == quit_id {
                        kill_backend(app);
                        app.exit(0);
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_window(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            Ok(())
        })
        .build(tauri::generate_context!())
}

fn relaunch_self() -> ! {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().expect("current exe for relaunch");
    let err = Command::new(exe)
        .args(std::env::args().skip(1))
        .env("DISHYLINK_RELAUNCHED", "1")
        .exec();
    panic!("failed to relaunch after a single-instance race: {err}");
}

fn main() {
    // A launch racing a still-exiting previous instance can lose the
    // single-instance handshake. Building twice in one process is not an
    // option (GTK objects from the first attempt linger), so relaunch execed:
    // same args, fresh process, once only.
    let app = match create_app() {
        Ok(app) => app,
        Err(error) => {
            eprintln!("dishylink: first start failed ({error})");
            if std::env::var_os("DISHYLINK_RELAUNCHED").is_some() {
                panic!("error while building Dishylink: {error}");
            }
            std::thread::sleep(Duration::from_millis(700));
            relaunch_self();
        }
    };
    app.run(|handle, event| {
        if matches!(
            event,
            tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
        ) {
            kill_backend(handle);
        }
    });
}
