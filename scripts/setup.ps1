#Requires -Version 5.1
<#
.SYNOPSIS
    Instala tudo que o projeto precisa para compilar no PC e para o Lumia.

.DESCRIPTION
    1. Git e Rustup (via winget)
    2. Visual Studio 2022 Build Tools com MSVC x64, MSVC ARM32, SDK 10.0.22621 e UWP build tools
    3. Rust nightly com rust-src (lido do rust-toolchain.toml)
    4. Código de referência em third_party/ (prose-core-client e firstuwp-rs)
    5. Dependências do cargo

    Pode ser rodado de novo sem problema: o que já estiver instalado é pulado.
    A instalação do Visual Studio pede permissão de administrador (UAC).

.PARAMETER SkipVisualStudio
    Não instala nem modifica o Visual Studio.

.PARAMETER SkipThirdParty
    Não clona os repositórios de referência.
#>
param(
    [switch]$SkipVisualStudio,
    [switch]$SkipThirdParty
)

. "$PSScriptRoot\common.ps1"
Set-Location $script:Root
New-Item -ItemType Directory -Force -Path (Join-Path $script:Root 'logs') | Out-Null

$wingetArgs = @('--exact', '--source', 'winget', '--accept-package-agreements', '--accept-source-agreements')

# ---------------------------------------------------------------- winget
Write-Step 'Verificando winget'
if (-not (Test-Command 'winget')) {
    Write-Fail 'winget não encontrado. Instale o "App Installer" pela Microsoft Store e rode de novo.'
    exit 1
}
Write-Ok 'winget disponível'

# ---------------------------------------------------------------- Git
Write-Step 'Git'
if (Test-Command 'git') {
    Write-Ok (git --version)
} else {
    winget install --id Git.Git @wingetArgs
    Update-SessionPath
    if (-not (Test-Command 'git')) { Write-Fail 'Git instalado, mas não está no PATH. Feche e abra o VS Code e rode de novo.'; exit 1 }
    Write-Ok (git --version)
}

# ---------------------------------------------------------------- Rustup
Write-Step 'Rustup'
Update-SessionPath
if (Test-Command 'rustup') {
    Write-Ok (rustup --version 2>$null | Select-Object -First 1)
} else {
    winget install --id Rustlang.Rustup @wingetArgs
    Update-SessionPath
    if (-not (Test-Command 'rustup')) { Write-Fail 'Rustup instalado, mas não está no PATH. Feche e abra o VS Code e rode de novo.'; exit 1 }
    Write-Ok (rustup --version 2>$null | Select-Object -First 1)
}

# ---------------------------------------------------------------- Visual Studio Build Tools
Write-Step 'Visual Studio Build Tools (MSVC x64 + ARM32, SDK 22621, UWP)'
$vsconfig = Join-Path $script:Root '.vsconfig'
if ($SkipVisualStudio) {
    Write-Warn2 'Pulado (-SkipVisualStudio)'
} elseif ((Get-VsInstallWithArm) -and (Test-ArmSdk)) {
    Write-Ok "Já instalado em $(Get-VsInstallWithArm)"
} else {
    $existing = Get-AnyVsInstall
    if ($existing) {
        Write-Host "    Instalação existente encontrada em $existing. Adicionando componentes que faltam..."
        $installer = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\setup.exe'
        $p = Start-Process -FilePath $installer -Verb RunAs -Wait -PassThru -ArgumentList @(
            'modify', '--installPath', "`"$existing`"", '--config', "`"$vsconfig`"", '--passive', '--norestart'
        )
        if ($p.ExitCode -notin 0, 3010) { Write-Fail "Instalador terminou com código $($p.ExitCode)"; exit 1 }
    } else {
        Write-Host '    Instalando Build Tools 2022 (alguns GB, pode demorar)...'
        winget install --id Microsoft.VisualStudio.2022.BuildTools @wingetArgs `
            --override "--wait --passive --norestart --config `"$vsconfig`""
    }
    if ((Get-VsInstallWithArm) -and (Test-ArmSdk)) {
        Write-Ok 'Build Tools prontos'
    } else {
        Write-Warn2 'Não confirmei o MSVC ARM32 ou o SDK 22621. Abra o Visual Studio Installer, clique em Mais > Importar configuração e escolha o arquivo .vsconfig da raiz do projeto.'
    }
}

# ---------------------------------------------------------------- Rust nightly
Write-Step 'Rust nightly + rust-src (rust-toolchain.toml)'
# Instala o toolchain descrito no rust-toolchain.toml desta pasta.
rustup toolchain install 2>&1 | Out-Host
if ($LASTEXITCODE -ne 0) {
    Write-Warn2 'rustup antigo: instalando nightly explicitamente'
    rustup toolchain install nightly --profile minimal --component rust-src rustfmt clippy | Out-Host
}
rustup component add rust-src --toolchain nightly | Out-Null
# Alvo do PC para cargo test / cargo run.
rustup target add x86_64-pc-windows-msvc --toolchain nightly | Out-Null
$rustcInfo = rustc -vV
$rustcInfo | Set-Content -Encoding UTF8 (Join-Path $script:Root 'logs\toolchain.txt')
Write-Ok ($rustcInfo | Select-Object -First 1)
Write-Host '    Versão registrada em logs\toolchain.txt (use para fixar o nightly depois que o build ARM32 funcionar).'

# ---------------------------------------------------------------- third_party
Write-Step 'Código de referência (third_party)'
$tp = Join-Path $script:Root 'third_party'
New-Item -ItemType Directory -Force -Path $tp | Out-Null
# Rev: commit fixo. O prose-core-client é o motor do RedstoneChat; os patches
# de scripts\prose foram feitos e testados no Lumia com este commit.
$repos = @(
    @{ Name = 'prose-core-client'; Url = 'https://github.com/prose-im/prose-core-client.git'; Why = 'motor XMPP do RedstoneChat'; Rev = 'b4826da34551734ebc283b8525522380f522e3eb' },
    @{ Name = 'firstuwp-rs'; Url = 'https://github.com/bdbai/firstuwp-rs.git'; Why = 'app UWP mínimo em Rust, já testado em Lumia' },
    @{ Name = 'aparte'; Url = 'https://github.com/paulfariello/aparte.git'; Why = 'referência de lógica de cliente (roster, MUC, MAM)' }
)
if ($SkipThirdParty) {
    Write-Warn2 'Pulado (-SkipThirdParty)'
} else {
    foreach ($r in $repos) {
        $dest = Join-Path $tp $r.Name
        if ($r.Rev) {
            # Commit fixo: baixa só ele. Mudanças locais (o build acrescenta os
            # nossos apps nos members do Cargo.toml) são mantidas.
            if (-not (Test-Path (Join-Path $dest '.git'))) {
                git init -q $dest
                git -C $dest remote add origin $r.Url
            }
            if ((git -C $dest rev-parse HEAD 2>$null) -ne $r.Rev) {
                git -C $dest fetch -q --depth 1 origin $r.Rev 2>&1 | Out-Host
                git -C $dest checkout -q $r.Rev 2>&1 | Out-Host
            }
            if ((git -C $dest rev-parse HEAD 2>$null) -eq $r.Rev) {
                Write-Ok "$($r.Name) em $($r.Rev.Substring(0, 7)) ($($r.Why))"
            } else {
                Write-Fail "Falha ao baixar $($r.Name) $($r.Rev)"
            }
        } elseif (Test-Path (Join-Path $dest '.git')) {
            git -C $dest pull --ff-only 2>&1 | Out-Null
            Write-Ok "$($r.Name) atualizado ($($r.Why))"
        } else {
            git clone --depth 1 $r.Url $dest 2>&1 | Out-Host
            if ($LASTEXITCODE -eq 0) { Write-Ok "$($r.Name) clonado ($($r.Why))" } else { Write-Fail "Falha ao clonar $($r.Name)" }
        }
    }
}

# ---------------------------------------------------------------- protoc
# O libsignal (OMEMO do Prose) gera código com o protoc durante o build do RedstoneChat.
Write-Step 'protoc (compilador do Protobuf, para o RedstoneChat)'
$protoc = Join-Path $script:Root 'target\tools\protoc\bin\protoc.exe'
if ((Test-Path $protoc) -or (Get-Command protoc -ErrorAction SilentlyContinue)) {
    Write-Ok 'protoc encontrado'
} else {
    Write-Warn2 'protoc não encontrado. Baixe protoc-<versão>-win64.zip em'
    Write-Host '        https://github.com/protocolbuffers/protobuf/releases'
    Write-Host '    e extraia em target\tools\protoc (fica target\tools\protoc\bin\protoc.exe).'
}

# ---------------------------------------------------------------- cargo
Write-Step 'Dependências do cargo'
cargo fetch 2>&1 | Out-Host
Write-Ok 'cargo fetch concluído'

Write-Step 'Pronto'
Write-Host '    Próximos passos no VS Code (Terminal > Run Task...):'
Write-Host '      2. Verificar ambiente'
Write-Host '      3. Testes (PC)'
Write-Host '      5. Compilar probe para UWP (Lumia = thumbv7a)'
Write-Host '      6. Testar Prose no alvo do Lumia'
