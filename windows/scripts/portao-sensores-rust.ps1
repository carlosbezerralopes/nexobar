#Requires -Version 7
<#
  Porta única do exe do serviço de sensores em Rust (NexoBar.Sensors.exe), usada por build-sensores-cpu.ps1 e por
  windows/setup/build.ps1. Carregue com dot-source e chame Assert-NexoBarSensoresRust.

  Confere:
    - CRT estática: nenhum VCRUNTIME140, MSVCP140 nem api-ms-win-crt-* no binário;
    - sem rede: nenhuma das DLLs de rede abaixo no binário;
    - fumaça: `--once` numa cópia isolada, sem os módulos PawnIO ao lado, sai 3 com a amostra v1 e o CpuStatus
      "indisponível: módulo PawnIO ausente". Sem os módulos, o --once nunca abre o driver, nem num shell elevado.
#>

# Prefixos da CRT dinâmica: casam por substring (api-ms-win-crt-runtime-l1-1-0.dll e outras).
$script:NexoBarCrtDinamica = @('VCRUNTIME140', 'MSVCP140', 'api-ms-win-crt')
# DLLs de rede: casam pelo nome completo.
$script:NexoBarDllsDeRede = @('WS2_32.dll', 'WINHTTP.dll', 'WININET.dll', 'MSWSOCK.dll', 'DNSAPI.dll', 'IPHLPAPI.dll', 'URLMON.dll')

function Assert-NexoBarSensoresRust {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][string]$Exe,
        # Pasta de trabalho da fumaça; uma subpasta nova é criada e apagada no fim.
        [Parameter(Mandatory)][string]$WorkDirectory
    )
    $text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($Exe))
    foreach ($forbidden in $script:NexoBarCrtDinamica) {
        if ($text.IndexOf($forbidden, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "NexoBar.Sensors.exe depende de ${forbidden}: CRT não estática." }
    }
    foreach ($forbidden in $script:NexoBarDllsDeRede) {
        if ($text.IndexOf($forbidden, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "NexoBar.Sensors.exe importa ${forbidden}: rede." }
    }
    $smokeDir = Join-Path $WorkDirectory ('smoke-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force $smokeDir | Out-Null
    try {
        $smokeExe = Join-Path $smokeDir 'NexoBar.Sensors.exe'
        Copy-Item -LiteralPath $Exe -Destination $smokeExe
        $smokeOut = Join-Path $smokeDir 'once.json'
        $process = Start-Process -FilePath $smokeExe -ArgumentList '--once' -Wait -PassThru -WindowStyle Hidden -RedirectStandardOutput $smokeOut
        $sample = Get-Content -LiteralPath $smokeOut -Raw | ConvertFrom-Json
        if ($process.ExitCode -ne 3 -or $sample.SchemaVersion -ne 1 -or $null -eq $sample.Disks -or $sample.CpuStatus -ne 'indisponível: módulo PawnIO ausente') { throw "Fumaça do --once falhou: saída $($process.ExitCode), CpuStatus '$($sample.CpuStatus)'." }
        Write-Host "Fumaça: --once sem módulos saiu com 3; CpuStatus = $($sample.CpuStatus)."
    }
    finally { Remove-Item -LiteralPath $smokeDir -Recurse -Force -ErrorAction SilentlyContinue }
}
