mod firewall;
mod link;
mod store;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use link::{Event, Link, Outcome, MAX_TEXT, PAIRING_TTL, PORT};
use serde::Serialize;
use store::Store;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const WIDGET: &str = "widget";
const PANEL: &str = "panel";

struct App {
    store: Arc<Store>,
    link: Arc<Link>,
    /// Set while a send is running, so a held key does not send twice.
    sending: tokio::sync::Mutex<()>,
}

#[derive(Clone, Serialize)]
struct Phone {
    id: String,
    name: String,
    connected: bool,
}

#[derive(Clone, Serialize)]
struct Status {
    phones: Vec<Phone>,
    hotkey: String,
    hotkey_ok: bool,
    widget_visible: bool,
    autostart: bool,
    firewall_open: bool,
}

#[derive(Serialize)]
struct PairingCode {
    svg: String,
    seconds: u64,
}

fn status_of(app: &AppHandle) -> Status {
    let state = app.state::<App>();
    let saved = state.store.get().clone();
    Status {
        phones: saved
            .devices
            .into_iter()
            .map(|d| Phone { connected: state.link.is_connected(&d.id), id: d.id, name: d.name })
            .collect(),
        hotkey_ok: app.global_shortcut().is_registered(saved.hotkey.as_str()),
        hotkey: saved.hotkey,
        widget_visible: saved.widget_visible,
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        firewall_open: firewall::is_open(),
    }
}

fn announce(app: &AppHandle) {
    let _ = app.emit("status", status_of(app));
}

fn read_clipboard() -> Option<String> {
    // Another app can hold the clipboard open for a moment, so try a few times.
    for _ in 0..5 {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(text) => return Some(text).filter(|t| !t.trim().is_empty()),
            Err(arboard::Error::ClipboardOccupied) => std::thread::sleep(Duration::from_millis(40)),
            Err(_) => return None,
        }
    }
    None
}

/// The one thing this app does. Called by a click on the button or by the hotkey.
async fn send_now(app: AppHandle) {
    let state = app.state::<App>();
    let Ok(_running) = state.sending.try_lock() else { return };

    let widget = app.get_webview_window(WIDGET);
    let was_hidden = !state.store.get().widget_visible;
    if was_hidden {
        // The hotkey still needs to show what happened.
        if let Some(w) = &widget {
            let _ = w.show();
        }
    }
    let tell = |phase: &str| {
        let _ = app.emit_to(WIDGET, "send", phase);
    };

    let text = tauri::async_runtime::spawn_blocking(read_clipboard).await.ok().flatten();
    match text {
        None => tell("empty"),
        Some(text) if text.len() > MAX_TEXT => tell("too-long"),
        Some(text) => {
            if state.store.get().devices.is_empty() {
                open_panel_window(&app);
                tell("unpaired");
            } else {
                tell("start");
                let began = Instant::now();
                let outcome = state.link.send(&text).await;
                // Let the slip finish its hop before the label changes.
                tokio::time::sleep(Duration::from_millis(620).saturating_sub(began.elapsed())).await;
                tell(match outcome {
                    Outcome::Sent => "sent",
                    Outcome::Waiting => "waiting",
                    Outcome::NotPaired => "unpaired",
                });
            }
        }
    }
    if was_hidden {
        tokio::time::sleep(Duration::from_millis(2200)).await;
        if !state.store.get().widget_visible {
            if let Some(w) = &widget {
                let _ = w.hide();
            }
        }
    }
}

fn open_panel_window(app: &AppHandle) {
    let app = app.clone();
    // Building a window inside an event handler can deadlock on Windows.
    tauri::async_runtime::spawn(async move {
        if let Some(panel) = app.get_webview_window(PANEL) {
            let _ = panel.unminimize();
            let _ = panel.show();
            let _ = panel.set_focus();
            return;
        }
        let _ = WebviewWindowBuilder::new(&app, PANEL, WebviewUrl::App("panel.html".into()))
            .title("PasteHop")
            .inner_size(360.0, 640.0)
            .resizable(false)
            .maximizable(false)
            .center()
            .build();
    });
}

fn show_widget(app: &AppHandle, visible: bool) -> Result<(), String> {
    let state = app.state::<App>();
    state.store.update(|s| s.widget_visible = visible).map_err(|e| e.to_string())?;
    if let Some(w) = app.get_webview_window(WIDGET) {
        if visible { w.show() } else { w.hide() }.map_err(|e| e.to_string())?;
    }
    announce(app);
    Ok(())
}

/// Puts the button where it was last left, or bottom right if that screen is gone.
fn place_widget(widget: &WebviewWindow, saved: Option<(i32, i32)>) {
    let Ok(size) = widget.outer_size() else { return };
    let (w, h) = (size.width as i32, size.height as i32);
    if let (Some((x, y)), Ok(screens)) = (saved, widget.available_monitors()) {
        let (cx, cy) = (x + w / 2, y + h / 2);
        let on_screen = screens.iter().any(|m| {
            let (p, s) = (m.position(), m.size());
            cx >= p.x && cy >= p.y && cx < p.x + s.width as i32 && cy < p.y + s.height as i32
        });
        if on_screen {
            let _ = widget.set_position(PhysicalPosition::new(x, y));
            return;
        }
    }
    if let Ok(Some(m)) = widget.primary_monitor() {
        let area = m.work_area();
        let gap = (16.0 * m.scale_factor()) as i32;
        let x = area.position.x + area.size.width as i32 - w - gap;
        let y = area.position.y + area.size.height as i32 - h - gap;
        let _ = widget.set_position(PhysicalPosition::new(x, y));
    }
}

fn register_hotkey(app: &AppHandle, keys: &str) -> Result<(), String> {
    app.global_shortcut()
        .on_shortcut(keys, |app, _, event| {
            if event.state == ShortcutState::Pressed {
                tauri::async_runtime::spawn(send_now(app.clone()));
            }
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_status(app: AppHandle) -> Status {
    status_of(&app)
}

#[tauri::command]
async fn send_clipboard(app: AppHandle) {
    send_now(app).await
}

#[tauri::command]
async fn open_panel(app: AppHandle) {
    open_panel_window(&app)
}

#[tauri::command]
fn begin_pairing(state: State<'_, App>) -> Result<PairingCode, String> {
    let uri = state.link.begin_pairing();
    #[cfg(debug_assertions)]
    if std::env::var_os("PASTEHOP_PRINT_PAIRING").is_some() {
        println!("{uri}");
    }
    let code = qrcode::QrCode::with_error_correction_level(&uri, qrcode::EcLevel::L)
        .map_err(|e| e.to_string())?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .quiet_zone(false)
        .dark_color(qrcode::render::svg::Color("#23265f"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .build();
    Ok(PairingCode { svg, seconds: PAIRING_TTL.as_secs() })
}

#[tauri::command]
fn end_pairing(state: State<'_, App>) {
    state.link.end_pairing()
}

#[tauri::command]
fn remove_phone(state: State<'_, App>, id: String) -> Result<(), String> {
    state.link.remove(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_widget_visible(app: AppHandle, visible: bool) -> Result<(), String> {
    show_widget(&app, visible)
}

#[tauri::command]
fn set_autostart(app: AppHandle, on: bool) -> Result<(), String> {
    let auto = app.autolaunch();
    if on { auto.enable() } else { auto.disable() }.map_err(|e| e.to_string())?;
    announce(&app);
    Ok(())
}

#[tauri::command]
async fn set_hotkey(app: AppHandle, keys: String) -> Result<(), String> {
    let state = app.state::<App>();
    let old = state.store.get().hotkey.clone();
    let _ = app.global_shortcut().unregister(old.as_str());
    if register_hotkey(&app, &keys).is_err() {
        let _ = register_hotkey(&app, &old);
        return Err("Another app already uses that shortcut. Try a different one.".into());
    }
    state.store.update(|s| s.hotkey = keys).map_err(|e| e.to_string())?;
    announce(&app);
    Ok(())
}

#[tauri::command]
async fn open_firewall(app: AppHandle) -> Result<(), String> {
    let result = tauri::async_runtime::spawn_blocking(firewall::ask_to_open).await;
    announce(&app);
    match result {
        Ok(Ok(())) => Ok(()),
        _ => Err("Windows did not make the change. Try again and choose Yes.".into()),
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let send = MenuItem::with_id(app, "send", "Send clipboard to phone", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Show or hide button", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Phones and settings", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit PasteHop", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&send, &toggle, &settings, &quit])?;
    let mut tray = TrayIconBuilder::new()
        .tooltip("PasteHop")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "send" => {
                tauri::async_runtime::spawn(send_now(app.clone()));
            }
            "toggle" => {
                let visible = app.state::<App>().store.get().widget_visible;
                let _ = show_widget(app, !visible);
            }
            "settings" => open_panel_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_panel_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn run() {
    if std::env::args().nth(1).as_deref() == Some(firewall::REPAIR_FLAG) {
        std::process::exit(firewall::repair().is_err() as i32);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| open_panel_window(app)))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            get_status,
            send_clipboard,
            open_panel,
            begin_pairing,
            end_pairing,
            remove_phone,
            set_widget_visible,
            set_autostart,
            set_hotkey,
            open_firewall,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let store = Arc::new(Store::open(app.path().app_config_dir()?.join("state.json"))?);
            let pc_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());

            let events = handle.clone();
            let link = Link::new(
                store.clone(),
                pc_name,
                Box::new(move |event| {
                    // Hop to another thread: the caller may still hold a lock we read.
                    let app = events.clone();
                    tauri::async_runtime::spawn(async move {
                        announce(&app);
                        match event {
                            Event::Paired => drop(app.emit_to(PANEL, "paired", ())),
                            Event::Delivered => drop(app.emit_to(WIDGET, "send", "delivered")),
                            Event::Changed => {}
                        }
                    });
                }),
            )?;
            tauri::async_runtime::block_on(link.start(PORT))?;

            let sweeper = link.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    sweeper.forget_expired();
                }
            });

            let saved = store.get().clone();
            app.manage(App { store, link, sending: Default::default() });

            // A taken shortcut is shown in settings; the button still works.
            let _ = register_hotkey(&handle, &saved.hotkey);
            build_tray(&handle)?;
            if let Some(widget) = app.get_webview_window(WIDGET) {
                place_widget(&widget, saved.widget_pos);
                if saved.widget_visible {
                    widget.show()?;
                }
            }
            if saved.devices.is_empty() {
                open_panel_window(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Moved(_) if window.label() == WIDGET => {
                // Saved once the drag has settled, not on every pixel.
                let window = window.clone();
                let Ok(now) = window.outer_position() else { return };
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    if window.outer_position().is_ok_and(|p| p == now) {
                        let Some(state) = window.try_state::<App>() else { return };
                        if state.store.get().widget_pos != Some((now.x, now.y)) {
                            let _ = state.store.update(|s| s.widget_pos = Some((now.x, now.y)));
                        }
                    }
                });
            }
            WindowEvent::CloseRequested { api, .. } if window.label() == WIDGET => {
                api.prevent_close();
            }
            WindowEvent::Destroyed if window.label() == PANEL => {
                if let Some(state) = window.try_state::<App>() {
                    state.link.end_pairing();
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("PasteHop could not start")
        .run(|_, _| {});
}
