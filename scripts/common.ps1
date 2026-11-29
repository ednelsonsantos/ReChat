# Funções compartilhadas pelos scripts. Use com: . "$PSScriptRoot\common.ps1"

# 'Continue' de propósito: no Windows PowerShell 5.1, com 'Stop', qualquer linha que
# cargo, rustup ou git escrevem no stderr (progresso, avisos) derruba o script.
# Os erros reais são tratados pelo $LASTEXITCODE e por throw.
$ErrorActionPreference = 'Continue'
$script:Root = Split-Path -Parent $PSScriptRoot
$script:SdkVersion = '10.0.22621.0'   # Último SDK com bibliotecas ARM32 (o 26100 removeu)
$script:VsWhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'

function Write-Step([string]$Text) {
    Write-Host ''
    Write-Host "==> $Text" -ForegroundColor Cyan
}

function Write-Ok([string]$Text) { Write-Host "    [ok] $Text" -ForegroundColor Green }
function Write-Warn2([string]$Text) { Write-Host "    [!] $Text" -ForegroundColor Yellow }
function Write-Fail([string]$Text) { Write-Host "    [x] $Text" -ForegroundColor Red }

function Test-Command([string]$Name) {
    return [bool](Get-Command $Name -ErrorAction SilentlyContinue)
}

# Recarrega o PATH depois de instalações via winget, sem precisar abrir outro terminal.
function Update-SessionPath {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $env:Path = "$machine;$user"
    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    if ((Test-Path $cargoBin) -and ($env:Path -notlike "*$cargoBin*")) {
        $env:Path = "$cargoBin;$env:Path"
    }
}

# Caminho da instalação do Visual Studio / Build Tools que tem o compilador ARM32.
function Get-VsInstallWithArm {
    if (-not (Test-Path $script:VsWhere)) { return $null }
    $path = & $script:VsWhere -latest -products * `
        -requires Microsoft.VisualStudio.Component.VC.Tools.ARM `
        -property installationPath
    if ($path) { return $path.Trim() }
    return $null
}

# Qualquer instalação do Visual Studio / Build Tools (com ou sem ARM).
function Get-AnyVsInstall {
    if (-not (Test-Path $script:VsWhere)) { return $null }
    $path = & $script:VsWhere -latest -products * -property installationPath
    if ($path) { return $path.Trim() }
    return $null
}

function Test-ArmSdk {
    $lib = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\Lib\$script:SdkVersion\um\arm"
    return (Test-Path $lib)
}

# Carrega no processo atual as variáveis do vcvarsall (PATH, LIB, INCLUDE...).
# Arch: x64 (PC), x64_x86 (UWP x86), x64_arm (Lumia ARM32).
# -Uwp usa as bibliotecas "store" (necessárias para apps UWP).
function Enter-VsDev {
    param(
        [ValidateSet('x64', 'x64_x86', 'x64_arm')]
        [string]$Arch = 'x64',
        [switch]$Uwp
    )
    $vs = if ($Arch -eq 'x64_arm') { Get-VsInstallWithArm } else { Get-AnyVsInstall }
    if (-not $vs) {
        throw "Visual Studio/Build Tools com o compilador necessário não encontrado. Rode a tarefa '1. Instalar dependencias (setup)'."
    }
    $vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvarsall.bat'
    if (-not (Test-Path $vcvars)) { throw "vcvarsall.bat não encontrado em $vcvars" }

    $platform = if ($Uwp) { 'uwp' } else { '' }
    $cmdLine = "`"$vcvars`" $Arch $platform $script:SdkVersion >nul 2>&1 && set"
    $output = cmd.exe /c $cmdLine
    if ($LASTEXITCODE -ne 0 -or -not $output) {
        throw "vcvarsall falhou para '$Arch $platform $script:SdkVersion'. Confira se o SDK $script:SdkVersion está instalado (tarefa 2. Verificar ambiente)."
    }
    foreach ($line in $output) {
        $i = $line.IndexOf('=')
        if ($i -gt 0) {
            [Environment]::SetEnvironmentVariable($line.Substring(0, $i), $line.Substring($i + 1), 'Process')
        }
    }
    Write-Ok "Ambiente MSVC carregado: $Arch $platform (SDK $script:SdkVersion)"
}

function Get-UwpVcvarsArch([string]$Target) {
    switch ($Target) {
        'thumbv7a' { return 'x64_arm' }
        'i686' { return 'x64_x86' }
        'x86_64' { return 'x64' }
        default { throw "Alvo desconhecido: $Target" }
    }
}
