#Requires -Version 7
<#
  Extrai IntelMSR.bin e AMDFamily17.bin dos recursos de uma LibreHardwareMonitorLib.dll (0.9.6) e confere o
  SHA-256 contra crates/nexobar-sensores-cpu/src/modulos.rs. Só lê a DLL (metadados .NET); não carrega driver,
  não eleva e não baixa nada.

  Uso:
    pwsh -NoProfile -File windows/scripts/extrair-modulos-pawnio.ps1 -LibreHardwareMonitorLib <dll> -OutputDirectory <pasta>
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$LibreHardwareMonitorLib,
    [Parameter(Mandatory)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$source = Get-Content -LiteralPath (Join-Path $projectRoot 'crates/nexobar-sensores-cpu/src/modulos.rs') -Raw
$pins = [ordered]@{}
foreach ($match in [regex]::Matches($source, 'arquivo:\s*"([^"]+)",\s*sha256:\s*"([0-9a-f]{64})"')) { $pins[$match.Groups[1].Value] = $match.Groups[2].Value }
$assembly = [Reflection.Assembly]::LoadFile((Resolve-Path -LiteralPath $LibreHardwareMonitorLib).Path)
New-Item -ItemType Directory -Force $OutputDirectory | Out-Null
foreach ($name in $pins.Keys) {
    $stream = $assembly.GetManifestResourceStream("LibreHardwareMonitor.Resources.PawnIo.$name")
    if (!$stream) { throw "Recurso $name ausente da DLL." }
    $path = Join-Path $OutputDirectory $name
    $file = [IO.File]::Create($path)
    try { $stream.CopyTo($file) } finally { $file.Dispose(); $stream.Dispose() }
    $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $pins[$name]) { Remove-Item -LiteralPath $path; throw "$name com SHA-256 $hash, diferente do fixado ($($pins[$name]))." }
    Write-Host "$name ok ($hash)."
}
Write-Host 'Acrescente o COPYING (LGPL-2.1) de https://github.com/namazso/PawnIO.Modules à pasta antes do build-sensores-cpu.ps1.'
