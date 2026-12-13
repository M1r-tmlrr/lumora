$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$cargoHome = (Resolve-Path $cargoHome).Path.TrimEnd('\')
$fso = New-Object -ComObject Scripting.FileSystemObject
$cargoShort = $fso.GetFolder($cargoHome).ShortPath.TrimEnd('\')
$homeDir = $HOME.TrimEnd('\')

$env:RUSTFLAGS = @(
    "--remap-path-prefix=$homeDir=/home",
    "--remap-path-prefix=$cargoHome\registry\src=/crates",
    "--remap-path-prefix=$cargoShort\registry\src=/crates",
    "--remap-path-prefix=$root=/src"
) -join ' '
$env:CFLAGS = "/d1trimfile:$cargoHome\ /d1trimfile:$cargoShort\ /d1trimfile:$root\"
$env:CXXFLAGS = $env:CFLAGS

$cargo = Join-Path $cargoHome 'bin\cargo.exe'
& $cargo build --release @args
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$user = Split-Path -Leaf $homeDir
$bad = $false
Get-ChildItem "$root\target\release\*.exe" | ForEach-Object {
    $bytes = [IO.File]::ReadAllBytes($_.FullName)
    $a = [Text.Encoding]::ASCII.GetString($bytes)
    $u = [Text.Encoding]::Unicode.GetString($bytes)
    if ($a -match [regex]::Escape("\Users\$user") -or $u -match [regex]::Escape("\Users\$user")) {
        Write-Warning "$($_.Name) hala kullanici klasoru yolu iceriyor"; $bad = $true
    } else { Write-Host "$($_.Name): temiz" }
}
if ($bad) { exit 1 }
