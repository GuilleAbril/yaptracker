//! Mesa simulada: abre una ventana con aspecto de mesa por cada historial y los va
//! escribiendo mano a mano, al ritmo en que se jugaron, en una carpeta. Sirve para probar
//! la importación en directo y el HUD de mesa sin abrir ninguna sala.
//!
//! uso: yap-sim [--speed N] [--top] ORIGEN... DESTINO
//!
//! `--top` deja las mesas siempre encima, para poder hacerles fotos con el HUD.
//!
//! El título imita el de las mesas de las salas: lleva el nombre de la mesa tal como sale
//! en el historial, que es lo que usa el HUD para saber qué ventana es cada mesa.

#![windows_subsystem = "console"]

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect, HGDIOBJ, InvalidateRect, PAINTSTRUCT,
    PS_SOLID, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DispatchMessageW, GWLP_USERDATA,
    GetClientRect, GetMessageW, GetWindowLongPtrW, IDC_ARROW, LoadCursorW, MSG, PostQuitMessage,
    RegisterClassW, SetWindowLongPtrW, TranslateMessage, WINDOW_EX_STYLE, WM_DESTROY, WM_PAINT,
    WNDCLASSW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, w};
use yap_core::feed::{Feed, Table};

/// Lo que enseña cada ventana: la mano en curso de su mesa.
#[derive(Default)]
struct View {
    table: Table,
    hands: usize,
    /// (asiento, nick) de la última mano, el asiento del usuario y los asientos de la
    /// mesa en orden (`yap_core::hud::ring`).
    seats: Vec<(u8, String)>,
    hero: Option<u8>,
    ring: Vec<u8>,
    open: bool,
}

static VIEWS: OnceLock<Arc<Mutex<Vec<View>>>> = OnceLock::new();

fn views() -> std::sync::MutexGuard<'static, Vec<View>> {
    VIEWS.get().expect("sin mesas").lock().unwrap_or_else(|e| e.into_inner())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut speed = 1.0;
    if let Some(i) = args.iter().position(|a| a == "--speed") {
        speed = args.get(i + 1).ok_or("--speed necesita un número")?.parse()?;
        args.drain(i..i + 2);
    }
    let top = args.iter().any(|a| a == "--top");
    args.retain(|a| a != "--top");
    let Some((dest, sources)) = args.split_last().filter(|(_, s)| !s.is_empty()) else {
        return Err("uso: yap-sim [--speed N] [--top] ORIGEN... DESTINO".into());
    };
    let sources: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
    let feed = Feed::load(&sources)?;
    println!("{} manos de {} mesas, a {speed}x", feed.hands.len(), feed.tables.len());
    let all = feed.tables.iter().map(|t| View { table: t.clone(), ..Default::default() }).collect();
    VIEWS.set(Arc::new(Mutex::new(all))).map_err(|_| "dos veces")?;

    let windows = open_windows(&feed.tables, top)?;
    let dest = PathBuf::from(dest);
    std::thread::spawn(move || {
        let n = feed.hands.len();
        let r = feed.run(&dest, speed, |i, h| {
            // El trozo lleva delante la línea `#Game No` y las líneas en blanco: `split` las quita.
            let chunk = yap_core::parse::split(feed.text(h)).next();
            if let Some(Ok(hand)) = chunk.map(yap_core::parse::parse) {
                let mut v = views();
                let v = &mut v[h.file];
                v.hands += 1;
                v.seats = hand
                    .seats
                    .iter()
                    .map(|s| (s.no, String::from_utf8_lossy(s.name).into()))
                    .collect();
                v.hero = hand.hero.map(|i| hand.seats[i as usize].no);
                let used: Vec<u8> = hand.seats.iter().map(|s| s.no).collect();
                v.ring = yap_core::hud::ring(hand.site, hand.max_seats, &used);
            }
            // SAFETY: invalidar una ventana de otro hilo está permitido; si ya se cerró,
            // la llamada falla sin más.
            unsafe {
                let _ = InvalidateRect(Some(HWND(windows[h.file] as _)), None, true);
            }
            println!("{} de {n}", i + 1);
        });
        if let Err(e) = r {
            eprintln!("error escribiendo: {e}");
        }
        println!("Acabado. Cierra las mesas para salir.");
    });

    // SAFETY: bucle de mensajes normal de Windows, en el hilo que creó las ventanas.
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// El título de una mesa, parecido al de las salas: nombre, ciegas y juego.
fn title(t: &Table) -> String {
    let money = |v: i64| format!("{},{:02} €", v / 100, v % 100);
    format!("{} - {} / {} - No Limit Hold'em", t.name, money(t.sb), money(t.bb))
}

fn open_windows(tables: &[Table], top: bool) -> windows::core::Result<Vec<isize>> {
    // SAFETY: llamadas a la API de ventanas con argumentos válidos; las cadenas viven
    // mientras dura cada llamada.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let class = w!("YapSimTable");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let mut out = Vec::new();
        for (i, t) in tables.iter().enumerate() {
            // En mosaico, dos por fila; a partir de la cuarta, encima con un desplazamiento.
            let (x, y) =
                (20 + (i % 2) as i32 * 780, 20 + (i / 2 % 2) as i32 * 530 + (i / 4) as i32 * 40);
            let hwnd = CreateWindowExW(
                if top { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) },
                class,
                &HSTRING::from(title(t)),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                x,
                y,
                760,
                520,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, i as isize);
            views()[i].open = true;
            out.push(hwnd.0 as isize);
        }
        Ok(out)
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: procedimiento de ventana; solo se usan la ventana y los datos que Windows
    // entrega con el mensaje.
    unsafe {
        let i = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize;
        match msg {
            WM_PAINT => {
                paint(hwnd, i);
                LRESULT(0)
            }
            WM_DESTROY => {
                let mut v = views();
                if let Some(v) = v.get_mut(i) {
                    v.open = false;
                }
                if !v.iter().any(|v| v.open) {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Tapete, asientos con los nicks de la última mano (el usuario abajo, como en las salas)
/// y cuántas manos van.
unsafe fn paint(hwnd: HWND, i: usize) {
    // SAFETY: entre BeginPaint y EndPaint; cada objeto GDI creado se borra al acabar.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;

        let bg = CreateSolidBrush(rgb(24, 28, 26));
        FillRect(dc, &r, bg);
        let felt = CreateSolidBrush(rgb(34, 110, 74));
        let edge = CreatePen(PS_SOLID, (10.0 * scale) as i32, rgb(70, 45, 30));
        let old_brush = SelectObject(dc, HGDIOBJ(felt.0));
        let old_pen = SelectObject(dc, HGDIOBJ(edge.0));
        let _ =
            Ellipse(dc, (w * 0.12) as i32, (h * 0.17) as i32, (w * 0.88) as i32, (h * 0.83) as i32);

        let font = CreateFontW(
            (15.0 * scale) as i32,
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            0,
            w!("Segoe UI"),
        );
        let old_font = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, rgb(235, 240, 237));
        let seat_brush = CreateSolidBrush(rgb(40, 44, 42));
        let seat_pen = CreatePen(PS_SOLID, (2.0 * scale) as i32, rgb(120, 130, 125));
        SelectObject(dc, HGDIOBJ(seat_brush.0));
        SelectObject(dc, HGDIOBJ(seat_pen.0));

        let all = views();
        let v = &all[i];
        let ring: Vec<u8> = if v.ring.is_empty() {
            (1..=v.table.max_seats.max(2)).collect()
        } else {
            v.ring.clone()
        };
        let n = ring.len();
        let hero = v.hero.and_then(|h| ring.iter().position(|&x| x == h)).unwrap_or(0);
        for (k, &no) in ring.iter().enumerate() {
            // Como el HUD: el usuario abajo, los demás en el orden de la mesa.
            let turn = ((k + n - hero) % n) as f32 / n as f32;
            let angle = std::f32::consts::FRAC_PI_2 + turn * std::f32::consts::TAU;
            let (cx, cy) = (w * (0.5 + angle.cos() * 0.40), h * (0.5 + angle.sin() * 0.37));
            let (bw, bh) = (w * 0.16, h * 0.085);
            let _ = Ellipse(
                dc,
                (cx - bw / 2.0) as i32,
                (cy - bh / 2.0) as i32,
                (cx + bw / 2.0) as i32,
                (cy + bh / 2.0) as i32,
            );
            let name = v.seats.iter().find(|s| s.0 == no).map_or("", |s| s.1.as_str());
            let mut text: Vec<u16> = name.encode_utf16().collect();
            let mut box_ = RECT {
                left: (cx - bw / 2.0) as i32,
                top: (cy - bh / 2.0) as i32,
                right: (cx + bw / 2.0) as i32,
                bottom: (cy + bh / 2.0) as i32,
            };
            // Sin texto no se llama: con longitud 0, Windows lee igualmente del puntero.
            if !text.is_empty() {
                DrawTextW(dc, &mut text, &mut box_, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            }
        }
        let mut text: Vec<u16> =
            format!("{} · {} manos", v.table.name, v.hands).encode_utf16().collect();
        let mut middle =
            RECT { left: 0, top: (h * 0.45) as i32, right: w as i32, bottom: (h * 0.55) as i32 };
        SetTextColor(dc, rgb(190, 225, 205));
        DrawTextW(dc, &mut text, &mut middle, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        drop(all);

        SelectObject(dc, old_font);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        for o in [bg.0, felt.0, seat_brush.0, edge.0, seat_pen.0, font.0] {
            let _ = DeleteObject(HGDIOBJ(o));
        }
        let _ = EndPaint(hwnd, &ps);
    }
}
