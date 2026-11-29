#Requires -Version 5.1
<#
.SYNOPSIS
    Copia o tokio-xmpp do Prose sem o aws-lc e devolve o --config para o cargo.

.DESCRIPTION
    O tokio-xmpp (fork do Prose em github.com/prose-im/xmpp-rs) usa o
    tokio-rustls com as opcoes padrao, que escolhem o aws-lc-rs como
    criptografia. O aws-lc nao linka no ARM32 (faltam as funcoes em assembly).

    Na copia em target\patched\tokio-xmpp o tokio-rustls fica sem as opcoes
    padrao; o app registra o rustls-rustcrypto como provedor do processo
    (rustls::crypto::CryptoProvider::install_default) antes de conectar. O
    tokio-xmpp usa ClientConfig::builder(), que pega esse provedor.

.OUTPUTS
    --config <arquivo.toml> com o [patch] para o repositorio git do xmpp-rs.
#>
param([string]$Rev = '64d0c30')

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$src = Get-ChildItem "$env:USERPROFILE\.cargo\git\checkouts" -Directory -Filter 'xmpp-rs-*' |
    ForEach-Object { Join-Path $_.FullName "$Rev\tokio-xmpp" } | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $src) { throw "tokio-xmpp $Rev nao encontrado em ~/.cargo/git/checkouts (rode o check-prose antes)" }

$dst = Join-Path $root 'target\patched\tokio-xmpp'
Remove-Item -Recurse -Force $dst -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $dst | Out-Null
robocopy $src $dst /E /NFL /NDL /NJH /NJS /NP | Out-Null

$manifest = Join-Path $dst 'Cargo.toml'
$old = 'tokio-rustls = { version = "0.26", optional = true }'
$new = 'tokio-rustls = { version = "0.26", optional = true, default-features = false, features = ["logging", "tls12"] }'
$text = [IO.File]::ReadAllText($manifest)
if (-not $text.Contains($old)) { throw "linha do tokio-rustls mudou em $manifest" }
[IO.File]::WriteAllText($manifest, $text.Replace($old, $new))
Write-Host "    [ok] tokio-xmpp $Rev : tokio-rustls sem aws-lc" -ForegroundColor Green

$toml = Join-Path $root 'target\patched\patch-tokio-xmpp.toml'
[IO.File]::WriteAllLines($toml, @(
    '# Gerado por scripts/prose/patch-tokio-xmpp.ps1',
    '[patch."https://github.com/prose-im/xmpp-rs.git"]',
    "tokio-xmpp = { path = `"$($dst -replace '\\', '/')`" }"
))
@('--config', ($toml -replace '\\', '/'))
