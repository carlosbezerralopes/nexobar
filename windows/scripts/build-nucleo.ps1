#Requires -Version 7
<#
  Compila o núcleo Rust do Windows (CRT estática, release), assina cada .exe com CN=NexoBar e confere o resultado.

  Saída em -OutputDirectory (vira versions\<v>\nucleo\ no instalador):
    nexobar.exe           CLI (estado, config, pedir, leitores) e o serviço por `nexobar servico`
    nexobar-telemetria.exe  a mesma imagem com o subsistema do PE em WINDOWS (sem janela de console);
                          a tarefa agendada "NexoBar Telemetria" o chama com o argumento `servico`.
                          A 0.7.4 o chamava nexobar-servico.exe; o instalador migra a tarefa antiga.
    LICENCAS-RUST.txt     crates de terceiros linkados e suas licenças

  A assinatura usa um certificado que já está em Cert:\CurrentUser\My (-CertificateThumbprint, sem padrão:
  o repositório é público). O carimbo de tempo RFC 3161 mantém a assinatura válida depois que o certificado vence.
  O subsistema é trocado ANTES de assinar; o hash do manifesto do instalador é calculado depois da assinatura.

  Nada é instalado nem publicado. O teste de fumaça roda o serviço com sensores e IA sintéticos em pastas temporárias.

  Uso:
    pwsh -NoProfile -File windows/scripts/build-nucleo.ps1 -OutputDirectory <pasta> -CertificateThumbprint <sha1>
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OutputDirectory,
    [Parameter(Mandatory)][string]$CertificateThumbprint,
    [string]$ArtifactsDirectory,
    [string]$Version = '0.7.5',
    [string]$TimestampUrl = 'http://timestamp.digicert.com',
    [string]$SignToolPath,
    [switch]$SkipSigning
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') { throw 'O núcleo Windows exige Windows x64.' }
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Versão inválida: $Version" }
$projectRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
if (!$ArtifactsDirectory) { $ArtifactsDirectory = Join-Path ([IO.Path]::GetTempPath()) 'NexoBar/nucleo-build' }
$ArtifactsDirectory = [IO.Path]::GetFullPath($ArtifactsDirectory)
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Force $ArtifactsDirectory | Out-Null
if (!(Get-Command cargo -ErrorAction SilentlyContinue)) {
    $cargoBin = Join-Path ($env:USERPROFILE ?? $HOME) '.cargo/bin'
    if (Test-Path (Join-Path $cargoBin 'cargo.exe')) { $env:PATH = $cargoBin + [IO.Path]::PathSeparator + $env:PATH } else { throw 'cargo ausente: instale o rustup (toolchain fixada em rust-toolchain.toml).' }
}

$target = Join-Path $ArtifactsDirectory 'cargo-target'
$env:CARGO_TARGET_DIR = $target
$env:NEXOBAR_VERSAO = $Version
$env:RUSTFLAGS = '-C target-feature=+crt-static'
Push-Location $projectRoot
try {
    Write-Host "Compilando o núcleo Rust $Version (release, CRT estática)…"
    & cargo build --release --locked -p nexobar
    if ($LASTEXITCODE -ne 0) { throw 'cargo build falhou.' }
    $licenses = & cargo tree --locked -p nexobar --target x86_64-pc-windows-msvc -e normal --prefix none --format '{p} | {l}' 2>&1
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree falhou.' }
}
finally { Pop-Location }

$built = Join-Path $target 'release/nexobar.exe'
if (!(Test-Path -LiteralPath $built)) { throw 'nexobar.exe não foi produzido.' }
# A pasta de saída é apagada: só uma pasta vazia ou uma saída anterior deste script (apenas os três arquivos abaixo) é aceita.
if (Test-Path -LiteralPath $OutputDirectory) {
    # nexobar-servico.exe é o nome da 0.7.4: uma saída anterior com ele ainda pode ser substituída.
    $own = @('nexobar.exe', 'nexobar-telemetria.exe', 'nexobar-servico.exe', 'LICENCAS-RUST.txt')
    $foreign = @(Get-ChildItem -LiteralPath $OutputDirectory -Force | Where-Object { $own -notcontains $_.Name -or $_.PSIsContainer })
    if ($foreign.Count -gt 0) { throw "OutputDirectory '$OutputDirectory' não está vazia e tem arquivos que este script não gerou ($($foreign[0].Name)); informe uma pasta nova ou vazia." }
    Remove-Item -LiteralPath $OutputDirectory -Recurse -Force
}
New-Item -ItemType Directory -Force $OutputDirectory | Out-Null
$cli = Join-Path $OutputDirectory 'nexobar.exe'
$service = Join-Path $OutputDirectory 'nexobar-telemetria.exe'
Copy-Item -LiteralPath $built -Destination $cli
Copy-Item -LiteralPath $built -Destination $service

# Subsistema do PE: 2 = WINDOWS (sem console), 3 = CONSOLE. O campo fica 68 bytes depois do início do cabeçalho opcional.
function Get-PeSubsystem([string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $pe = [BitConverter]::ToInt32($bytes, 0x3C)
    if ([Text.Encoding]::ASCII.GetString($bytes, $pe, 4) -ne "PE`0`0") { throw "Não é um PE: $Path" }
    [BitConverter]::ToUInt16($bytes, $pe + 24 + 68)
}
function Set-PeSubsystem([string]$Path, [uint16]$Value) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $pe = [BitConverter]::ToInt32($bytes, 0x3C)
    $field = $pe + 24 + 68
    $bytes[$field] = $Value -band 0xFF; $bytes[$field + 1] = $Value -shr 8
    [IO.File]::WriteAllBytes($Path, $bytes)
}
if ((Get-PeSubsystem $cli) -ne 3) { throw 'nexobar.exe deveria ser um executável de console.' }
Set-PeSubsystem $service 2
if ((Get-PeSubsystem $service) -ne 2) { throw 'Falha ao trocar o subsistema de nexobar-telemetria.exe.' }

# CRT estática: nenhuma dependência do runtime do Visual C++ nem da UCRT redistribuível.
foreach ($exe in @($cli, $service)) {
    $text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($exe))
    foreach ($forbidden in 'VCRUNTIME140', 'MSVCP140', 'api-ms-win-crt') {
        if ($text.IndexOf($forbidden, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$([IO.Path]::GetFileName($exe)) depende de ${forbidden}: a CRT não está estática." }
    }
}

# Teste de fumaça antes de assinar: um passo do serviço com sensores e IA sintéticos, em pastas temporárias.
function Test-NucleoSmoke([string]$Exe, [string[]]$Prefix) {
    $dir = Join-Path $ArtifactsDirectory ('smoke-' + [Guid]::NewGuid().ToString('N'))
    $saved = @{ T = $env:TELEMETRIA_DIR; C = $env:NEXOBAR_CONFIG }
    try {
        $env:TELEMETRIA_DIR = Join-Path $dir 'tel'; $env:NEXOBAR_CONFIG = Join-Path $dir 'cfg'
        New-Item -ItemType Directory -Force $dir | Out-Null
        $process = Start-Process -FilePath $Exe -ArgumentList ($Prefix + @('servico', '--uma-vez', '--sintetico')) -Wait -PassThru -WindowStyle Hidden
        if ($process.ExitCode -ne 0) { throw "$([IO.Path]::GetFileName($Exe)) servico --uma-vez --sintetico saiu com $($process.ExitCode)." }
        foreach ($name in 'atual.json', 'estado.json') {
            if (!(Test-Path -LiteralPath (Join-Path $env:TELEMETRIA_DIR $name))) { throw "$name não foi gravado no teste de fumaça." }
        }
        $estado = Get-Content -LiteralPath (Join-Path $env:TELEMETRIA_DIR 'estado.json') -Raw | ConvertFrom-Json
        if ($estado.produtor -notlike "nexobar/$Version (windows)") { throw "produtor inesperado: $($estado.produtor)" }
    }
    finally { $env:TELEMETRIA_DIR = $saved.T; $env:NEXOBAR_CONFIG = $saved.C; Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue }
}
Test-NucleoSmoke $cli @()
Test-NucleoSmoke $service @()
Write-Host 'Teste de fumaça sintético passou nos dois executáveis.'

if (!$SkipSigning) {
    if (!$SignToolPath) {
        $resolved = & pwsh -NoProfile -File (Join-Path $projectRoot 'windows/widbar/sign.ps1') -ArtifactsDirectory $ArtifactsDirectory -ResolveToolOnly 2>$null | ConvertFrom-Json -ErrorAction SilentlyContinue
        if ($resolved) { $SignToolPath = $resolved.signTool }
        if (!$SignToolPath) {
            $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
            $SignToolPath = Get-ChildItem -LiteralPath $kits -Filter signtool.exe -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Directory.Name -eq 'x64' } | Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
        }
        if (!$SignToolPath) { throw 'signtool.exe x64 ausente: informe -SignToolPath.' }
    }
    $thumbprint = $CertificateThumbprint -replace '\s', ''
    $certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$thumbprint" -ErrorAction SilentlyContinue
    if (!$certificate -or !$certificate.HasPrivateKey) { throw "Certificado $thumbprint ausente de Cert:\CurrentUser\My ou sem chave privada." }
    if ($certificate.Subject -ne 'CN=NexoBar') { throw "Subject inesperado: $($certificate.Subject)" }
    foreach ($exe in @($cli, $service)) {
        & $SignToolPath sign /fd SHA256 /sha1 $certificate.Thumbprint /tr $TimestampUrl /td SHA256 $exe
        if ($LASTEXITCODE -ne 0) { throw "signtool falhou em $([IO.Path]::GetFileName($exe)) ($LASTEXITCODE)." }
    }
    foreach ($exe in @($cli, $service)) {
        $signature = Get-AuthenticodeSignature -LiteralPath $exe
        $name = [IO.Path]::GetFileName($exe)
        if (!$signature.SignerCertificate -or $signature.SignerCertificate.Thumbprint -ne $certificate.Thumbprint) { throw "$name sem a assinatura esperada." }
        if (!$signature.TimeStamperCertificate) { throw "$name sem carimbo de tempo." }
        # `Valid` exige a confiança do certificado neste computador (TrustedPeople); fora dela o status é UnknownError e a integridade é a prova.
        if ($signature.Status -notin 'Valid', 'UnknownError') { throw "$name com assinatura $($signature.Status): $($signature.StatusMessage)" }
        Write-Host "$name assinado por $($signature.SignerCertificate.Subject) ($($signature.Status))."
    }
}

$header = "Crates de terceiros linkados no núcleo Rust $Version (cargo tree, alvo x86_64-pc-windows-msvc, dependências normais).`r`nO texto de cada licença acompanha o código-fonte de cada crate; as licenças aceitas estão em deny.toml.`r`n"
Set-Content -LiteralPath (Join-Path $OutputDirectory 'LICENCAS-RUST.txt') -Value ($header + (($licenses | Sort-Object -Unique) -join "`r`n") + "`r`n") -Encoding utf8NoBOM

[ordered]@{
    directory = $OutputDirectory; version = $Version; signed = (!$SkipSigning)
    files = @(Get-ChildItem -LiteralPath $OutputDirectory -File | ForEach-Object { [ordered]@{ name = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() } })
} | ConvertTo-Json -Depth 4
