param([switch]$Offline, [switch]$Installer)

$ErrorActionPreference = 'Stop'
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location -LiteralPath $PSScriptRoot
try {
    $env:CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$PSScriptRoot=C:\build\native"+[char]31+"--remap-path-prefix=$env:USERPROFILE=C:\build\user"
    $cargoArgs = @('build', '--release', '--locked')
    if ($Offline) {
        $cargoArgs += '--offline'
    }
    cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed ($LASTEXITCODE)."
    }

    $version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
    $binary = Get-Item -LiteralPath target/release/ehviewer-native.exe
    if ($binary.VersionInfo.ProductVersion -ne $version -or $binary.VersionInfo.FileVersion -ne $version) {
        throw 'Windows version resource and Cargo package version differ.'
    }
    New-Item -ItemType Directory -Force -Path release | Out-Null
    $name = "EhViewer-Windows11-$version-x64.exe"
    $output = Join-Path release $name
    Copy-Item -LiteralPath $binary.FullName -Destination $output -Force
    $files = @($output)
    if ($Installer) {
        $compiler = (Get-Command makensis.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source
        if (!$compiler) {
            $compiler = Join-Path $env:LOCALAPPDATA 'tauri\NSIS\makensis.exe'
        }
        if (!(Test-Path -LiteralPath $compiler -PathType Leaf)) {
            throw 'Install NSIS 3 and add makensis.exe to PATH.'
        }
        & $compiler /V2 "/DVERSION=$version" tools/installer.nsi
        if ($LASTEXITCODE) { throw "NSIS build failed ($LASTEXITCODE)." }
        $setup = Get-Item -LiteralPath "release/EhViewer-Windows11-$version-x64-setup.exe"
        if ($setup.VersionInfo.ProductVersion -ne $version -or $setup.VersionInfo.FileVersion -ne $version) {
            throw 'Installer version mismatch.'
        }
        $files += $setup.FullName
    }
    $files | ForEach-Object {
        $hash = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash
        "$hash  $(Split-Path -Leaf $_)"
    } | Set-Content -LiteralPath release/SHA256SUMS.txt -Encoding ascii
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    Pop-Location
}
