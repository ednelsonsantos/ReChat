#Requires -Version 5.1
<#
.SYNOPSIS
    Compila um app em release e gera um .appx assinado, pronto para o Lumia.

.DESCRIPTION
    1. cargo build --release para o alvo UWP
    2. monta a pasta do pacote em target\appx\<alvo>\ (exe, manifesto, ícones)
    3. makeappx pack
    4. assina com um certificado de teste "CN=XmppRust Test" guardado no
       repositório do usuário (Cert:\CurrentUser\My). É criado na primeira vez;
       não precisa de administrador e nenhuma senha vai para arquivo.

    A versão do pacote muda a cada geração (0.1.MMdd.HHmm), para que a
    instalação por cima da anterior seja aceita.

    -App escolhe qual executável vira app; cada um tem identidade própria, então
    podem ficar instalados lado a lado no Lumia.

.EXAMPLE
    .\scripts\package-uwp.ps1                       # RedstoneChat (o app)
    .\scripts\package-uwp.ps1 -Publico              # RedstoneChat para publicar
    .\scripts\package-uwp.ps1 -App lumia-app        # sonda XMPP da fase 1
    .\scripts\package-uwp.ps1 -App tokio-check      # experimento do Prose
#>
param(
    [ValidateSet('redstone-chat', 'lumia-app', 'xaml-check', 'broker-check', 'tokio-check', 'prose-login')]
    [string]$App = 'redstone-chat',
    [ValidateSet('thumbv7a', 'i686', 'x86_64')]
    [string]$Target = 'thumbv7a',
    # Pacote para publicar: sem as chaves GIPHY/KLIPY (sem busca de GIF) e sem
    # os caminhos deste PC. Sai como RedstoneChat_<versão>_arm_publico.appx.
    [switch]$Publico
)
if ($Publico -and $App -ne 'redstone-chat') { Write-Error '-Publico só vale para o redstone-chat'; exit 1 }

# Identidade de cada app (o PhoneProductId precisa ser único por app).
# Dir: apps fora do nosso workspace (usam o Prose), cada um com o seu build.ps1;
# sem Dir: binários do crates/lumia-app.
$apps = @{
    'redstone-chat' = @{ Name = 'XmppRust.RedstoneChat'; Display = 'RedstoneChat'; ProductId = 'd2f4a6c8-9e1b-4d3f-8a5c-7b9d1f3e5a71'; File = 'RedstoneChat'; Dir = 'apps\redstone-chat' }
    'lumia-app'     = @{ Name = 'XmppRust.LumiaProbe'; Display = 'XMPP Lumia Probe'; ProductId = '4f1e6a2c-8d3b-4c7e-9a51-2b6d0e7f3c19'; File = 'XmppLumiaProbe' }
    'xaml-check'    = @{ Name = 'XmppRust.XamlCheck';  Display = 'XAML Check';       ProductId = '8b2d4e6f-1a3c-4e5b-9d7f-3c5a7e9b1d20'; File = 'XmppXamlCheck' }
    'broker-check'  = @{ Name = 'XmppRust.BrokerCheck'; Display = 'Broker Check';    ProductId = 'f3b5d7e9-0a2c-4e6f-8b1d-3f5a7c9e1b24'; File = 'XmppBrokerCheck' }
    'tokio-check'   = @{ Name = 'XmppRust.TokioCheck'; Display = 'Tokio Check';      ProductId = 'e7a9c1b3-5d2f-4e8a-b6c4-9f1d3a5e7b60'; File = 'XmppTokioCheck'; Dir = 'experiments\prose-arm\tokio-check' }
    'prose-login'   = @{ Name = 'XmppRust.ProseLogin'; Display = 'Prose Login';      ProductId = 'a4c6e8f0-7b9d-4f1a-8c3e-5d7f9b1a3c82'; File = 'XmppProseLogin'; Dir = 'experiments\prose-arm\prose-login' }
}
$id = $apps[$App]

. "$PSScriptRoot\common.ps1"
Set-Location $script:Root
Update-SessionPath

$publisher = 'CN=XmppRust Test'
$arch = @{ thumbv7a = 'arm'; i686 = 'x86'; x86_64 = 'x64' }[$Target]
$triple = "$Target-uwp-windows-msvc"

# ------------------------------------------------------------------ build
if ($id.Dir) {
    if ($Target -ne 'thumbv7a') { Write-Fail "$App só é montado para ARM32"; exit 1 }
    $buildArgs = @('-Release')
    if ($Publico) { $buildArgs += '-Publico' }
    & powershell -NoProfile -ExecutionPolicy Bypass -File "$script:Root\$($id.Dir)\build.ps1" @buildArgs
    $suffix = if ($Publico) { '-publico' } else { '' }
    $exeDir = "target\$(Split-Path $id.Dir -Leaf)$suffix\$triple\release"
} else {
    & "$PSScriptRoot\build-uwp.ps1" -Target $Target -Package lumia-app -Release
    $exeDir = "target\$triple\release"
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# ------------------------------------------------------------------ conferência do pacote público
if ($Publico) {
    # Procura no binário (UTF-8 e UTF-16) as chaves e os caminhos; nunca imprime as chaves.
    Write-Step 'Conferindo o binário público'
    $latin = [Text.Encoding]::GetEncoding(28591)
    $bin = $latin.GetString([IO.File]::ReadAllBytes((Join-Path $script:Root "$exeDir\$App.exe")))
    $parent = Split-Path $script:Root -Parent
    $forbidden = @(
        @{ What = 'usuário do Windows'; Text = $env:USERNAME }
        @{ What = 'pasta do projeto'; Text = $parent }
        @{ What = 'pasta do projeto'; Text = $parent.Replace('\', '/') }
    )
    $keyFile = Join-Path $script:Root 'apis-key.txt'
    if (Test-Path $keyFile) {
        foreach ($m in [regex]::Matches((Get-Content -Raw $keyFile), '[A-Za-z0-9_-]{16,}')) {
            $forbidden += @{ What = 'chave de API'; Text = $m.Value }
        }
    }
    $found = @(foreach ($f in $forbidden) {
        foreach ($enc in [Text.Encoding]::UTF8, [Text.Encoding]::Unicode) {
            $needle = $latin.GetString($enc.GetBytes($f.Text))
            if ($bin.IndexOf($needle, [StringComparison]::OrdinalIgnoreCase) -ge 0) { $f.What }
        }
    }) | Select-Object -Unique
    if ($found) { Write-Fail "o binário ainda tem: $($found -join ', '). Pacote não gerado."; exit 1 }
    Write-Ok 'sem chaves e sem caminhos deste PC'
}

# ------------------------------------------------------------------ pasta do pacote
Write-Step "Montando o pacote ($arch)"
$stage = Join-Path $script:Root "target\appx\$Target\layout-$App"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$stage\Assets" | Out-Null
Copy-Item "$exeDir\$App.exe" $stage
# Ícones e manifesto próprios do app (ex.: apps\redstone-chat), se existirem.
$appAssets = if ($id.Dir) { Join-Path $id.Dir 'assets' } else { $null }
if ($appAssets -and (Test-Path "$appAssets\*.png")) {
    Copy-Item "$appAssets\*.png" "$stage\Assets"
} else {
    Copy-Item "packaging\Assets\*.png" "$stage\Assets"
}
$manifest = if ($id.Dir -and (Test-Path "$($id.Dir)\AppxManifest.xml")) { "$($id.Dir)\AppxManifest.xml" } else { 'packaging\AppxManifest.template.xml' }

$now = Get-Date
$version = "0.1.$($now.ToString('MMdd').TrimStart('0')).$([int]$now.ToString('HHmm'))"
(Get-Content -Raw -Encoding UTF8 $manifest).
    Replace('$name$', $id.Name).
    Replace('$display$', $id.Display).
    Replace('$productid$', $id.ProductId).
    Replace('$exe$', "$App.exe").
    Replace('$version$', $version).
    Replace('$arch$', $arch) | Set-Content -Encoding UTF8 "$stage\AppxManifest.xml"
Write-Ok "$($id.Display), versão $version"

# ------------------------------------------------------------------ makeappx
$sdkBin = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin\$script:SdkVersion\x64"
$appx = Join-Path $script:Root "target\appx\$Target\$($id.File)_${version}_$arch$(if ($Publico) { '_publico' }).appx"
& "$sdkBin\makeappx.exe" pack /o /d $stage /p $appx | Out-Null
if ($LASTEXITCODE -ne 0) {
    & "$sdkBin\makeappx.exe" pack /o /d $stage /p $appx
    Write-Fail 'makeappx falhou'
    exit 1
}
Write-Ok "pacote: $appx"

# ------------------------------------------------------------------ certificado e assinatura
$cert = Get-ChildItem Cert:\CurrentUser\My |
    Where-Object { $_.Subject -eq $publisher -and $_.NotAfter -gt (Get-Date) -and $_.HasPrivateKey } |
    Sort-Object NotAfter -Descending | Select-Object -First 1
if (-not $cert) {
    Write-Host '    Criando certificado de assinatura de teste (só na primeira vez)...'
    $cert = New-SelfSignedCertificate -Type Custom -Subject $publisher -FriendlyName 'XmppRust Lumia (teste)' `
        -KeyUsage DigitalSignature -KeyAlgorithm RSA -KeyLength 2048 -NotAfter (Get-Date).AddYears(3) `
        -CertStoreLocation Cert:\CurrentUser\My `
        -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
}
& "$sdkBin\signtool.exe" sign /q /fd SHA256 /sha1 $cert.Thumbprint /s My $appx
if ($LASTEXITCODE -ne 0) { Write-Fail 'signtool falhou'; exit 1 }
Write-Ok "assinado com $publisher ($($cert.Thumbprint))"

# Certificado público, para instalar no aparelho se ele pedir.
$cer = Join-Path $script:Root "target\appx\$Target\XmppRustTest.cer"
Export-Certificate -Cert $cert -FilePath $cer -Type CERT | Out-Null

# Dependência que vai junto na instalação.
$vclibs = Join-Path ${env:ProgramFiles(x86)} "Microsoft SDKs\Windows Kits\10\ExtensionSDKs\Microsoft.VCLibs\14.0\Appx\Retail\$arch\Microsoft.VCLibs.$arch.14.00.appx"
if (-not (Test-Path $vclibs)) { Write-Warn2 "VCLibs para $arch não encontrado em $vclibs" }

Write-Step 'Pronto'
Write-Host "    Pacote:       $appx"
Write-Host "    Dependência:  $vclibs"
Write-Host "    Certificado:  $cer"
