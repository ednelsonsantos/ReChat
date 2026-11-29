param([string]$Feature, [ValidateSet('pc','arm')][string]$Arch)
# Compila experiments/tls-check com um backend TLS, no PC ou para o Lumia (ARM32 UWP).
. "$PSScriptRoot\..\..\scripts\common.ps1"
Update-SessionPath
$crate = $PSScriptRoot
$td = Join-Path $script:Root "target\tls-$Arch"
if ($Arch -eq 'pc') {
    Enter-VsDev -Arch x64
    cargo +nightly build --manifest-path "$crate\Cargo.toml" --features $Feature --target-dir $td
    if ($LASTEXITCODE -eq 0) { & "$td\debug\tls-check.exe" }
} else {
    Enter-VsDev -Arch x64_arm -Uwp
    cargo +nightly build -Z build-std=std,panic_abort --target thumbv7a-uwp-windows-msvc --manifest-path "$crate\Cargo.toml" --features $Feature --target-dir $td
}
exit $LASTEXITCODE
