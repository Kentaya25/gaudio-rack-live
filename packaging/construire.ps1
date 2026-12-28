# Construit l'installateur de Gaudio Rack Live : dist\Installer-Gaudio-Rack-Live-<version>.exe
# Usage : powershell -File packaging\construire.ps1   (depuis le dossier du projet)
# Prérequis de la version ASIO : LLVM (libclang), voir README.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
if (-not $env:LIBCLANG_PATH -and (Test-Path "C:\Program Files\LLVM\bin")) { $env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin" }
# Le SDK ASIO récent inclut « host/pc/asiolist.h » depuis la racine du SDK : on l'ajoute aux chemins (barres obliques pour bindgen).
$sdk = if ($env:CPAL_ASIO_DIR) { $env:CPAL_ASIO_DIR } else { Join-Path $env:TEMP "asio_sdk" }
$sdk = $sdk.Replace("\", "/")
$env:CXXFLAGS = "-I$sdk"
$env:BINDGEN_EXTRA_CLANG_ARGS = "-I$sdk"

# Un seul numéro de version partout : l'appli, l'installateur et les propriétés des deux exe.
$version = (Select-String Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$autres = @{
    "packaging\installateur\Cargo.toml" = '^version = "(.+)"'
    "assets\app.rc" = 'VALUE "ProductVersion", "(.+)"'
    "packaging\installateur\assets\app.rc" = 'VALUE "ProductVersion", "(.+)"'
}
foreach ($f in $autres.Keys) {
    $v = (Select-String $f -Pattern $autres[$f]).Matches[0].Groups[1].Value
    if ($v -ne $version) { throw "version $v dans $f, $version dans Cargo.toml : mets-les d'accord" }
}
# Le numéro que lit Windows, en quatre chiffres, dans les mêmes fichiers.
$chiffres = ($version -replace "\.", ",") + ",0"
foreach ($f in $autres.Keys | Where-Object { $_ -like "*.rc" }) {
    if (@(Select-String $f -Pattern "^(FILE|PRODUCT)VERSION $chiffres").Count -ne 2) { throw "FILEVERSION ou PRODUCTVERSION de $f : attendu $chiffres" }
}

# Chemins de compilation neutres dans les exe (pas de dossier personnel).
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~ --remap-path-prefix=$root=."
cargo build --release --features asio
if ($LASTEXITCODE) { throw "échec de la compilation" }

# Module « Micro Windows » (gaudio_micro.dll), chargé par le son de Windows. crt-static : il doit marcher
# dans le service audio même sans « Visual C++ Redistributable ». Compilé en dernier : c'est cette DLL qu'on livre.
$flags = $env:RUSTFLAGS
$env:RUSTFLAGS = "$flags -C target-feature=+crt-static"
cargo build --release -p gaudio-micro
if ($LASTEXITCODE) { throw "échec de la compilation du module Micro Windows" }
$env:RUSTFLAGS = $flags

$env:RACKLIVE_PAYLOAD = Join-Path $root "target\release"
cargo build --release --manifest-path packaging\installateur\Cargo.toml
if ($LASTEXITCODE) { throw "échec de la compilation de l'installateur" }

New-Item -ItemType Directory -Force dist | Out-Null
$out = "dist\Installer-Gaudio-Rack-Live-$version.exe"
Copy-Item packaging\installateur\target\release\Installer-Gaudio-Rack-Live.exe $out -Force
$hash = (Get-FileHash $out -Algorithm SHA256).Hash.ToLower()
"$hash  $(Split-Path $out -Leaf)" | Out-File "$out.sha256" -Encoding ascii
"$out  ($([math]::Round((Get-Item $out).Length / 1MB, 1)) Mo)"
"SHA-256 : $hash"