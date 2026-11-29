#Requires -Version 5.1
<#
.SYNOPSIS
    Compila para o Lumia (ARM32 UWP) um app que usa o Prose (prose-core-client).

.DESCRIPTION
    O Prose só compila e linka no ARM32 com:
    - o windows-sys liberado para ARM32 (patch-windows-sys.ps1);
    - o tokio-xmpp sem aws-lc (patch-tokio-xmpp.ps1); o app registra o
      rustls-rustcrypto como provedor do processo;
    - SQLite embutido no modo UWP (SQLITE_OS_WINRT);
    - protoc no PC para o libsignal (target\tools\protoc\bin\protoc.exe ou PATH).

    O app entra como membro do workspace do Prose (third_party, fora do nosso
    git), para herdar as dependências dele e usar o mesmo Cargo.lock: este
    script acrescenta o caminho nos members de lá e tira caminhos que não
    existem mais.

    Saída: target\<nome da pasta>\thumbv7a-uwp-windows-msvc\<debug|release>\<crate>.exe

.EXAMPLE
    .\scripts\prose\build-prose-app.ps1 -Path apps\redstone-chat -Release
#>
param(
    # Pasta do app, relativa à raiz do repositório.
    [Parameter(Mandatory)][string]$Path,
    [switch]$Release,
    # Para publicar: sem chaves de API e sem os caminhos deste PC no binário.
    [switch]$Publico
)

. "$PSScriptRoot\..\common.ps1"
Update-SessionPath
$Path = $Path -replace '\\', '/'
$crateDir = Join-Path $script:Root $Path
if (-not (Test-Path (Join-Path $crateDir 'Cargo.toml'))) { Write-Fail "Cargo.toml não encontrado em $crateDir"; exit 1 }

$proseDir = Join-Path $script:Root 'third_party\prose-core-client'
$proseRoot = Join-Path $proseDir 'Cargo.toml'
if (-not (Test-Path $proseRoot)) { Write-Fail 'third_party\prose-core-client não encontrado. Rode a tarefa 1 (setup).'; exit 1 }

$patchArgs = @(& "$PSScriptRoot\patch-windows-sys.ps1" | Where-Object { $_ -is [string] })
$patchArgs += @(& "$PSScriptRoot\patch-tokio-xmpp.ps1" | Where-Object { $_ -is [string] })

# Members do workspace do Prose: tira os nossos que sumiram, põe o deste app.
$text = [IO.File]::ReadAllText($proseRoot)
$nl = if ($text.Contains("`r`n")) { "`r`n" } else { "`n" }
$lines = [regex]::Split($text, '\r?\n') | Where-Object {
    if ($_ -match '^\s*"(\.\./\.\./[^"]+)",\s*$') { Test-Path (Join-Path $proseDir $Matches[1]) } else { $true }
}
$member = "    `"../../$Path`","
if ($lines -notcontains $member) {
    $i = [array]::IndexOf($lines, ($lines | Where-Object { $_ -match '^members = \[' } | Select-Object -First 1))
    if ($i -lt 0) { Write-Fail "não achei 'members = [' em $proseRoot"; exit 1 }
    $lines = @($lines[0..$i]) + $member + @($lines[($i + 1)..($lines.Count - 1)])
    Write-Ok "$Path incluído nos members do workspace do Prose"
}
$newText = $lines -join $nl
if ($newText -ne $text) { [IO.File]::WriteAllText($proseRoot, $newText) }

# protoc para o libsignal (OMEMO).
$localProtoc = Join-Path $script:Root 'target\tools\protoc\bin\protoc.exe'
if (-not $env:PROTOC -and (Test-Path $localProtoc)) { $env:PROTOC = $localProtoc }
if (-not $env:PROTOC -and -not (Get-Command protoc -ErrorAction SilentlyContinue)) {
    Write-Fail 'protoc não encontrado: extraia protoc-<versão>-win64.zip (github.com/protocolbuffers/protobuf/releases) em target\tools\protoc'
    exit 1
}
# SQLite embutido usando só as funções permitidas no UWP.
$env:LIBSQLITE3_FLAGS = '-DSQLITE_OS_WINRT=1'
# Perfil: o alvo UWP exige panic=abort; LTO desligado para o build não demorar.
$env:CARGO_PROFILE_RELEASE_PANIC = 'abort'
$env:CARGO_PROFILE_DEV_PANIC = 'abort'
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL = 's'
$env:CARGO_PROFILE_RELEASE_LTO = 'false'

Enter-VsDev -Arch x64_arm -Uwp
$td = Join-Path $script:Root ('target\' + (Split-Path $Path -Leaf))
if ($Publico) {
    # Pasta de saída própria: nada compilado com as chaves ou os caminhos entra.
    $td += '-publico'
    $env:REDSTONE_PUBLICO = '1'
    Remove-Item Env:GIPHY_API_KEY, Env:KLIPY_API_KEY -ErrorAction SilentlyContinue
    # O último prefixo que casa vence: do mais geral para o mais específico.
    $remap = @("$env:USERPROFILE=pc", "$script:Root=redstone",
        "$(Join-Path $env:USERPROFILE '.cargo')=cargo", "$(Join-Path $env:USERPROFILE '.rustup')=rustup")
    if ($env:CARGO_HOME) { $remap += "$env:CARGO_HOME=cargo" }
    if ($env:RUSTUP_HOME) { $remap += "$env:RUSTUP_HOME=rustup" }
    $flags = @($remap | ForEach-Object { "--remap-path-prefix=$_" }) + '-Clink-arg=/PDBALTPATH:%_PDB%'
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
}
$cargoArgs = @('+nightly', 'build', '-Z', 'build-std=std,panic_abort', '--target', 'thumbv7a-uwp-windows-msvc',
    '--manifest-path', (Join-Path $crateDir 'Cargo.toml'), '--target-dir', $td) + $patchArgs
if ($Release) { $cargoArgs += '--release' }
& cargo @cargoArgs
exit $LASTEXITCODE
