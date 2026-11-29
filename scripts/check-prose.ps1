#Requires -Version 5.1
<#
.SYNOPSIS
    Spike A, passo 1: tenta compilar cada crate do prose-core-client para o alvo UWP.

.DESCRIPTION
    Gera logs\prose-check.md com uma tabela (crate, resultado, primeiro erro)
    e um log completo por crate em logs\prose\. Essa lista diz o quanto do
    Prose dá para reaproveitar e quais dependências precisam ser trocadas.

    -PatchWindowsSys: usa cópias do windows-sys com as definições de 32 bits
    liberadas para ARM32 (scripts\prose\patch-windows-sys.ps1). O
    relatório vai para logs\prose-check-patched.md.
#>
param(
    [ValidateSet('thumbv7a', 'i686', 'x86_64')]
    [string]$Target = 'thumbv7a',
    [switch]$PatchWindowsSys
)

. "$PSScriptRoot\common.ps1"
Update-SessionPath

$prose = Join-Path $script:Root 'third_party\prose-core-client'
if (-not (Test-Path (Join-Path $prose 'Cargo.toml'))) {
    Write-Fail 'third_party\prose-core-client não encontrado. Rode a tarefa 1 (setup).'
    exit 1
}

$triple = "$Target-uwp-windows-msvc"
$suffix = if ($PatchWindowsSys) { '-patched' } else { '' }
$logDir = Join-Path $script:Root "logs\prose$suffix"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$targetDir = Join-Path $script:Root "target\prose$suffix"

$patchArgs = @()
if ($PatchWindowsSys) {
    Write-Step 'windows-sys liberado para ARM32'
    $patchArgs = @(& "$PSScriptRoot\prose\patch-windows-sys.ps1" | Where-Object { $_ -is [string] })
}

# O libsignal (OMEMO do Prose) gera código com o protoc no PC durante o build.
# Vale o PROTOC já definido, um protoc no PATH ou o portátil em target\tools\protoc.
$localProtoc = Join-Path $script:Root 'target\tools\protoc\bin\protoc.exe'
if (-not $env:PROTOC -and -not (Get-Command protoc -ErrorAction SilentlyContinue) -and (Test-Path $localProtoc)) {
    $env:PROTOC = $localProtoc
}
if ($env:PROTOC) { Write-Ok "protoc: $env:PROTOC" }
elseif (-not (Get-Command protoc -ErrorAction SilentlyContinue)) {
    Write-Host '    [!] protoc não encontrado: o libsignal-protocol vai falhar (extraia o protoc em target\tools\protoc)' -ForegroundColor Yellow
}

Write-Step "Testando prose-core-client em $triple"
Enter-VsDev -Arch (Get-UwpVcvarsArch $Target) -Uwp
Set-Location $prose
git rev-parse --short HEAD 2>$null | ForEach-Object { Write-Ok "commit $_" }

# Lista os pacotes do workspace do Prose. O +nightly ignora o rust-toolchain.toml deles,
# porque -Z build-std só existe no nightly.
$metaJson = cargo +nightly metadata --no-deps --format-version 1 2>$null
if ($LASTEXITCODE -ne 0 -or -not $metaJson) {
    Write-Fail 'cargo metadata falhou dentro do prose-core-client.'
    exit 1
}
$packages = ($metaJson | ConvertFrom-Json).packages | Sort-Object name

$rows = @()
foreach ($pkg in $packages) {
    $name = $pkg.name
    Write-Host "    compilando $name ..." -NoNewline
    $log = Join-Path $logDir "$name.log"
    $out = & cargo +nightly build -Z build-std=std,panic_abort --target $triple -p $name --target-dir $targetDir @patchArgs 2>&1 |
        ForEach-Object { "$_" }
    $code = $LASTEXITCODE
    $out | Out-File -Encoding UTF8 $log
    if ($code -eq 0) {
        Write-Host ' ok' -ForegroundColor Green
        $rows += [pscustomobject]@{ Crate = $name; Resultado = 'compilou'; Erro = '' }
    } else {
        Write-Host ' falhou' -ForegroundColor Red
        $first = ($out | Where-Object { "$_" -match '^error' } | Select-Object -First 1)
        $failing = ($out | Where-Object { "$_" -match 'could not compile `([^`]+)`' } | Select-Object -First 1)
        $why = if ($failing) { "$failing" } elseif ($first) { "$first" } else { 'ver log' }
        $rows += [pscustomobject]@{ Crate = $name; Resultado = 'falhou'; Erro = ($why -replace '\|', '/') }
    }
}

$ok = ($rows | Where-Object Resultado -eq 'compilou').Count
$report = @()
$report += "# Prose em $triple$(if ($PatchWindowsSys) { ' (windows-sys liberado para ARM32)' })"
$report += ''
$report += "Data: $(Get-Date -Format 'yyyy-MM-dd HH:mm')  "
$report += "rustc: $(rustc +nightly -V)  "
$report += "Resultado: $ok de $($rows.Count) crates compilaram."
$report += ''
$report += '| Crate | Resultado | Primeiro erro |'
$report += '| --- | --- | --- |'
foreach ($r in $rows) { $report += "| $($r.Crate) | $($r.Resultado) | $($r.Erro) |" }
$report += ''
$report += "Logs completos em logs/prose$suffix/<crate>.log. " +
    'A dependência que aparece em "could not compile" é a que precisa ser trocada ou corrigida.'
$reportPath = Join-Path $script:Root "logs\prose-check$suffix.md"
$report | Set-Content -Encoding UTF8 $reportPath

Write-Step 'Resumo'
$rows | Format-Table -AutoSize | Out-Host
Write-Ok "Relatório em $reportPath"
