# Para las salas: qué hace y qué no hace YAPTracker

Documento para los equipos de seguridad e integridad de las salas, y para cualquiera que quiera
comprobarlo antes de instalarlo. Cada afirmación dice en qué archivo se puede verificar.

## En resumen

YAPTracker hace lo mismo que otros trackers conocidos: lee los historiales de manos que el
programa de la sala ya ha escrito en el disco y enseña estadísticas sobre ellos.

| | |
|---|---|
| Leer los historiales de manos, en archivos de texto | Sí, en solo lectura |
| Leer el título, la posición y el tamaño de las ventanas | Sí, para colocar el HUD |
| Dibujar encima de la mesa, en una ventana propia | Sí |
| Leer la memoria del programa de la sala | No |
| Inyectar código, o modificar sus archivos | No |
| Mirar su tráfico de red | No |
| Capturar o reconocer la imagen de la mesa | No |
| Pulsar botones, mover el ratón o escribir en la mesa | No |
| Recomendar jugadas | No |
| Buscar mesas o asientos | No |
| Compartir manos, o descargar las de otros | No |
| Conectarse a internet | No |

## Qué lee

**Historiales.** Las carpetas que elige el usuario o la que la sala usa por defecto
(`crates/yap-app/src/rooms.rs`). Los archivos se abren solo para leer (`import.rs`, `watch.rs` y
`pt4.rs`, en `crates/yap-core/src`). Las manos entran cuando la sala las escribe, es decir,
**cuando ya han terminado**: el programa no sabe nada de la mano en curso.

Nada impide a un usuario importar archivos que no sean suyos, como en cualquier programa que lee
archivos. No hay ninguna función para conseguirlos ni para intercambiarlos.

**Ventanas.** Con «Mientras juegas» encendido, cada 250 ms recorre las ventanas visibles y mira
su título: si contiene el nombre de una mesa cuyo historial se está escribiendo, pone el HUD
encima (`crates/yap-app/src/tables.rs` y `crates/yap-hud/src/lib.rs`). Está apagado por defecto y
solo mira las mesas de las salas que el usuario ha marcado.

## Cómo se comunica con Windows

El único código que habla con la API de Windows es `crates/yap-hud/src/lib.rs`; en los demás
componentes propios `unsafe` está prohibido o no se usa. Sobre ventanas ajenas solo hace esto:

- `EnumWindows`, `IsWindowVisible`, `IsIconic`, `GetWindowTextW`, `GetClassNameW`,
  `GetClientRect`, `ClientToScreen`, `GetWindow`: ver qué ventanas hay, cómo se titulan y dónde
  están.
- `GetWindowThreadProcessId`: solo para reconocer las ventanas del propio YAPTracker. No se abre
  el proceso de nadie.
- `SetWinEventHook` con `EVENT_OBJECT_LOCATIONCHANGE` y `WINEVENT_OUTOFCONTEXT`: que Windows
  avise cuando una ventana se mueve. En ese modo no se carga nada dentro de otros programas.
- La ventana del HUD se declara «propiedad» de la mesa, para que se minimice con ella. Todas las
  llamadas que mueven, enseñan o pintan ventanas actúan sobre las del propio YAPTracker.

No aparecen `OpenProcess`, `ReadProcessMemory`, `WriteProcessMemory`, `CreateRemoteThread`,
`SetWindowsHookEx`, `SendInput`, `mouse_event`, `keybd_event`, `PostMessage` ni `SendMessage`.
Se comprueba buscando en el código:

```sh
git grep -nE 'OpenProcess|ReadProcessMemory|WriteProcessMemory|CreateRemoteThread|SetWindowsHook|SendInput|mouse_event|keybd_event|PostMessage|SendMessage' -- crates
```

La herramienta de pruebas `yap-sim` dibuja mesas falsas para probar el HUD sin ninguna sala. No
va en el instalable. Tampoco las de `tools/`, que fotografían y mueven ventanas durante el
desarrollo.

## Qué enseña el HUD

Por cada jugador sentado, sus estadísticas (VPIP, PFR, 3-bet…) y la nota que el usuario haya
escrito sobre él. Sale de las manos importadas, que pueden ser de sesiones anteriores. Lo decide
`crates/yap-core/src/hud.rs`:

- No cambia según la mano, las cartas o la calle, porque el programa no las conoce hasta que
  acaba la mano. Los números se actualizan al terminar cada una.
- No dice qué hacer. El color indica si un número es alto o bajo.
- No sale en las mesas rápidas (Snap, Zoom, Go Fast…).
- Un clic en un panel enseña el resto de estadísticas del jugador. La ventana del HUD no coge el
  foco.

## La calculadora de equity

Es una herramienta de estudio, aparte del HUD. Las cartas se ponen a mano o salen de una mano ya
terminada en el reproductor. **No lee las mesas abiertas.** El programa no impide abrirla
mientras se juega; hay salas que prohíben tener cualquier calculadora a la vez, y respetarlo
es responsabilidad del usuario.

## Red y datos

- YAPTracker no abre conexiones, no tiene servidor, cuentas, telemetría ni actualizaciones
  automáticas. La interfaz lleva una política de contenido que solo le permite hablar con el
  propio programa (`csp` en `crates/yap-app/tauri.conf.json`).
- La interfaz se dibuja con WebView2, un componente de Windows que Microsoft actualiza por su
  cuenta. Si el ordenador no lo tiene, el instalador lo descarga de Microsoft.
- `tokio` (con soporte de red) figura entre las dependencias porque lo usa Tauri para sus tareas
  internas. `Cargo.lock` incluye además bibliotecas de otros sistemas operativos, como
  `reqwest`, que no entran en el programa de Windows:
  `cargo tree -p yap-app -i reqwest --target x86_64-pc-windows-msvc` no encuentra nada.
- Todo se guarda en `%LOCALAPPDATA%\YAPTracker`. Las preferencias de la ventana, en
  `%LOCALAPPDATA%\local.yaptracker`.

## Comprobar el instalable

Los instalables de «Releases» los compila GitHub a partir del código de su etiqueta
(`.github/workflows/publicar.yml`). El registro de esa compilación es público, y cada versión
lleva la huella SHA-256 del archivo. También se puede compilar con `tools/installer.ps1`; el
resultado no es idéntico byte a byte. El instalador no está firmado.

Para verlo funcionar sin una cuenta: `yap-sim --speed 10 ORIGEN CARPETA` reproduce historiales en
mesas simuladas, y YAPTracker, vigilando `CARPETA`, les pone el HUD.

Si algo de esto no queda claro, o una sala necesita que alguna función cambie o se pueda
desactivar, abrid una «issue» en el repositorio.
