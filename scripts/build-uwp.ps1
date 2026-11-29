#Requires -Version 5.1
<#
.SYNOPSIS
    Compila um pacote do workspace para um alvo UWP (Lumia = thumbv7a).

.EXAMPLE
    .\scripts\build-uwp.ps1                      # xmpp-probe para ARM32, debug
    .\scripts\build-uwp.ps1 -Target i686 -Release
#>
param(
    [ValidateSet('thumbv7a', 'i686', 'x86_64')]
    [string]$Target = 'thumbv7a',
    [string]$Package = 'xmpp-probe',
    [switch]$Release
)

. "$PSScriptRoot\common.ps1"
Set-Location $script:Root
Update-SessionPath

$triple = "$Target-uwp-windows-msvc"
Write-Step "Compilando $Package para $triple"
Enter-VsDev -Arch (Get-UwpVcvarsArch $Target) -Uwp

$cargoArgs = @('+nightly', 'build', '-Z', 'build-std=std,panic_abort', '--target', $triple, '-p', $Package)
if ($Release) { $cargoArgs += '--release' }

& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) {
    Write-Fail 'Build falhou. Copie o primeiro erro acima: ele diz qual peça não compila no alvo.'
    exit $LASTEXITCODE
}

$profileDir = if ($Release) { 'release' } else { 'debug' }
$out = Join-Path $script:Root "target\$triple\$profileDir"
Write-Ok "Binários em $out"
Write-Host '    Este .exe prova que o código compila e linka para o alvo UWP.'
Write-Host '    Para rodar no Lumia ele precisa ser empacotado como app (próximo passo, a partir do firstuwp-rs).'
