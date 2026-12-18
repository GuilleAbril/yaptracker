//! La aplicación: una ventana web (Tauri) sobre el motor `yap-core`. La interfaz
//! está en `ui/`; aquí solo se contesta a lo que pide.
//!
//! Con la importación en directo encendida, cerrar la ventana no cierra el programa: se queda junto
//! al reloj (icono de la bandeja) con la base en memoria, la importación en directo y el
//! HUD de mesa, y sin la ventana web, que es lo que más memoria usa. Desde el icono se
//! vuelve a abrir la ventana o se sale del todo.

// Sin consola detrás de la ventana.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod dto;
mod live;
mod places;
mod rooms;
mod state;
mod tables;

use state::App;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewWindowBuilder};

fn main() {
    let app = Arc::new(App::new(data_dir()));
    let opening = app.clone();
    let watching = app.clone();
    // Se abre mientras arranca la ventana; la primera consulta espera a que acabe.
    std::thread::spawn(move || opening.open());

    let mut builder = tauri::Builder::default();
    // Una sola copia abierta, salvo las de prueba con `--db` (otra base de datos): así
    // se puede probar una versión nueva sin cerrar la de siempre.
    if !std::env::args().any(|a| a == "--db") {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .manage(app)
        .on_window_event(|w, e| {
            let app = w.state::<Arc<App>>();
            match e {
                // Para abrirla la próxima vez donde estaba.
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                    places::note(&app, w);
                }
                // Lo que se sabía de una ventana aparte (y su HUD) se va con ella.
                tauri::WindowEvent::Destroyed => {
                    state::lock(&app.windows).remove(w.label());
                    state::lock(&app.follow).remove(w.label());
                    state::lock(&app.layers).remove(w.label());
                    state::lock(&app.replays).remove(w.label());
                    yap_hud::refresh();
                    places::closed(&app, w.label());
                    places::save(&app);
                }
                _ => {}
            }
        })
        .setup(move |a| {
            if let Some(w) = a.get_webview_window("main") {
                places::restore_main(&a.state::<Arc<App>>(), &w);
            }
            {
                let app = a.state::<Arc<App>>();
                let mut c = app.config();
                if rooms::settle(&mut c) {
                    let _ = app.save_config(&c);
                }
                app.live.store(c.live_at_start, std::sync::atomic::Ordering::Relaxed);
            }
            tray(a.handle())?;
            yap_hud::start(tables::AppSource::new(watching.clone(), a.handle().clone()))?;
            live::start(a.handle().clone(), watching);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::boot,
            commands::take_reimport,
            commands::summary,
            commands::select_hands,
            commands::hands_page,
            commands::replay,
            commands::players,
            commands::pick,
            commands::import,
            commands::forget_source,
            commands::equity,
            commands::ranges_list,
            commands::ranges_save,
            commands::ranges_delete,
            commands::ranges_import,
            commands::ranges_export,
            commands::range_text,
            commands::range_weights,
            commands::hand_ranking,
            commands::hud_layer,
            commands::board_hits,
            commands::next_cards,
            commands::open_equity,
            commands::follow_equity,
            commands::equity_now,
            commands::open_window,
            commands::replayer_step,
            commands::window_init,
            commands::set_live,
            commands::rooms,
            commands::notes,
            commands::note_set,
            commands::note_open,
            commands::room_set,
            commands::live_at_start,
            commands::hud_config,
            commands::hud_save,
            commands::hud_preview,
        ])
        .build(tauri::generate_context!())
        .expect("no se ha podido abrir la ventana")
        .run(|handle, event| {
            // Sin código: se ha cerrado la última ventana (con código es «Salir»). Con la
            // importación en directo encendida sigue junto al reloj.
            if let RunEvent::ExitRequested { code: None, api, .. } = &event
                && handle.state::<Arc<App>>().live.load(std::sync::atomic::Ordering::Relaxed)
            {
                api.prevent_exit();
            }
            if let RunEvent::Exit = event {
                places::save(&handle.state::<Arc<App>>());
            }
        });
}

/// Enseña la ventana, creándola otra vez si se había cerrado.
fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    if let Some(config) = app.config().app.windows.first()
        && let Ok(w) = WebviewWindowBuilder::from_config(app, config).and_then(|b| b.build())
    {
        places::restore_main(&app.state::<Arc<App>>(), &w);
        let _ = w.set_focus();
    }
}

/// El icono junto al reloj: un clic abre la ventana; con el botón derecho, el menú.
fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Abrir YAPTracker", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Salir (también el HUD)", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("YAPTracker: importación en directo y HUD")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Dónde está la base:
/// - `--db CARPETA`, si se indica;
/// - la carpeta `data` del proyecto, si el ejecutable está dentro de él (el que sale de
///   `cargo build`): así se prueba con los datos de siempre;
/// - si no, la de cualquier usuario: `%LOCALAPPDATA%\YAPTracker`, que empieza vacía.
fn data_dir() -> PathBuf {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--db")
        && let Some(dir) = args.get(i + 1)
    {
        return dir.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    if let Some(project) = exe.ancestors().skip(1).find(|d| d.join("Cargo.toml").is_file()) {
        return project.join("data");
    }
    match std::env::var_os("LOCALAPPDATA") {
        Some(local) => PathBuf::from(local).join("YAPTracker"),
        None => exe.with_file_name("data"),
    }
}
