#Requires -Version 5.1
# Compila o tokio-check para o Lumia (ARM32 UWP), com o windows-sys corrigido.
# Saida: target\tokio-check\thumbv7a-uwp-windows-msvc\<debug|release>\tokio-check.exe
param([switch]$Release)

. "$PSScriptRoot\..\..\..\scripts\common.ps1"
Update-SessionPath
$patchArgs = @(& "$PSScriptRoot\..\..\..\scripts\prose\patch-windows-sys.ps1" | Where-Object { $_ -is [string] })
Enter-VsDev -Arch x64_arm -Uwp
$td = Join-Path $script:Root 'target\tokio-check'
$cargoArgs = @('+nightly', 'build', '-Z', 'build-std=std,panic_abort', '--target', 'thumbv7a-uwp-windows-msvc',
    '--manifest-path', "$PSScriptRoot\Cargo.toml", '--target-dir', $td) + $patchArgs
if ($Release) { $cargoArgs += '--release' }
& cargo @cargoArgs
exit $LASTEXITCODE
