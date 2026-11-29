#Requires -Version 5.1
# Compila o prose-login para o Lumia (ver scripts/prose/build-prose-app.ps1).
param([switch]$Release)
& "$PSScriptRoot\..\..\..\scripts\prose\build-prose-app.ps1" -Path experiments/prose-arm/prose-login -Release:$Release
exit $LASTEXITCODE
