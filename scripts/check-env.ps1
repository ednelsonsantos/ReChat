#Requires -Version 5.1
# Confere se tudo que o projeto precisa está instalado. Não instala nada.

. "$PSScriptRoot\common.ps1"
Set-Location $script:Root
Update-SessionPath
$problems = 0

function Check([string]$Label, [scriptblock]$Test, [string]$Fix) {
    try { $result = & $Test } catch { $result = $null }
    if ($result) {
        Write-Ok "$Label : $result"
    } else {
        Write-Fail "$Label : não encontrado. $Fix"
        $script:problems++
    }
}

Write-Step 'Ferramentas'
Check 'git' { if (Test-Command git) { git --version } } 'Rode a tarefa 1.'
Check 'rustup' { if (Test-Command rustup) { rustup --version 2>$null | Select-Object -First 1 } } 'Rode a tarefa 1.'
Check 'rustc (nightly)' { $v = rustc -V; if ($v -like '*nightly*') { $v } } 'O rust-toolchain.toml pede nightly. Rode a tarefa 1.'
Check 'rust-src' { if (rustup component list --installed | Select-String 'rust-src') { 'instalado' } } 'rustup component add rust-src --toolchain nightly'

Write-Step 'Visual Studio / MSVC'
Check 'MSVC x64' { Get-AnyVsInstall } 'Rode a tarefa 1.'
Check 'MSVC ARM32' { Get-VsInstallWithArm } 'Importe o .vsconfig no Visual Studio Installer.'
Check "SDK $script:SdkVersion (libs ARM32)" { if (Test-ArmSdk) { 'presente' } } 'Componente Windows11SDK.22621 no Visual Studio Installer.'
Check 'makeappx/signtool' {
    $bin = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin\$script:SdkVersion\x64"
    if ((Test-Path "$bin\makeappx.exe") -and (Test-Path "$bin\signtool.exe")) { $bin }
} 'Vêm com o Windows SDK.'

Write-Step 'Código de referência'
foreach ($n in 'prose-core-client', 'firstuwp-rs', 'aparte') {
    Check $n { if (Test-Path (Join-Path $script:Root "third_party\$n")) { 'ok' } } 'Rode a tarefa 1.'
}

Write-Step 'Opcional'
if (Test-Command docker) { Write-Ok "docker: $(docker --version)" } else { Write-Warn2 'docker não está no PC (normal se o Prosody roda em outro servidor Linux)' }

Write-Host ''
if ($problems -eq 0) {
    Write-Host 'Tudo certo.' -ForegroundColor Green
} else {
    Write-Host "$problems item(ns) faltando." -ForegroundColor Yellow
    exit 1
}
