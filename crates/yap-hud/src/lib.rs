//! HUD de mesa: encima de cada ventana de mesa, una capa transparente con un panel por
//! jugador, como el del reproductor de la aplicación (lo que se enseña lo decide
//! `yap_core::hud`; aquí solo se pinta).
//!
//! - Cada mesa tiene una ventana propia sin marco (`WS_EX_LAYERED`) que cubre su zona
//!   de juego, con transparencia por píxel: los clics en lo transparente llegan a la mesa.
//!   Es «propiedad» de la mesa, así que Windows la mantiene justo encima y la esconde si
//!   se minimiza.
//! - Sigue a la mesa al instante con los avisos de Windows (`SetWinEventHook`) y cada
//!   250 ms repasa qué mesas hay abiertas.
//! - Se pinta con Direct2D y DirectWrite en un mapa de bits que se entrega a Windows
//!   (`UpdateLayeredWindow`), al tamaño de la mesa y con la escala de su pantalla.
//! - La capa es algo mayor que la mesa: un panel puede salirse de ella tanto como mide
//!   él mismo, sin cortarse, pero no más (ni fuera de la pantalla).
//! - Un panel se arrastra con el ratón (solo mientras esa mesa siga abierta: al abrirla
//!   otra vez vuelve donde diga su HUD) y al pulsarlo sin moverlo sale encima de la mesa
//!   todo lo del jugador, por apartados; otro clic en eso lo cierra. Con el botón
//!   derecho el panel vuelve a su sitio. Nunca se queda con el foco: la mesa sigue activa.
//! - Con el ratón encima de un panel sale un punto en su esquina (siempre, si el jugador
//!   tiene nota): un clic en él pide escribir su nota (`Source::note`).
//! - Con el ratón encima de un número sale qué es (nombre, descripción y en cuántas
//!   ocasiones), como en la página.
//! - El texto se pinta ajustado a los píxeles (`DWRITE_RENDERING_MODE_GDI_CLASSIC`, en
//!   negrita y en posiciones enteras) para que se lea nítido, como en PokerTracker.
//! - También va sobre las ventanas de este programa que lo pidan (los reproductores),
//!   en una zona de la ventana y con los paneles donde se diga (`Source::window`).
//!
//! Solo lee títulos y posiciones de ventanas: nada de la memoria de la sala.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_HIT_TEST_METRICS, DWRITE_PIXEL_GEOMETRY_FLAT,
    DWRITE_RENDERING_MODE_GDI_CLASSIC, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, ReleaseDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
    MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EVENT_OBJECT_LOCATIONCHANGE,
    EnumWindows, GW_HWNDPREV, GetClassNameW, GetClientRect, GetMessageW, GetWindow,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HWND_TOP, IDC_ARROW, IsIconic,
    IsWindow, IsWindowVisible, LoadCursorW, MA_NOACTIVATE, MSG, OBJID_WINDOW, PostThreadMessageW,
    RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
    UpdateLayeredWindow, WINEVENT_OUTOFCONTEXT, WM_APP, WM_CAPTURECHANGED, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, Interface, w};
use yap_core::hud::{Panel, Shown, Tone, Value, grid_columns};

/// El ratón se ha ido de la ventana (`TrackMouseEvent`).
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Cada cuánto se repasan las ventanas abiertas.
const SCAN_MS: u32 = 250;
const CLASS: windows::core::PCWSTR = w!("YapHudOverlay");
/// Lo que hay que mover el ratón con el botón pulsado para que sea arrastrar y no un clic.
const DRAG_PX: i32 = 4;

/// Lo que el HUD enseña en una mesa.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TableView {
    /// Asientos de la mesa (6, 9…): da la geometría.
    pub max_seats: u8,
    pub seats: Vec<SeatView>,
    /// Dónde está la mesa en la ventana, en píxeles desde la esquina de su zona cliente:
    /// izquierda, arriba, ancho y alto. Sin esto, toda la zona cliente (una sala).
    pub area: Option<[i32; 4]>,
    /// Al cambiar, lo arrastrado vuelve a su sitio.
    pub reset: u32,
    /// Tamaño de los paneles (1: como en la página a 100 %). Sin esto, según la mesa.
    pub scale: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeatView {
    /// Sitio contado desde el usuario: 0 es el usuario (abajo, como lo ponen las salas).
    pub slot: u8,
    pub name: String,
    pub panel: Panel,
    /// Cuánto se aparta el panel de su sitio, en % del ancho y del alto de la mesa: lo
    /// que diga el HUD. Lo que arrastre el usuario lo lleva la capa.
    pub at: (f32, f32),
    /// Su sitio, en píxeles desde la esquina de la mesa: `(x, y, encima)`, con el panel
    /// centrado en `x` y encima de `y` o debajo. Sin esto, el de las salas según `slot`.
    pub anchor: Option<(f32, f32, bool)>,
    /// De quién es la nota que se puede escribir desde el panel: sala y nick. Sin esto, no
    /// se puede (el usuario).
    pub note_to: Option<(u8, String)>,
}

/// De dónde saca el HUD qué enseñar.
pub trait Source: Send + 'static {
    /// Si la ventana de otro programa con este título es una mesa, lo que hay que enseñar
    /// encima. Se llama a menudo (cada repaso, por cada ventana visible): debe ser rápido.
    fn table(&mut self, title: &str) -> Option<TableView>;
    /// Lo mismo para una ventana de este programa (un reproductor), por su `HWND`.
    fn window(&mut self, hwnd: isize) -> Option<TableView>;
    /// El usuario quiere escribir la nota de un jugador (`SeatView::note_to`); `at` es dónde
    /// ha pulsado, en píxeles de la pantalla. No debe hacer esperar.
    fn note(&mut self, site: u8, name: &str, at: (i32, i32));
}

/// El hilo del HUD, para avisarle (`refresh`).
static THREAD: AtomicU32 = AtomicU32::new(0);

/// Hace que el HUD repase ya las ventanas, sin esperar al siguiente repaso: algo de lo
/// que enseña ha cambiado.
pub fn refresh() {
    let id = THREAD.load(Ordering::Relaxed);
    if id != 0 {
        // SAFETY: solo manda un mensaje sin datos al hilo del HUD.
        unsafe {
            let _ = PostThreadMessageW(id, WM_APP, WPARAM(0), LPARAM(0));
        }
    }
}

/// Pone el HUD en marcha en un hilo propio, con su bucle de mensajes de Windows.
pub fn start(source: impl Source) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().name("hud".into()).spawn(move || {
        if let Err(e) = run(Box::new(source)) {
            eprintln!("HUD: {e}");
        }
    })
}

/// Lo que se ve en una capa, para no repintar si no cambia.
#[derive(Clone, PartialEq)]
struct Look {
    /// Tamaño de la mesa, de la capa, y dónde está la mesa dentro de la capa.
    width: i32,
    height: i32,
    layer: (i32, i32),
    offset: (i32, i32),
    dpi: u32,
    view: TableView,
    popup: Option<u8>,
    /// El número con el ratón encima: sitio, línea y celda; y el panel.
    hover: Option<Cell>,
    over: Option<u8>,
}

/// Una celda de un panel: sitio, línea y posición en la línea.
type Cell = (u8, usize, usize);

/// La «línea» de la marca de nota de un panel (ver `Hud::draw`).
const NOTE: usize = usize::MAX;

/// Dónde quedó pintada cada celda (para saber cuál tiene el ratón encima).
#[derive(Clone, Copy)]
struct CellBox {
    cell: Cell,
    rect: D2D_RECT_F,
}

/// Un panel pulsado: se arrastra si el ratón se mueve; si no, es un clic.
struct Drag {
    slot: u8,
    from: POINT,
    at: (f32, f32),
    moved: bool,
    /// Se ha pulsado en su punto de nota.
    note: bool,
    /// Lo que se puede mover sin salirse: x mínima y máxima, y mínima y máxima.
    range: [f32; 4],
}

/// Una mesa con su capa encima.
struct Overlay {
    hwnd: HWND,
    view: Option<TableView>,
    /// Zona de la mesa en la pantalla, y su escala.
    rect: RECT,
    dpi: u32,
    /// La capa: la mesa con margen alrededor, sin salirse de la pantalla.
    layer: RECT,
    /// El margen: lo que miden los paneles más grandes.
    margin: (i32, i32),
    painted: Option<Look>,
    hidden: bool,
    /// El sitio cuyo panel está abierto con todo.
    popup: Option<u8>,
    drag: Option<Drag>,
    /// Lo arrastrado por el usuario, por sitio, y lo que dice el HUD (para el botón
    /// derecho). Se pierde al cerrar la mesa.
    moved: HashMap<u8, (f32, f32)>,
    defaults: HashMap<u8, (f32, f32)>,
    reset: u32,
    /// Dónde quedaron, al pintar, los paneles y lo abierto: para saber qué se pulsa.
    boxes: Vec<Drawn>,
    popup_box: Option<D2D_RECT_F>,
    cells: Vec<CellBox>,
    hover: Option<Cell>,
    over: Option<u8>,
    /// Ya se ha pedido a Windows que avise cuando el ratón se vaya de la capa.
    tracking: bool,
}

/// Un panel pintado: su sitio, su caja y lo que se ha corrido para no salirse, en píxeles.
#[derive(Clone, Copy)]
struct Drawn {
    slot: u8,
    rect: D2D_RECT_F,
    shift: (f32, f32),
}

struct Hud {
    source: Box<dyn Source>,
    tables: HashMap<isize, Overlay>,
    _d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: ID2D1DCRenderTarget,
}

thread_local! {
    static HUD: RefCell<Option<Hud>> = const { RefCell::new(None) };
}

fn run(source: Box<dyn Source>) -> windows::core::Result<()> {
    // SAFETY: inicialización normal de un hilo con ventanas; los objetos COM se crean y
    // se usan solo en este hilo.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            // En píxeles: la escala la pone el HUD según la pantalla de cada mesa.
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let target = d2d.CreateDCRenderTarget(&props)?;
        // Texto nítido: en gris (la capa es transparente: ClearType no sirve) y con las
        // letras ajustadas a los píxeles, como las pinta Windows en los programas de
        // siempre. Más contraste del normal: números claros sobre fondo oscuro.
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let params = dwrite.CreateCustomRenderingParams(
            1.8,
            1.0,
            0.0,
            DWRITE_PIXEL_GEOMETRY_FLAT,
            DWRITE_RENDERING_MODE_GDI_CLASSIC,
        )?;
        target.SetTextRenderingParams(&params);
        HUD.with(|h| {
            *h.borrow_mut() =
                Some(Hud { source, tables: HashMap::new(), _d2d: d2d, dwrite, target })
        });

        let _hook: HWINEVENTHOOK = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(moved),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        SetTimer(None, 0, SCAN_MS, None);
        scan();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if matches!(msg.message, WM_TIMER | WM_APP) && msg.hwnd.is_invalid() {
                scan();
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Pulsar el HUD no quita el foco a la mesa.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_CAPTURECHANGED | WM_RBUTTONUP
        | WM_MOUSELEAVE => {
            let p = POINT {
                x: (lparam.0 & 0xffff) as u16 as i16 as i32,
                y: ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32,
            };
            // Si el HUD está ocupado, el mensaje llega por algo que hace él mismo
            // (`ReleaseCapture`, `DestroyWindow`): no hay nada que hacer.
            let handled = HUD.with(|h| {
                let Ok(mut h) = h.try_borrow_mut() else { return false };
                h.as_mut().is_some_and(|h| h.mouse(hwnd, msg, p))
            });
            if handled {
                return LRESULT(0);
            }
        }
        _ => {}
    }
    // SAFETY: lo que no atiende el HUD lo hace Windows como siempre.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Aviso de Windows: una ventana se ha movido o ha cambiado de tamaño.
extern "system" fn moved(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    HUD.with(|h| {
        // Si el HUD está ocupado (el aviso llega mientras repinta), ya lo verá el repaso.
        let Ok(mut h) = h.try_borrow_mut() else { return };
        if let Some(h) = h.as_mut()
            && h.tables.contains_key(&(hwnd.0 as isize))
        {
            h.place(hwnd);
        }
    });
}

/// Repasa las ventanas abiertas: capas nuevas, las que sobran y lo que hay que repintar.
fn scan() {
    let mut windows: Vec<(HWND, String, bool)> = Vec::new();
    // SAFETY: EnumWindows llama a `each` con un puntero a `windows`, que vive hasta que
    // vuelve.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut windows as *mut _ as isize));
    }
    HUD.with(|h| {
        let Ok(mut h) = h.try_borrow_mut() else { return };
        let Some(h) = h.as_mut() else { return };
        let mut alive = Vec::new();
        for (hwnd, title, own) in windows {
            let view = if own { h.source.window(hwnd.0 as isize) } else { h.source.table(&title) };
            let Some(mut view) = view else { continue };
            let key = hwnd.0 as isize;
            alive.push(key);
            if !h.tables.contains_key(&key) {
                match h.overlay_for(hwnd) {
                    Ok(o) => {
                        h.tables.insert(key, o);
                    }
                    Err(_) => continue,
                }
            }
            if let Some(o) = h.tables.get_mut(&key)
                // Mientras se arrastra manda el ratón, no lo guardado.
                && o.drag.is_none()
            {
                if o.popup.is_some_and(|p| !view.seats.iter().any(|s| s.slot == p)) {
                    o.popup = None;
                }
                if view.reset != o.reset {
                    (o.reset, o.popup) = (view.reset, None);
                    o.moved.clear();
                }
                o.defaults = view.seats.iter().map(|s| (s.slot, s.at)).collect();
                for s in &mut view.seats {
                    if let Some(&at) = o.moved.get(&s.slot) {
                        s.at = at;
                    }
                }
                o.view = Some(view);
            }
            h.place(hwnd);
        }
        h.tables.retain(|k, o| {
            let keep = alive.contains(k);
            if !keep {
                // SAFETY: es una ventana nuestra.
                unsafe {
                    let _ = DestroyWindow(o.hwnd);
                }
            }
            keep
        });
    });
}

/// Ventanas visibles de primer nivel con título, menos las capas: con su título y si
/// son de este programa.
extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
    // SAFETY: `out` es el `Vec` que pasa `scan`; solo se leen datos de la ventana.
    unsafe {
        let out = &mut *(out.0 as *mut Vec<(HWND, String, bool)>);
        if !IsWindowVisible(hwnd).as_bool() {
            return true.into();
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        if class[..n] == CLASS.as_wide()[..] {
            return true.into();
        }
        let len = GetWindowTextLengthW(hwnd);
        if len > 0 {
            let mut text = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(hwnd, &mut text) as usize;
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            out.push((hwnd, String::from_utf16_lossy(&text[..n]), pid == GetCurrentProcessId()));
        }
        true.into()
    }
}

fn contains(r: &D2D_RECT_F, p: POINT) -> bool {
    let (x, y) = (p.x as f32, p.y as f32);
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

impl Hud {
    fn overlay_for(&self, table: HWND) -> windows::core::Result<Overlay> {
        // SAFETY: crea una ventana nuestra con la mesa como propietaria.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(table),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            Ok(Overlay {
                hwnd,
                view: None,
                rect: RECT::default(),
                dpi: 96,
                layer: RECT::default(),
                margin: (0, 0),
                painted: None,
                hidden: true,
                popup: None,
                drag: None,
                moved: HashMap::new(),
                defaults: HashMap::new(),
                reset: 0,
                boxes: Vec::new(),
                popup_box: None,
                cells: Vec::new(),
                hover: None,
                over: None,
                tracking: false,
            })
        }
    }

    /// Ratón sobre una capa (coordenadas de la capa). `true` si lo ha atendido.
    fn mouse(&mut self, hwnd: HWND, msg: u32, p: POINT) -> bool {
        let Some((&key, o)) = self.tables.iter_mut().find(|(_, o)| o.hwnd == hwnd) else {
            return false;
        };
        let Some(view) = o.view.as_mut() else { return false };
        // El número que tiene el ratón encima (ninguno mientras se arrastra).
        let hover = match msg {
            WM_MOUSELEAVE => None,
            _ if o.drag.is_some() || msg == WM_LBUTTONDOWN => None,
            _ => o.cells.iter().rev().find(|c| contains(&c.rect, p)).map(|c| c.cell),
        };
        // El panel que tiene el ratón encima y si es en su punto de nota (que sobresale).
        let dot = o.cells.iter().rev().find(|c| c.cell.1 == NOTE && contains(&c.rect, p));
        let dot = dot.map(|c| (c.cell.0, c.rect));
        let over = match msg {
            WM_MOUSELEAVE => None,
            _ if o.popup_box.is_some_and(|r| contains(&r, p)) => None,
            _ => dot
                .map(|(slot, _)| slot)
                .or_else(|| o.boxes.iter().rev().find(|b| contains(&b.rect, p)).map(|b| b.slot)),
        };
        if msg == WM_MOUSELEAVE {
            o.tracking = false;
        } else if !o.tracking {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: ventana nuestra; avisa con `WM_MOUSELEAVE` cuando el ratón se va.
            o.tracking = unsafe { TrackMouseEvent(&mut track).is_ok() };
        }
        let hover_changed = hover != o.hover || over != o.over;
        (o.hover, o.over) = (hover, over);
        let mut write = None;
        match msg {
            WM_MOUSELEAVE => {
                if !hover_changed {
                    return true;
                }
            }
            WM_LBUTTONDOWN => {
                if o.popup_box.is_some_and(|r| contains(&r, p)) {
                    o.popup = None;
                } else if let Some(b) = o.boxes.iter().find(|b| Some(b.slot) == over) {
                    let (w, h) =
                        ((o.rect.right - o.rect.left) as f32, (o.rect.bottom - o.rect.top) as f32);
                    let at =
                        view.seats.iter().find(|s| s.slot == b.slot).map_or((0.0, 0.0), |s| s.at);
                    // Desde donde se ve (si se ha corrido para no salirse, desde ahí).
                    let at = (at.0 + b.shift.0 / w * 100.0, at.1 + b.shift.1 / h * 100.0);
                    let (area, limit) = o.bounds();
                    let (lo_x, hi_x) = span(&area, &limit, b.rect.left, b.rect.right, true);
                    let (lo_y, hi_y) = span(&area, &limit, b.rect.top, b.rect.bottom, false);
                    let range = [lo_x, hi_x, lo_y, hi_y];
                    let note = dot.is_some();
                    o.drag = Some(Drag { slot: b.slot, from: p, at, moved: false, note, range });
                    // SAFETY: ventana nuestra; así llegan los movimientos aunque el ratón
                    // se salga del panel.
                    unsafe {
                        SetCapture(hwnd);
                    }
                    return true;
                } else {
                    return false;
                }
            }
            WM_MOUSEMOVE => {
                let Some(d) = o.drag.as_mut() else {
                    if hover_changed {
                        self.repaint(key);
                    }
                    return hover.is_some() || over.is_some();
                };
                let (dx, dy) = (p.x - d.from.x, p.y - d.from.y);
                if !d.moved && dx * dx + dy * dy < DRAG_PX * DRAG_PX {
                    return true;
                }
                d.moved = true;
                let (w, h) =
                    ((o.rect.right - o.rect.left) as f32, (o.rect.bottom - o.rect.top) as f32);
                let round = |v: f32| (v * 10.0).round() / 10.0;
                let dx = (dx as f32).min(d.range[1]).max(d.range[0]);
                let dy = (dy as f32).min(d.range[3]).max(d.range[2]);
                let at = (round(d.at.0 + dx / w * 100.0), round(d.at.1 + dy / h * 100.0));
                if let Some(s) = view.seats.iter_mut().find(|s| s.slot == d.slot) {
                    s.at = at;
                }
            }
            WM_RBUTTONUP => {
                let Some(slot) =
                    o.boxes.iter().rev().find(|b| contains(&b.rect, p)).map(|b| b.slot)
                else {
                    return false;
                };
                o.moved.remove(&slot);
                if let Some(s) = view.seats.iter_mut().find(|s| s.slot == slot) {
                    s.at = o.defaults.get(&slot).copied().unwrap_or_default();
                }
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                let Some(d) = o.drag.take() else { return false };
                if msg == WM_LBUTTONUP {
                    // SAFETY: suelta el ratón que cogió al pulsar.
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                if d.moved {
                    let at = view.seats.iter().find(|s| s.slot == d.slot).map_or(d.at, |s| s.at);
                    o.moved.insert(d.slot, at);
                } else if msg == WM_LBUTTONUP && d.note {
                    let who = view.seats.iter().find(|s| s.slot == d.slot);
                    write = who.and_then(|s| s.note_to.clone());
                } else if msg == WM_LBUTTONUP {
                    o.popup = if o.popup == Some(d.slot) { None } else { Some(d.slot) };
                }
            }
            _ => return false,
        }
        let at = (o.layer.left + p.x, o.layer.top + p.y);
        if let Some((site, name)) = write {
            self.source.note(site, &name, at);
        }
        self.repaint(key);
        true
    }

    /// Pone la capa sobre la zona de juego de su mesa y la repinta si ha cambiado algo.
    fn place(&mut self, table: HWND) {
        let key = table.0 as isize;
        let Some(o) = self.tables.get_mut(&key) else { return };
        let area = o.view.as_ref().and_then(|v| v.area);
        // SAFETY: consultas sobre una ventana que existe (si no, fallan sin más).
        let (rect, dpi, iconic, work) = unsafe {
            if !IsWindow(Some(table)).as_bool() {
                return;
            }
            let mut r = RECT::default();
            let _ = GetClientRect(table, &mut r);
            let mut p = POINT { x: 0, y: 0 };
            let _ = ClientToScreen(table, &mut p);
            let rect = match area {
                Some([x, y, w, h]) => {
                    RECT { left: p.x + x, top: p.y + y, right: p.x + x + w, bottom: p.y + y + h }
                }
                None => RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom },
            };
            let mut info =
                MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let monitor = MonitorFromWindow(table, MONITOR_DEFAULTTONEAREST);
            let work =
                if GetMonitorInfoW(monitor, &mut info).as_bool() { info.rcWork } else { rect };
            // La escala de la pantalla donde está la mesa, no la de su ventana: si la sala
            // no se adapta a cada pantalla, Windows le da la de la principal (con 125 % en
            // el portátil y 100 % en otra, los paneles saldrían un 25 % más grandes allí).
            let (mut dx, mut dy) = (0, 0);
            let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() {
                dx
            } else {
                GetDpiForWindow(table)
            };
            (rect, dpi.max(96), IsIconic(table).as_bool(), work)
        };
        let empty = rect.right - rect.left < 50 || rect.bottom - rect.top < 50;
        if iconic || empty {
            if !o.hidden {
                // SAFETY: ventana nuestra.
                unsafe {
                    let _ = ShowWindow(o.hwnd, SW_HIDE);
                }
                o.hidden = true;
            }
            return;
        }
        (o.rect, o.dpi) = (rect, dpi);
        if o.view.is_none() {
            return;
        }
        let hwnd = o.hwnd;
        // Si al pintar resulta que los paneles necesitan más margen, otra vez.
        for _ in 0..2 {
            let Some(o) = self.tables.get_mut(&key) else { return };
            let (mx, my) = o.margin;
            o.layer = RECT {
                left: (rect.left - mx).max(work.left.min(rect.left)),
                top: (rect.top - my).max(work.top.min(rect.top)),
                right: (rect.right + mx).min(work.right.max(rect.right)),
                bottom: (rect.bottom + my).min(work.bottom.max(rect.bottom)),
            };
            let layer = o.layer;
            let look = self.look(key);
            if self.tables.get(&key).is_some_and(|o| o.painted == look) {
                // Solo se ha movido: se mueve la capa, sin repintar.
                // SAFETY: ventana nuestra.
                unsafe {
                    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                    let _ = SetWindowPos(hwnd, None, layer.left, layer.top, 0, 0, flags);
                }
                break;
            }
            if !self.repaint(key) {
                break;
            }
        }
        let Some(o) = self.tables.get_mut(&key) else { return };
        // SAFETY: ventanas que existen; la nuestra se pone justo encima de su mesa.
        unsafe {
            if o.hidden {
                let _ = ShowWindow(o.hwnd, SW_SHOWNOACTIVATE);
                o.hidden = false;
            }
            // Justo encima de su mesa: ni debajo, ni encima de otras mesas que la tapen.
            let above = GetWindow(table, GW_HWNDPREV).ok();
            if above != Some(o.hwnd) {
                let after = above.unwrap_or(HWND_TOP);
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                let _ = SetWindowPos(o.hwnd, Some(after), 0, 0, 0, 0, flags);
            }
        }
    }

    fn look(&self, key: isize) -> Option<Look> {
        let o = self.tables.get(&key)?;
        Some(Look {
            width: o.rect.right - o.rect.left,
            height: o.rect.bottom - o.rect.top,
            layer: (o.layer.right - o.layer.left, o.layer.bottom - o.layer.top),
            offset: (o.rect.left - o.layer.left, o.rect.top - o.layer.top),
            dpi: o.dpi,
            view: o.view.clone()?,
            popup: o.popup,
            hover: o.hover,
            over: o.over,
        })
    }

    /// Vuelve a pintar una capa con lo que tiene ahora. `true` si los paneles necesitan
    /// más margen del que tiene (ya agrandado: hay que colocarla otra vez).
    fn repaint(&mut self, key: isize) -> bool {
        let Some(look) = self.look(key) else { return false };
        let Some(o) = self.tables.get(&key) else { return false };
        let (hwnd, layer) = (o.hwnd, o.layer);
        let Ok(Hits { boxes, popup_box, cells }) = self.paint(hwnd, layer, &look) else {
            return false;
        };
        let Some(o) = self.tables.get_mut(&key) else { return false };
        let need = boxes.iter().fold((0, 0), |(x, y), b| {
            let r = b.rect;
            let (w, h) = ((r.right - r.left).ceil() as i32, (r.bottom - r.top).ceil() as i32);
            (x.max(w + 4), y.max(h + 4))
        });
        (o.boxes, o.popup_box, o.cells) = (boxes, popup_box, cells);
        o.painted = Some(look);
        if need.0 > o.margin.0 || need.1 > o.margin.1 {
            o.margin = (need.0.max(o.margin.0), need.1.max(o.margin.1));
            return true;
        }
        false
    }

    /// Pinta en un mapa de bits del tamaño de la capa y se lo da a Windows. Devuelve
    /// dónde quedan los paneles y lo abierto.
    fn paint(&self, hwnd: HWND, rect: RECT, look: &Look) -> windows::core::Result<Hits> {
        let (w, h) = look.layer;
        // SAFETY: objetos GDI creados aquí y borrados al final; el mapa de bits vive
        // mientras Direct2D pinta en él y Windows lo copia.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap: HBITMAP =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let old = SelectObject(dc, HGDIOBJ(bitmap.0));
            let result = self.draw(dc, look).and_then(|hits| {
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    hwnd,
                    Some(screen),
                    Some(&POINT { x: rect.left, y: rect.top }),
                    Some(&SIZE { cx: w, cy: h }),
                    Some(dc),
                    Some(&POINT { x: 0, y: 0 }),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )?;
                Ok(hits)
            });
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            result
        }
    }

    fn draw(&self, dc: HDC, look: &Look) -> windows::core::Result<Hits> {
        let (w, h, dpi, view) = (look.width, look.height, look.dpi, &look.view);
        let (lw, lh) = look.layer;
        let (ox, oy) = (look.offset.0 as f32, look.offset.1 as f32);
        let area = D2D_RECT_F { left: ox, top: oy, right: ox + w as f32, bottom: oy + h as f32 };
        let limit = D2D_RECT_F { left: 0.0, top: 0.0, right: lw as f32, bottom: lh as f32 };
        let t = &self.target;
        let mut boxes = Vec::new();
        let mut popup_box = None;
        let mut cells = Vec::new();
        // SAFETY: dibujo con Direct2D sobre `dc`, que tiene seleccionado el mapa de bits.
        unsafe {
            t.BindDC(dc, &RECT { left: 0, top: 0, right: lw, bottom: lh })?;
            t.BeginDraw();
            t.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            // Como en la página (`BASE_PX` a escala 100 %), algo mayor o menor con la mesa
            // y con el tamaño que diga cada HUD.
            let table = view
                .scale
                .unwrap_or_else(|| (w as f32 * 96.0 / dpi as f32 / 820.0).clamp(0.75, 1.4));
            let px = BASE_PX * dpi as f32 / 96.0 * table;
            let n = view.max_seats.max(2) as f32;
            let (wf, hf) = (w as f32, h as f32);
            for s in &view.seats {
                let (dx, dy) = (s.at.0 / 100.0 * wf, s.at.1 / 100.0 * hf);
                let place = match s.anchor {
                    Some((x, y, above)) => Place {
                        cx: ox + x + dx,
                        cy: oy + y + dy,
                        below: above,
                        gap: 0.0,
                        area,
                        limit,
                    },
                    None => {
                        let angle =
                            std::f32::consts::FRAC_PI_2 + s.slot as f32 / n * std::f32::consts::TAU;
                        let cx = ox + wf * (0.5 + angle.cos() * 0.40) + dx;
                        let cy = oy + hf * (0.5 + angle.sin() * 0.37) + dy;
                        // Abajo, encima del asiento; arriba, debajo: siempre hacia el centro.
                        // Los HUD en rejilla son altos: en los asientos de los lados van hacia
                        // fuera (encima si el asiento está arriba, debajo si está abajo), para
                        // no pisarse con el del otro asiento del mismo lado.
                        let side = s.panel.grid && angle.cos().abs() > 0.6;
                        let below = if side { angle.sin() < 0.0 } else { angle.sin() > 0.2 };
                        Place { cx, cy, below, gap: hf * 0.05, area, limit }
                    }
                };
                let size = px * s.panel.size;
                let mut mine = Vec::new();
                if let Ok((rect, shift)) = self.panel(&place, size, &s.panel, &mut mine) {
                    cells.extend(
                        mine.into_iter()
                            .map(|(line, k, rect)| CellBox { cell: (s.slot, line, k), rect }),
                    );
                    // Con nota: un punto ámbar en la esquina; con el ratón encima, la nota
                    // (va después de los números: si se pisan, gana la nota). Con el ratón
                    // en el panel sale más grande, para pulsarlo, y también sin nota: hueco
                    // y con un «+».
                    let (written, over) = (!s.panel.note.is_empty(), look.over == Some(s.slot));
                    if written || s.note_to.is_some() {
                        let r = (size * 0.3).max(3.0);
                        let (x, y) = (rect.right - r * 0.4, rect.top + r * 0.4);
                        let big = if over && s.note_to.is_some() { r * 1.6 } else { r };
                        let dot = D2D1_ELLIPSE {
                            point: windows_numerics::Vector2 { X: x, Y: y },
                            radiusX: big,
                            radiusY: big,
                        };
                        if let (Ok(amber), Ok(dark)) =
                            (self.brush(0xf3b33d, 1.0), self.brush(0x0a0e0c, 0.95))
                        {
                            if written {
                                t.FillEllipse(&dot, &amber);
                                t.DrawEllipse(&dot, &dark, 1.0, None);
                            } else if over {
                                t.FillEllipse(&dot, &dark);
                                t.DrawEllipse(&dot, &amber, (big * 0.18).max(1.0), None);
                                let (long, thin) = (big * 0.5, (big * 0.1).max(0.5));
                                for (w, h) in [(long, thin), (thin, long)] {
                                    let bar = D2D_RECT_F {
                                        left: x - w,
                                        top: y - h,
                                        right: x + w,
                                        bottom: y + h,
                                    };
                                    t.FillRectangle(&bar, &amber);
                                }
                            }
                        }
                        let k = r * 1.8;
                        let hit =
                            D2D_RECT_F { left: x - k, top: y - k, right: x + k, bottom: y + k };
                        cells.push(CellBox { cell: (s.slot, NOTE, 0), rect: hit });
                    }
                    boxes.push(Drawn { slot: s.slot, rect, shift });
                }
            }
            if let Some(s) = look.popup.and_then(|p| view.seats.iter().find(|s| s.slot == p)) {
                popup_box = self.popup(&area, px / BASE_PX, s).ok();
            }
            if let Some((slot, line, k)) = look.hover
                && let Some(s) = view.seats.iter().find(|s| s.slot == slot)
                && let Some(at) = cells.iter().find(|c| c.cell == (slot, line, k))
            {
                let scale = dpi as f32 / 96.0;
                if line == NOTE {
                    let mut lines = vec![format!("Nota · {}", s.name)];
                    if !s.panel.note.is_empty() {
                        lines.push(s.panel.note.clone());
                    }
                    if s.note_to.is_some() {
                        let what = if lines.len() > 1 { "cambiarla" } else { "escribirla" };
                        lines.push(format!("Clic para {what}"));
                    }
                    let _ = self.tip(&at.rect, &limit, scale, &lines, true);
                } else if let Some(c) = s.panel.lines.get(line).and_then(|l| l.get(k)) {
                    let _ = self.tip(&at.rect, &limit, scale, &tip_lines(c), false);
                }
            }
            t.EndDraw(None, None)?;
        }
        Ok(Hits { boxes, popup_box, cells })
    }

    fn brush(&self, c: u32, a: f32) -> windows::core::Result<ID2D1SolidColorBrush> {
        let f = |s: u32| ((c >> s) & 255) as f32 / 255.0;
        // SAFETY: objeto de Direct2D de este hilo.
        unsafe {
            self.target.CreateSolidColorBrush(&D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a }, None)
        }
    }

    fn format(
        &self,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
    ) -> windows::core::Result<IDWriteTextFormat> {
        // SAFETY: objeto de DirectWrite de este hilo.
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                FONT,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("es-es"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(format)
        }
    }

    /// Un texto preparado para pintar, medido como lo pinta Windows: con las letras
    /// ajustadas a los píxeles (`GDI_CLASSIC`), medirlo de otra forma deja huecos raros
    /// entre letras («alm endruco»).
    fn layout(
        &self,
        text: &[u16],
        format: &IDWriteTextFormat,
        width: f32,
        height: f32,
    ) -> windows::core::Result<IDWriteTextLayout> {
        // SAFETY: objeto de DirectWrite de este hilo.
        unsafe {
            self.dwrite.CreateGdiCompatibleTextLayout(text, format, width, height, 1.0, None, false)
        }
    }

    /// Un texto en una línea, recortado a `width`; a la derecha si `right`.
    fn text(
        &self,
        text: &str,
        at: (f32, f32),
        width: f32,
        format: &IDWriteTextFormat,
        color: (u32, f32),
        right: bool,
    ) -> windows::core::Result<()> {
        let text: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: objetos de Direct2D/DirectWrite de este hilo.
        unsafe {
            let layout = self.layout(&text, format, width.max(1.0), 1000.0)?;
            if right {
                layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            }
            let origin = windows_numerics::Vector2 { X: at.0, Y: at.1 };
            let brush = self.brush(color.0, color.1)?;
            self.target.DrawTextLayout(origin, &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    /// Un panel: líneas de números con su color, en una caja oscura. Devuelve la caja y
    /// lo que se ha corrido para no salirse.
    fn panel(
        &self,
        at: &Place,
        px: f32,
        panel: &Panel,
        cells: &mut Vec<(usize, usize, D2D_RECT_F)>,
    ) -> windows::core::Result<Fitted> {
        if panel.grid {
            return self.grid(at, px * 0.92, panel, cells);
        }
        let Place { cx, cy, below, gap, .. } = *at;
        let t = &self.target;
        // SAFETY: llamadas a Direct2D/DirectWrite con objetos válidos de este hilo.
        unsafe {
            let format = self.format(px, DWRITE_FONT_WEIGHT_BOLD)?;
            let mut lines: Vec<(IDWriteTextLayout, f32, f32)> = Vec::new();
            // Dónde empieza y cuánto mide cada número dentro de su línea.
            let mut spans: Vec<Vec<(u32, u32)>> = Vec::new();
            for line in &panel.lines {
                let mut text: Vec<u16> = Vec::new();
                let mut ranges = Vec::new();
                let mut numbers = Vec::new();
                for c in line {
                    let before: Vec<u16> = c.before.encode_utf16().collect();
                    ranges.push((text.len() as u32, before.len() as u32, None));
                    text.extend(before);
                    let value: Vec<u16> = c.text.encode_utf16().collect();
                    numbers.push((text.len() as u32, value.len() as u32));
                    ranges.push((
                        text.len() as u32,
                        value.len() as u32,
                        Some((color_of(c), c.weak)),
                    ));
                    text.extend(value);
                }
                let layout = self.layout(&text, &format, 4000.0, 4000.0)?;
                for (start, length, tone) in ranges {
                    if length == 0 {
                        continue;
                    }
                    let range = DWRITE_TEXT_RANGE { startPosition: start, length };
                    let b = match tone {
                        None => {
                            layout.SetFontWeight(DWRITE_FONT_WEIGHT_NORMAL, range)?;
                            self.brush(0x78857e, 1.0)?
                        }
                        Some((color, weak)) => self.brush(color, alpha(weak))?,
                    };
                    layout.SetDrawingEffect(&b.cast::<windows::core::IUnknown>()?, range)?;
                }
                let mut m = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut m)?;
                lines.push((layout, m.widthIncludingTrailingWhitespace, m.height.ceil()));
                spans.push(numbers);
            }
            let pad = (px * 0.6, px * 0.2);
            let width = lines.iter().map(|l| l.1).fold(0.0, f32::max) + 2.0 * pad.0;
            let height = lines.iter().map(|l| l.2).sum::<f32>() + 2.0 * pad.1;
            let top = if below { cy - gap - height } else { cy + gap };
            let (rect, shift) = at.fit(cx - width / 2.0, top, width, height);
            let (left, top) = (rect.left, rect.top);
            let r = D2D1_ROUNDED_RECT { rect, radiusX: px * 0.45, radiusY: px * 0.45 };
            t.FillRoundedRectangle(&r, &self.brush(0x0a0e0c, 0.88)?);
            t.DrawRoundedRectangle(&r, &self.brush(0xffffff, 0.14)?, 1.0, None);
            let text = self.brush(0xe9efeb, 1.0)?;
            let x = (left + pad.0).round();
            let mut y = (top + pad.1).round();
            for (i, ((layout, _, lh), numbers)) in lines.iter().zip(&spans).enumerate() {
                let origin = windows_numerics::Vector2 { X: x, Y: y };
                t.DrawTextLayout(origin, layout, &text, D2D1_DRAW_TEXT_OPTIONS_NONE);
                for (k, &(start, length)) in numbers.iter().enumerate() {
                    let mut m = [DWRITE_HIT_TEST_METRICS::default(); 2];
                    let mut n = 0;
                    if length > 0
                        && layout
                            .HitTestTextRange(start, length, x, y, Some(&mut m[..]), &mut n)
                            .is_ok()
                        && n > 0
                    {
                        let m = m[0];
                        let rect = D2D_RECT_F {
                            left: m.left,
                            top: m.top,
                            right: m.left + m.width,
                            bottom: m.top + m.height,
                        };
                        cells.push((i, k, rect));
                    }
                }
                y += lh;
            }
            Ok((rect, shift))
        }
    }

    /// Un panel en rejilla (los HUD grandes): cada número en su columna, con el color de
    /// su celda y, si se sale de lo esperado, una marca detrás (azul por debajo, roja por
    /// encima). El nick empieza en su columna y ocupa lo que necesite.
    fn grid(
        &self,
        at: &Place,
        px: f32,
        panel: &Panel,
        cells_out: &mut Vec<(usize, usize, D2D_RECT_F)>,
    ) -> windows::core::Result<Fitted> {
        let Place { cx, cy, below, gap, .. } = *at;
        let t = &self.target;
        // SAFETY: llamadas a Direct2D/DirectWrite con objetos válidos de este hilo.
        unsafe {
            let format = self.format(px, DWRITE_FONT_WEIGHT_BOLD)?;
            let mut cells: Vec<Vec<(IDWriteTextLayout, f32, f32)>> = Vec::new();
            for line in &panel.lines {
                let mut row = Vec::new();
                for c in line {
                    let text: Vec<u16> = c.text.encode_utf16().collect();
                    let layout = self.layout(&text, &format, 4000.0, 4000.0)?;
                    let mut m = DWRITE_TEXT_METRICS::default();
                    layout.GetMetrics(&mut m)?;
                    row.push((layout, m.widthIncludingTrailingWhitespace, m.height));
                }
                cells.push(row);
            }
            let cols = panel.lines.iter().map(Vec::len).max().unwrap_or(0);
            let spans: Vec<Vec<(usize, usize)>> =
                panel.lines.iter().map(|l| grid_columns(l, cols)).collect();
            let mut col_w = vec![px * 1.2; cols];
            for ((line, row), span) in panel.lines.iter().zip(&cells).zip(&spans) {
                for ((c, cell), &(j, _)) in line.iter().zip(row).zip(span) {
                    if c.value != Value::Name {
                        col_w[j] = col_w[j].max(cell.1);
                    }
                }
            }
            let (pad, cgap) = ((px * 0.55, px * 0.25), px * 0.5);
            // Un nick con celdas detrás que no cabe en sus columnas ensancha la última.
            for ((line, row), span) in panel.lines.iter().zip(&cells).zip(&spans) {
                for (k, ((c, cell), &(j, n))) in line.iter().zip(row).zip(span).enumerate() {
                    if c.value == Value::Name && k + 1 < line.len() {
                        let room = col_w[j..j + n].iter().sum::<f32>() + cgap * (n - 1) as f32;
                        if cell.1 > room {
                            col_w[j + n - 1] += cell.1 - room;
                        }
                    }
                }
            }
            let x_of = |j: usize| col_w[..j].iter().sum::<f32>() + cgap * j as f32;
            let mut inner = x_of(cols) - cgap;
            for ((line, row), span) in panel.lines.iter().zip(&cells).zip(&spans) {
                for ((c, cell), &(j, _)) in line.iter().zip(row).zip(span) {
                    if c.value == Value::Name {
                        inner = inner.max(x_of(j) + cell.1);
                    }
                }
            }
            let row_h: Vec<f32> = cells
                .iter()
                .map(|r| r.iter().map(|c| c.2).fold(px * 1.25, f32::max).ceil())
                .collect();
            let width = inner + 2.0 * pad.0;
            let height = row_h.iter().sum::<f32>() + 2.0 * pad.1;
            let top = if below { cy - gap - height } else { cy + gap };
            let (rect, shift) = at.fit(cx - width / 2.0, top, width, height);
            let (left, top) = (rect.left, rect.top);
            let r = D2D1_ROUNDED_RECT { rect, radiusX: px * 0.45, radiusY: px * 0.45 };
            t.FillRoundedRectangle(&r, &self.brush(0x0a0e0c, 0.9)?);
            t.DrawRoundedRectangle(&r, &self.brush(0xffffff, 0.14)?, 1.0, None);
            let mut y = (top + pad.1).round();
            let rows = panel.lines.iter().zip(&cells).zip(&row_h).zip(&spans);
            for (i, (((line, row), h), span)) in rows.enumerate() {
                for (k, ((c, (layout, w, lh)), &(j, _))) in
                    line.iter().zip(row).zip(span).enumerate()
                {
                    let x = left + pad.0 + x_of(j);
                    let x = if c.value == Value::Name { x } else { x + (col_w[j] - w) / 2.0 };
                    // En píxeles enteros: así el texto sale nítido.
                    let (x, ty) = (x.round(), (y + (h - lh) / 2.0).round());
                    let cell_w = if c.value == Value::Name { *w } else { col_w[j].max(*w) };
                    let cx = if c.value == Value::Name { x } else { x - (cell_w - w) / 2.0 };
                    cells_out.push((
                        i,
                        k,
                        D2D_RECT_F { left: cx, top: y, right: cx + cell_w, bottom: y + h },
                    ));
                    if c.color.is_some() && c.out != 0 && !c.weak {
                        let back = if c.out < 0 { 0x1f5fbf } else { 0xc22a2a };
                        let mark = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x - px * 0.18,
                                top: ty + lh * 0.08,
                                right: x + w + px * 0.18,
                                bottom: ty + lh * 0.95,
                            },
                            radiusX: px * 0.25,
                            radiusY: px * 0.25,
                        };
                        t.FillRoundedRectangle(&mark, &self.brush(back, 0.55)?);
                    }
                    let brush = self.brush(color_of(c), alpha(c.weak))?;
                    let origin = windows_numerics::Vector2 { X: x, Y: ty };
                    t.DrawTextLayout(origin, layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
                y += h;
            }
            Ok((rect, shift))
        }
    }

    /// Todo lo del jugador, por apartados, en medio de la mesa (`area`, como `.hudpop` en
    /// la página). `s` es la escala: 1 a 100 % con una mesa de tamaño normal.
    fn popup(
        &self,
        area: &D2D_RECT_F,
        s: f32,
        seat: &SeatView,
    ) -> windows::core::Result<D2D_RECT_F> {
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let (pad_x, pad_y, gap_x, gap_y) = (14.0 * s, 10.0 * s, 20.0 * s, 8.0 * s);
        let width = (620.0 * s).min(w * 0.94);
        let inner = width - 2.0 * pad_x;
        let cols = (((inner + gap_x) / (175.0 * s + gap_x)) as usize).max(1);
        let col = (inner - gap_x * (cols - 1) as f32) / cols as f32;
        let (title_h, head_h, row_h) = (13.0 * s * 1.45, 10.5 * s * 1.5, 12.0 * s * 1.4);
        let sections = &seat.panel.sections;
        let rows: Vec<f32> = sections
            .chunks(cols)
            .map(|row| {
                row.iter().map(|x| head_h + x.items.len() as f32 * row_h).fold(0.0, f32::max)
            })
            .collect();
        let hint_h = 11.0 * s * 1.5;
        let height = (2.0 * pad_y
            + title_h
            + 6.0 * s
            + rows.iter().sum::<f32>()
            + gap_y * rows.len().saturating_sub(1) as f32
            + gap_y
            + hint_h)
            .min(h * 0.94);
        let (left, top) = (area.left + (w - width) / 2.0, area.top + (h - height) / 2.0);
        let rect = D2D_RECT_F { left, top, right: left + width, bottom: top + height };
        // SAFETY: dibujo con Direct2D entre `BeginDraw` y `EndDraw` (en `draw`).
        unsafe {
            let r = D2D1_ROUNDED_RECT { rect, radiusX: 10.0 * s, radiusY: 10.0 * s };
            self.target.FillRoundedRectangle(&r, &self.brush(0x0a0e0c, 0.96)?);
            self.target.DrawRoundedRectangle(&r, &self.brush(0xffffff, 0.18)?, 1.0, None);
        }
        let name = self.format(13.0 * s, DWRITE_FONT_WEIGHT_BOLD)?;
        let head = self.format(10.5 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let label = self.format(12.0 * s, DWRITE_FONT_WEIGHT_NORMAL)?;
        let value = self.format(12.0 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        self.text(&seat.name, (left + pad_x, top + pad_y), inner, &name, (0xe9efeb, 1.0), false)?;
        let mut y = top + pad_y + title_h + 6.0 * s;
        let bottom = rect.bottom - pad_y - hint_h - gap_y;
        for (row, row_h_total) in sections.chunks(cols).zip(&rows) {
            for (i, sec) in row.iter().enumerate() {
                let x = left + pad_x + i as f32 * (col + gap_x);
                let mut yy = y;
                self.text(&sec.title.to_uppercase(), (x, yy), col, &head, (0x8d9a93, 1.0), false)?;
                yy += head_h;
                for c in &sec.items {
                    if yy + row_h > bottom {
                        break;
                    }
                    let (count_w, value_w, gap) = (42.0 * s, 32.0 * s, 6.0 * s);
                    let label_w = col - count_w - value_w - 2.0 * gap;
                    self.text(&c.short, (x, yy), label_w, &label, (0xc9d3ce, 1.0), false)?;
                    let tone = (color_of(c), alpha(c.weak));
                    self.text(&c.text, (x + label_w + gap, yy), value_w, &value, tone, true)?;
                    let count = if c.value == Value::Af { String::new() } else { count_text(c) };
                    self.text(
                        &count,
                        (x + col - count_w, yy),
                        count_w,
                        &label,
                        (0x78857e, 1.0),
                        true,
                    )?;
                    yy += row_h;
                }
            }
            y += row_h_total + gap_y;
        }
        let hint = self.format(11.0 * s, DWRITE_FONT_WEIGHT_NORMAL)?;
        let text =
            "Clic aquí para cerrar · arrastra un panel para moverlo · botón derecho: a su sitio";
        self.text(text, (left + pad_x, bottom + gap_y), inner, &hint, (0x78857e, 1.0), false)?;
        Ok(rect)
    }
}

/// Dónde quedan los paneles, lo abierto y cada número.
struct Hits {
    boxes: Vec<Drawn>,
    popup_box: Option<D2D_RECT_F>,
    cells: Vec<CellBox>,
}

/// Letra de los paneles: Arial en negrita se ve nítida en tamaños pequeños, como en
/// PokerTracker. La página usa la misma (`.hudbox` en `style.css`).
const FONT: windows::core::PCWSTR = w!("Arial");

/// Tamaño de la letra de los paneles a escala 100 %, con una mesa normal y el HUD a su
/// tamaño normal (en la página, `--hud-px`).
const BASE_PX: f32 = 13.0;

/// Lo que se dice de un número al pasar el ratón: qué es y con cuántas ocasiones.
fn tip_lines(c: &Shown) -> Vec<String> {
    let num = |n: u32| {
        let digits = n.to_string();
        let mut out = String::new();
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push('.');
            }
            out.push(ch);
        }
        out
    };
    let pct = |x: f64| {
        let t = format!("{x:.1}");
        t.strip_suffix(".0").unwrap_or(&t).replace('.', ",")
    };
    let expected = c
        .expected
        .map(|(lo, hi)| format!(" · se espera de {} a {} %", pct(lo), pct(hi)))
        .unwrap_or_default();
    let count = match c.value {
        Value::Name | Value::Unknown => String::new(),
        Value::Hands => format!("{} manos", num(c.count)),
        Value::Bb100 => format!("En {} manos", num(c.count)),
        Value::Af => {
            format!("{} apuestas y subidas, {} igualadas{expected}", num(c.done), num(c.count))
        }
        Value::Stat(_) | Value::Derived(_) => {
            format!("{} de {} veces{expected}", num(c.done), num(c.count))
        }
    };
    [c.short.clone(), c.name.clone(), count].into_iter().filter(|l| !l.is_empty()).collect()
}

/// La caja de un panel y lo que se ha corrido para no salirse.
type Fitted = (D2D_RECT_F, (f32, f32));

impl Hud {
    /// La ayuda de un número o de una nota (`cell`, donde está pintado): encima de él, o
    /// debajo si no cabe, sin salirse de la capa. `s` es la escala de la pantalla. La
    /// primera línea va en negrita; con `wrap`, las demás se parten en varias líneas
    /// (una nota larga).
    fn tip(
        &self,
        cell: &D2D_RECT_F,
        limit: &D2D_RECT_F,
        s: f32,
        lines: &[String],
        wrap: bool,
    ) -> windows::core::Result<()> {
        if lines.len() < 2 {
            return Ok(());
        }
        let t = &self.target;
        let (pad_x, pad_y, gap) = ((9.0 * s).round(), (6.0 * s).round(), (4.0 * s).round());
        let title = self.format(13.0 * s, DWRITE_FONT_WEIGHT_BOLD)?;
        let body = self.format(12.0 * s, DWRITE_FONT_WEIGHT_NORMAL)?;
        // Lo que ocupa como mucho una nota a lo ancho, sin salirse de la capa.
        let wide = (300.0 * s).min(limit.right - limit.left - 24.0 * s).max(60.0);
        // SAFETY: llamadas a Direct2D/DirectWrite con objetos válidos de este hilo.
        unsafe {
            if wrap {
                body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            }
            let mut laid = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let text: Vec<u16> = line.encode_utf16().collect();
                let format = if i == 0 { &title } else { &body };
                let width = if wrap && i > 0 { wide } else { 4000.0 };
                let layout = self.layout(&text, format, width, 4000.0)?;
                let mut m = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut m)?;
                laid.push((layout, m.widthIncludingTrailingWhitespace.ceil(), m.height.ceil()));
            }
            let width = laid.iter().map(|l| l.1).fold(0.0, f32::max) + 2.0 * pad_x;
            let height = laid.iter().map(|l| l.2).sum::<f32>() + 2.0 * pad_y;
            let mid = (cell.left + cell.right) / 2.0;
            let left = (mid - width / 2.0).min(limit.right - width - 2.0).max(limit.left + 2.0);
            let top = if cell.top - gap - height >= limit.top + 2.0 {
                cell.top - gap - height
            } else {
                (cell.bottom + gap).min(limit.bottom - height - 2.0)
            };
            let (left, top) = (left.round(), top.round());
            let rect = D2D_RECT_F { left, top, right: left + width, bottom: top + height };
            let r = D2D1_ROUNDED_RECT { rect, radiusX: 6.0 * s, radiusY: 6.0 * s };
            t.FillRoundedRectangle(&r, &self.brush(0x1b201d, 0.97)?);
            t.DrawRoundedRectangle(&r, &self.brush(0xffffff, 0.22)?, 1.0, None);
            let colors = [0xffffff, 0xc9d3ce, 0x8d9a93];
            let mut y = top + pad_y;
            for (i, (layout, _, h)) in laid.iter().enumerate() {
                let brush = self.brush(colors[i.min(2)], 1.0)?;
                let origin = windows_numerics::Vector2 { X: left + pad_x, Y: y };
                t.DrawTextLayout(origin, layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                y += h;
            }
        }
        Ok(())
    }
}

/// Las ocasiones, con puntos de millar como en la página.
fn count_text(c: &Shown) -> String {
    let digits = c.count.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

/// Pocas ocasiones: el número se ve apagado.
fn alpha(weak: bool) -> f32 {
    if weak { 0.45 } else { 1.0 }
}

/// Dónde va un panel: el centro del asiento, si va encima del asiento (`below`) o
/// debajo, a qué distancia, la mesa y la capa (en píxeles de la capa).
#[derive(Clone, Copy)]
struct Place {
    cx: f32,
    cy: f32,
    below: bool,
    gap: f32,
    area: D2D_RECT_F,
    limit: D2D_RECT_F,
}

impl Place {
    /// La caja de un panel puesta donde se pide, corrida lo justo para que no salga de la
    /// mesa más de lo que mide ni de la capa; y lo que se ha corrido.
    fn fit(&self, left: f32, top: f32, width: f32, height: f32) -> Fitted {
        let (lo_x, hi_x) = span(&self.area, &self.limit, left, left + width, true);
        let (lo_y, hi_y) = span(&self.area, &self.limit, top, top + height, false);
        let (dx, dy) = (0f32.min(hi_x).max(lo_x), 0f32.min(hi_y).max(lo_y));
        let rect = D2D_RECT_F {
            left: left + dx,
            top: top + dy,
            right: left + dx + width,
            bottom: top + dy + height,
        };
        (rect, (dx, dy))
    }
}

/// Cuánto puede moverse (mínimo y máximo) una caja de `from` a `to`, en horizontal o en
/// vertical, sin salir de la mesa más de lo que mide ella misma ni de la capa.
fn span(area: &D2D_RECT_F, limit: &D2D_RECT_F, from: f32, to: f32, x: bool) -> (f32, f32) {
    let size = to - from;
    let (a0, a1, l0, l1) = if x {
        (area.left, area.right, limit.left, limit.right)
    } else {
        (area.top, area.bottom, limit.top, limit.bottom)
    };
    let lo = (a0 - size).max(l0 + 2.0);
    let hi = a1.min(l1 - size - 2.0);
    (lo - from, (hi - from).max(lo - from))
}

impl Overlay {
    /// La mesa y la capa, en píxeles de la capa.
    fn bounds(&self) -> (D2D_RECT_F, D2D_RECT_F) {
        let (r, l) = (self.rect, self.layer);
        let (ox, oy) = ((r.left - l.left) as f32, (r.top - l.top) as f32);
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let area = D2D_RECT_F { left: ox, top: oy, right: ox + w, bottom: oy + h };
        let (lw, lh) = ((l.right - l.left) as f32, (l.bottom - l.top) as f32);
        (area, D2D_RECT_F { left: 0.0, top: 0.0, right: lw, bottom: lh })
    }
}

/// El color propio de la celda o, si no tiene, el de su tono.
fn color_of(c: &Shown) -> u32 {
    c.color.unwrap_or_else(|| tone_color(c.tone))
}

/// Los mismos colores que en la página (`.t0`…`.t4` de `style.css`).
fn tone_color(t: Tone) -> u32 {
    match t {
        Tone::Plain => 0xe9efeb,
        Tone::Low => 0x6cb2ff,
        Tone::Normal => 0x58d68d,
        Tone::High => 0xffbf47,
        Tone::VeryHigh => 0xff6464,
    }
}
