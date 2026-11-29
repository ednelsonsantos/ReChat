#Requires -Version 5.1
<#
.SYNOPSIS
    Gera cópias do windows-sys que também valem para ARM32 (thumbv7a) e
    devolve os argumentos --config para o cargo usá-las no lugar das originais.

.DESCRIPTION
    O windows-sys define estruturas com layout de 32 bits só para
    target_arch = "x86". No ARM32 (Lumia) elas não existem, e tudo que depende
    delas (tokio/mio/socket2, native-tls, Prose) não compila.

    Este script copia cada versão pedida do registro do cargo para
    target\patched\windows-sys-<versão> e troca
        #[cfg(target_arch = "x86")]
    por
        #[cfg(any(target_arch = "x86", target_arch = "arm"))]
    ou seja: o ARM32 usa as mesmas definições de 32 bits do x86.

    As cópias ficam fora do git (centenas de MB). Nada é alterado no registro
    do cargo nem no código do Prose: o cargo usa as cópias via [patch.crates-io],
    passado na linha de comando com --config.

.OUTPUTS
    Dois argumentos para o cargo: --config <arquivo.toml>. O patch vai num
    arquivo porque o Windows PowerShell 5.1 tira as aspas de argumentos como
    package="windows-sys" ao chamar programas externos.
#>
param(
    [string[]]$Versions = @('0.48.0', '0.52.0', '0.59.0', '0.61.2'),
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$registry = Get-ChildItem "$env:USERPROFILE\.cargo\registry\src" -Directory |
    Where-Object Name -like 'index.crates.io-*' | Select-Object -First 1
if (-not $registry) { throw 'registro do cargo não encontrado (rode um cargo fetch antes)' }

$toml = @('# Gerado por scripts/prose/patch-windows-sys.ps1', '[patch.crates-io]')
foreach ($v in $Versions) {
    $src = Join-Path $registry.FullName "windows-sys-$v"
    if (-not (Test-Path $src)) { throw "windows-sys $v não está no registro do cargo: $src" }
    $dst = Join-Path $root "target\patched\windows-sys-$v"

    if ($Force -or -not (Test-Path (Join-Path $dst '.patched-arm'))) {
        Remove-Item -Recurse -Force $dst -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Force $dst | Out-Null
        robocopy $src $dst /E /NFL /NDL /NJH /NJS /NP | Out-Null
        $count = 0
        Get-ChildItem $dst -Recurse -Filter *.rs | ForEach-Object {
            $text = [IO.File]::ReadAllText($_.FullName)
            if ($text.Contains('#[cfg(target_arch = "x86")]')) {
                $count += ([regex]::Matches($text, [regex]::Escape('#[cfg(target_arch = "x86")]'))).Count
                $text = $text.Replace('#[cfg(target_arch = "x86")]', '#[cfg(any(target_arch = "x86", target_arch = "arm"))]')
                [IO.File]::WriteAllText($_.FullName, $text)
            }
        }
        Set-Content (Join-Path $dst '.patched-arm') "trocas: $count"
        Write-Host "    [ok] windows-sys $v : $count definições de 32 bits liberadas para ARM32" -ForegroundColor Green
    } else {
        Write-Host "    [ok] windows-sys $v : cópia já existe ($(Get-Content (Join-Path $dst '.patched-arm')))" -ForegroundColor Green
    }

    # Uma chave por versão; package = "windows-sys" diz ao cargo qual crate é.
    $key = 'windows-sys-' + ($v -replace '\.', '-')
    $path = ($dst -replace '\\', '/')
    $toml += "$key = { package = `"windows-sys`", path = `"$path`" }"
}
$tomlPath = Join-Path $root 'target\patched\patch-arm.toml'
[IO.File]::WriteAllLines($tomlPath, $toml)
@('--config', ($tomlPath -replace '\\', '/'))
