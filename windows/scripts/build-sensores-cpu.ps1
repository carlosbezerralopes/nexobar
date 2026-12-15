#Requires -Version 7
<#
  Compila o serviço de sensores em Rust (nexobar-sensores-cpu, CRT estática, release), assina com CN=NexoBar
  e monta a pasta que o instalador recebe em -SensoresRustDirectory.

  Saída em -OutputDirectory (vira sensors\ no instalador e C:\Program Files\NexoBar\Sensores\ na máquina):
    NexoBar.Sensors.exe              o binário Rust com o nome do serviço .NET: os clientes (SensorClient.cs e
                                     nexobar-sensores) conferem que o servidor do pipe roda esse caminho
    IntelMSR.bin, AMDFamily17.bin    módulos PawnIO, sem alteração, conferidos pelo SHA-256 fixado em
                                     crates/nexobar-sensores-cpu/src/modulos.rs (a mesma fonte que o binário usa)
    licenses/PawnIO.Modules-COPYING.txt   LGPL-2.1 dos módulos
    licenses/README-PawnIO-Modules.txt    origem dos módulos e onde está o código-fonte
    LICENCAS-RUST.txt                crates de terceiros linkados

  -ModulosDirectory precisa de IntelMSR.bin, AMDFamily17.bin e COPYING (o texto LGPL-2.1 do repositório
  namazso/PawnIO.Modules). windows/scripts/extrair-modulos-pawnio.ps1 extrai os dois .bin de uma DLL do LHM.

  Nada é instalado, elevado nem publicado. O teste de fumaça roda `--once` numa cópia do exe sem os módulos: o driver
  nunca é aberto, a amostra sai em JSON, a CPU fica indisponível e a saída é 3.

  Uso:
    pwsh -NoProfile -File windows/scripts/build-sensores-cpu.ps1 -OutputDirectory <pasta> -ModulosDirectory <pasta> -CertificateThumbprint <sha1>
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OutputDirectory,
    [Parameter(Mandatory)][string]$ModulosDirectory,
    [string]$CertificateThumbprint,
    [string]$ArtifactsDirectory,
    [string]$TimestampUrl = 'http://timestamp.digicert.com',
    [string]$SignToolPath,
    [switch]$SkipSigning
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') { throw 'O serviço de sensores exige Windows x64.' }
if (!$SkipSigning -and !$CertificateThumbprint) { throw 'Informe -CertificateThumbprint ou -SkipSigning.' }
$projectRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
if (!$ArtifactsDirectory) { $ArtifactsDirectory = Join-Path ([IO.Path]::GetTempPath()) 'NexoBar/sensores-cpu-build' }
$ArtifactsDirectory = [IO.Path]::GetFullPath($ArtifactsDirectory)
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
$ModulosDirectory = (Resolve-Path -LiteralPath $ModulosDirectory).Path
New-Item -ItemType Directory -Force $ArtifactsDirectory | Out-Null
if (!(Get-Command cargo -ErrorAction SilentlyContinue)) {
    $cargoBin = Join-Path ($env:USERPROFILE ?? $HOME) '.cargo/bin'
    if (Test-Path (Join-Path $cargoBin 'cargo.exe')) { $env:PATH = $cargoBin + [IO.Path]::PathSeparator + $env:PATH } else { throw 'cargo ausente: instale o rustup (toolchain fixada em rust-toolchain.toml).' }
}

# Os hashes aceitos vêm do código-fonte do binário: uma só fonte para o build e para a conferência em tempo de execução.
$source = Get-Content -LiteralPath (Join-Path $projectRoot 'crates/nexobar-sensores-cpu/src/modulos.rs') -Raw
$pins = [ordered]@{}
foreach ($match in [regex]::Matches($source, 'arquivo:\s*"([^"]+)",\s*sha256:\s*"([0-9a-f]{64})"')) { $pins[$match.Groups[1].Value] = $match.Groups[2].Value }
if ($pins.Count -ne 2) { throw 'modulos.rs deveria fixar exatamente dois módulos.' }
foreach ($name in $pins.Keys) {
    $path = Join-Path $ModulosDirectory $name
    if (!(Test-Path -LiteralPath $path)) { throw "$name ausente de $ModulosDirectory." }
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -ne $pins[$name]) { throw "$name diferente do SHA-256 fixado em modulos.rs." }
}
$copying = Join-Path $ModulosDirectory 'COPYING'
if (!(Test-Path -LiteralPath $copying)) { throw 'COPYING (LGPL-2.1 do PawnIO.Modules) ausente de -ModulosDirectory.' }
$copyingText = Get-Content -LiteralPath $copying -Raw
if ($copyingText -notmatch 'GNU LESSER GENERAL PUBLIC LICENSE' -or $copyingText -notmatch 'Version 2\.1') { throw 'COPYING não é a LGPL-2.1.' }

$target = Join-Path $ArtifactsDirectory 'cargo-target'
$env:CARGO_TARGET_DIR = $target
$env:RUSTFLAGS = '-C target-feature=+crt-static'
Push-Location $projectRoot
try {
    Write-Host 'Compilando nexobar-sensores-cpu (release, CRT estática)…'
    & cargo build --release --locked -p nexobar-sensores-cpu
    if ($LASTEXITCODE -ne 0) { throw 'cargo build falhou.' }
    $licenses = & cargo tree --locked -p nexobar-sensores-cpu --target x86_64-pc-windows-msvc -e normal --prefix none --format '{p} | {l}' 2>&1
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree falhou.' }
}
finally { Pop-Location }
$built = Join-Path $target 'release/nexobar-sensores-cpu.exe'
if (!(Test-Path -LiteralPath $built)) { throw 'nexobar-sensores-cpu.exe não foi produzido.' }

if (Test-Path -LiteralPath $OutputDirectory) {
    $own = @('NexoBar.Sensors.exe', 'IntelMSR.bin', 'AMDFamily17.bin', 'LICENCAS-RUST.txt', 'licenses')
    $foreign = @(Get-ChildItem -LiteralPath $OutputDirectory -Force | Where-Object { $own -notcontains $_.Name })
    if ($foreign.Count -gt 0) { throw "OutputDirectory '$OutputDirectory' tem arquivos que este script não gerou ($($foreign[0].Name)); informe uma pasta nova ou vazia." }
    Remove-Item -LiteralPath $OutputDirectory -Recurse -Force
}
New-Item -ItemType Directory -Force (Join-Path $OutputDirectory 'licenses') | Out-Null
$exe = Join-Path $OutputDirectory 'NexoBar.Sensors.exe'
Copy-Item -LiteralPath $built -Destination $exe
foreach ($name in $pins.Keys) { Copy-Item -LiteralPath (Join-Path $ModulosDirectory $name) -Destination $OutputDirectory }
Copy-Item -LiteralPath $copying -Destination (Join-Path $OutputDirectory 'licenses/PawnIO.Modules-COPYING.txt')
$readme = @(
    'Modulos PawnIO (IntelMSR.bin, AMDFamily17.bin) - redistribuidos sem alteracao pelo instalador do NexoBar.'
    'Licenca: LGPL-2.1 (PawnIO.Modules-COPYING.txt). Autor: namazso.'
    'Codigo-fonte correspondente: https://github.com/namazso/PawnIO.Modules/tree/0.2.2 (release 0.2.2).'
    'Origem destes arquivos: recursos LibreHardwareMonitor.Resources.PawnIo.*.bin do LibreHardwareMonitorLib 0.9.6'
    '(https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/tree/3d331e3370efb858411f19511373eff65a218701),'
    'que os trouxe da release 0.2.2 do PawnIO.Modules (commit 4b3ed8bb4623, PR 2174 do LibreHardwareMonitor).'
) + @($pins.Keys | ForEach-Object { "SHA256 de ${_}: $($pins[$_])" }) + @(
    'O servico NexoBar Sensores confere o SHA256 antes de carregar o modulo e fala com o driver PawnIO so pelo IOCTL do dispositivo.'
    'Para usar outra versao dos modulos, troque o hash em crates/nexobar-sensores-cpu/src/modulos.rs e recompile (codigo MIT, publico).'
)
Set-Content -LiteralPath (Join-Path $OutputDirectory 'licenses/README-PawnIO-Modules.txt') -Value $readme -Encoding utf8NoBOM

# CRT estática e nenhuma biblioteca de rede na tabela de importação.
$text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($exe))
foreach ($forbidden in 'VCRUNTIME140', 'MSVCP140', 'api-ms-win-crt', 'WS2_32', 'WINHTTP', 'WININET', 'MSWSOCK', 'DNSAPI', 'IPHLPAPI', 'URLMON') {
    if ($text.IndexOf($forbidden + '.dll', [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "NexoBar.Sensors.exe importa ${forbidden}.dll." }
}

# Fumaça numa cópia sem os módulos: o --once nunca abre o driver, nem num shell elevado. Sai 3 com a amostra v1.
$smokeDir = Join-Path $ArtifactsDirectory ('smoke-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $smokeDir | Out-Null
try {
    $smokeExe = Join-Path $smokeDir 'NexoBar.Sensors.exe'
    Copy-Item -LiteralPath $exe -Destination $smokeExe
    $smokeOut = Join-Path $smokeDir 'once.json'
    $process = Start-Process -FilePath $smokeExe -ArgumentList '--once' -Wait -PassThru -WindowStyle Hidden -RedirectStandardOutput $smokeOut
    $sample = Get-Content -LiteralPath $smokeOut -Raw | ConvertFrom-Json
    if ($process.ExitCode -ne 3 -or $sample.SchemaVersion -ne 1 -or $null -eq $sample.Disks -or $sample.CpuStatus -ne 'indisponível: módulo PawnIO ausente') { throw "Fumaça do --once falhou: saída $($process.ExitCode), CpuStatus '$($sample.CpuStatus)'." }
    Write-Host "Fumaça: --once sem módulos saiu com 3; CpuStatus = $($sample.CpuStatus)."
}
finally { Remove-Item -LiteralPath $smokeDir -Recurse -Force -ErrorAction SilentlyContinue }

if (!$SkipSigning) {
    if (!$SignToolPath) {
        $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
        $SignToolPath = Get-ChildItem -LiteralPath $kits -Filter signtool.exe -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Directory.Name -eq 'x64' } | Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
        if (!$SignToolPath) { throw 'signtool.exe x64 ausente: informe -SignToolPath.' }
    }
    $thumbprint = $CertificateThumbprint -replace '\s', ''
    $certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$thumbprint" -ErrorAction SilentlyContinue
    if (!$certificate -or !$certificate.HasPrivateKey) { throw "Certificado $thumbprint ausente de Cert:\CurrentUser\My ou sem chave privada." }
    if ($certificate.Subject -ne 'CN=NexoBar') { throw "Subject inesperado: $($certificate.Subject)" }
    & $SignToolPath sign /fd SHA256 /sha1 $certificate.Thumbprint /tr $TimestampUrl /td SHA256 $exe
    if ($LASTEXITCODE -ne 0) { throw "signtool falhou ($LASTEXITCODE)." }
    $signature = Get-AuthenticodeSignature -LiteralPath $exe
    if (!$signature.SignerCertificate -or $signature.SignerCertificate.Thumbprint -ne $certificate.Thumbprint) { throw 'NexoBar.Sensors.exe sem a assinatura esperada.' }
    if (!$signature.TimeStamperCertificate) { throw 'NexoBar.Sensors.exe sem carimbo de tempo.' }
    if ($signature.Status -notin 'Valid', 'UnknownError') { throw "Assinatura $($signature.Status): $($signature.StatusMessage)" }
}

$header = "Crates de terceiros linkados no servico de sensores Rust (cargo tree, alvo x86_64-pc-windows-msvc, dependencias normais).`r`n"
Set-Content -LiteralPath (Join-Path $OutputDirectory 'LICENCAS-RUST.txt') -Value ($header + (($licenses | Sort-Object -Unique) -join "`r`n") + "`r`n") -Encoding utf8NoBOM

[ordered]@{
    directory = $OutputDirectory; signed = (!$SkipSigning)
    files = @(Get-ChildItem -LiteralPath $OutputDirectory -File -Recurse | ForEach-Object { [ordered]@{ name = [IO.Path]::GetRelativePath($OutputDirectory, $_.FullName); bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() } })
} | ConvertTo-Json -Depth 4
