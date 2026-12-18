# Hace el instalable: target/release/bundle/nsis/YAPTracker_<version>_x64-setup.exe
# uso: powershell -ExecutionPolicy Bypass -File tools/installer.ps1
# Hace falta Node (npx baja la herramienta de Tauri, y ella NSIS).
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }

# Sin esto, los mensajes de error de Rust llevan dentro del .exe las rutas del ordenador
# donde se compila, con el nombre del usuario de Windows. Esta variable sustituye a los
# `rustflags` de .cargo/config.toml: hay que repetir aqui el procesador.
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-Ctarget-cpu=x86-64-v3',
    "--remap-path-prefix=$env:USERPROFILE=home",
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$root=yaptracker"
) -join [char]0x1f
# Sin los HUD propios de quien compila (crates/yap-core/local).
$env:YAP_PUBLIC = '1'

Push-Location "$root\crates\yap-app"
try {
    # cmd: npx escribe por la salida de errores, y PowerShell 5 la trataria como un fallo.
    cmd /c "npx --yes @tauri-apps/cli@2.13.1 build 2>&1"
    if ($LASTEXITCODE) { throw "tauri build ha fallado ($LASTEXITCODE)" }
} finally {
    Pop-Location
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS, Env:YAP_PUBLIC
}

$exe = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$root\target\release\yaptracker.exe"))
foreach ($path in $env:USERPROFILE, $env:USERPROFILE.Replace('\', '/'), $env:USERPROFILE.Replace('\', '\\')) {
    if ($exe.IndexOf($path, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "El .exe lleva dentro la ruta $path" }
}
Get-ChildItem "$root\target\release\bundle\nsis\*-setup.exe" | ForEach-Object {
    "$($_.FullName)  $([math]::Round($_.Length / 1MB, 1)) MB"
    "SHA-256 $((Get-FileHash $_.FullName).Hash)"
}
