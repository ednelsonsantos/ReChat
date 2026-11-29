#Requires -Version 5.1
# Compila o RedstoneChat para o Lumia (ver scripts/prose/build-prose-app.ps1).
param([switch]$Release, [switch]$Publico)
& "$PSScriptRoot\..\..\scripts\prose\build-prose-app.ps1" -Path apps/redstone-chat -Release:$Release -Publico:$Publico
exit $LASTEXITCODE
