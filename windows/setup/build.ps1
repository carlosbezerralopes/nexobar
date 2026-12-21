#Requires -Version 7
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PortableDirectory,
    [Parameter(Mandatory)][string]$SignedCompanion,
    # Public DER certificate of the signer; defaults to the one committed next to this script (windows/setup/publisher.cer).
    [string]$PublicCertificate = (Join-Path $PSScriptRoot 'publisher.cer'),
    # Folder with the official PawnIO_setup.exe, COPYING.txt (GPL) and README-PawnIO.txt.
    [Parameter(Mandatory)][string]$PawnIODirectory,
    # Output of windows/scripts/build-nucleo.ps1: signed nexobar.exe, nexobar-telemetria.exe and LICENCAS-RUST.txt.
    [Parameter(Mandatory)][string]$NucleoDirectory,
    # Optional, off by default: output of windows/scripts/build-sensores-cpu.ps1. The Rust helper replaces the .NET
    # sensor service and LibreHardwareMonitor under the same name (NexoBar.Sensors.exe), pipe and ACL.
    [string]$SensoresRustDirectory,
    [string]$ArtifactsDirectory,
    [string]$PackagesDirectory
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') { throw 'Build do instalador exige Windows x64.' }
if (!$ArtifactsDirectory) { $ArtifactsDirectory = Join-Path ([IO.Path]::GetTempPath()) 'NexoBar/setup-build' }
$ArtifactsDirectory = [IO.Path]::GetFullPath($ArtifactsDirectory)
if (!$PackagesDirectory) { $PackagesDirectory = Join-Path $ArtifactsDirectory 'nuget' }
$env:NUGET_PACKAGES = [IO.Path]::GetFullPath($PackagesDirectory)
$env:DOTNET_CLI_HOME = Join-Path $ArtifactsDirectory 'dotnet-home'
# Impede o dotnet de gravar <DOTNET_CLI_HOME>\.dotnet\tools no PATH do usuário (acumulava uma entrada por build).
$env:DOTNET_ADD_GLOBAL_TOOLS_TO_PATH = '0'
$env:NUGET_HTTP_CACHE_PATH = Join-Path $ArtifactsDirectory 'nuget-http'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_NOLOGO = '1'
$env:DOTNET_GENERATE_ASPNET_CERTIFICATE = 'false'
New-Item -ItemType Directory -Force $ArtifactsDirectory | Out-Null
if ((& dotnet --version) -notmatch '^10\.') { throw '.NET SDK 10 é obrigatório somente para compilar.' }
$PortableDirectory = (Resolve-Path -LiteralPath $PortableDirectory).Path
$SignedCompanion = (Resolve-Path -LiteralPath $SignedCompanion).Path
Write-Host 'Conferindo versão, identidade e assinatura das entradas…'
if (!(Test-Path -LiteralPath (Join-Path $PortableDirectory 'NexoBar.exe'))) { throw 'Portátil não contém NexoBar.exe.' }
$version = [Diagnostics.FileVersionInfo]::GetVersionInfo((Join-Path $PortableDirectory 'NexoBar.exe')).ProductVersion
if ($version -notmatch '^0\.7\.5([+.-]|$)') { throw "Versão portátil incompatível: $version" }
if ((Get-Item -LiteralPath $SignedCompanion).Extension -ne '.msix') { throw 'Companion deve ser MSIX.' }
$signature = Get-AuthenticodeSignature -LiteralPath $SignedCompanion
if ($signature.Status -ne 'Valid' -or !$signature.SignerCertificate) { throw "Companion sem assinatura válida/confiável no ambiente de build: $($signature.Status). Não aceitar erro de cadeia como prova de integridade. Se o certificado é o publisher.cer deste repositório, confie nele em Cert:\LocalMachine\TrustedPeople, com PowerShell elevado (Import-Certificate -FilePath windows/setup/publisher.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople; em CurrentUser a assinatura continua UnknownError) e repita." }
if (!$signature.TimeStamperCertificate) { throw 'Companion sem carimbo de tempo RFC 3161: a assinatura morreria com o certificado. Assine com widbar/sign.ps1.' }
if ($signature.SignerCertificate.Subject -ne 'CN=NexoBar') { throw 'Publisher inesperado.' }
if ($PublicCertificate) {
    $PublicCertificate = (Resolve-Path -LiteralPath $PublicCertificate).Path
    $certBytes = [IO.File]::ReadAllBytes($PublicCertificate)
    if ([Security.Cryptography.X509Certificates.X509Certificate2]::GetCertContentType($certBytes) -ne 'Cert') { throw 'Somente certificado público DER .cer é permitido; PFX/chaves são recusados.' }
    $cert = [Security.Cryptography.X509Certificates.X509CertificateLoader]::LoadCertificate($certBytes)
    if ($cert.HasPrivateKey -or $cert.Subject -ne 'CN=NexoBar' -or [Convert]::ToHexString($cert.RawData) -ne [Convert]::ToHexString($signature.SignerCertificate.RawData)) { throw 'Certificado não corresponde ao signatário público.' }
    $cert.Dispose()
}
$archive = [IO.Compression.ZipFile]::OpenRead($SignedCompanion)
try {
    if (!$archive.GetEntry('AppxSignature.p7x')) { throw 'MSIX não assinado.' }
    $reader = [IO.StreamReader]::new($archive.GetEntry('AppxManifest.xml').Open())
    try { [xml]$appx = $reader.ReadToEnd() } finally { $reader.Dispose() }
    $identity = $appx.Package.Identity
    if ($identity.Name -ne 'NexoBar.Widget' -or $identity.Publisher -ne 'CN=NexoBar' -or $identity.Version -notmatch '^0\.7\.5\.\d+$' -or $identity.ProcessorArchitecture -ne 'x64') { throw 'Identidade/versão/arquitetura do companion incompatível.' }
    $companionVersion = [string]$identity.Version
    # The companion offers three catalog widgets: each AppExtension needs its plugin.json (same id, same executable) in its public folder.
    $expected = @{ 'com.nexobar.indicators'='Public'; 'com.nexobar.hardware'='PublicHardware'; 'com.nexobar.ai'='PublicAi' }
    $extensions = @($appx.Package.Applications.Application.Extensions.Extension | Where-Object { $_.Category -eq 'windows.appExtension' } | ForEach-Object { $_.AppExtension })
    if ($extensions.Count -ne 3) { throw "Companion deve declarar 3 widgets WidBar; encontrados $($extensions.Count)." }
    foreach ($id in $expected.Keys) {
        $extension = $extensions | Where-Object { $_.Properties.WidBarPluginId -eq $id }
        if (!$extension -or $extension.Name -ne 'com.widbar.widget' -or $extension.PublicFolder -ne $expected[$id]) { throw "AppExtension do widget $id ausente ou com pasta pública errada." }
        $entry = $archive.GetEntry("$($expected[$id])/plugin.json")
        if (!$entry) { throw "plugin.json de $id ausente em $($expected[$id])/." }
        $jsonReader = [IO.StreamReader]::new($entry.Open())
        try { $plugin = $jsonReader.ReadToEnd().TrimStart([char]0xFEFF) | ConvertFrom-Json } finally { $jsonReader.Dispose() }
        if ($plugin.id -ne $id -or $plugin.executable -ne 'NexoBar.Widget.exe') { throw "plugin.json de $id inconsistente." }
    }
} finally { $archive.Dispose() }
$context = Join-Path $ArtifactsDirectory ('payload-' + [Guid]::NewGuid().ToString('N'))
Write-Host 'Preparando payload interno com documentação/licenças e hashes…'
$stage = Join-Path $context 'files'
New-Item -ItemType Directory -Force (Join-Path $stage 'app'),(Join-Path $stage 'companion') | Out-Null
$files = @(Get-ChildItem -LiteralPath $PortableDirectory -Recurse -File | Where-Object {
    $relative = [IO.Path]::GetRelativePath($PortableDirectory, $_.FullName).Replace('\','/')
    $relative -notmatch '(^|/)(native-tests|widbar-source|bin|obj|cache|caches|logs|reports|\.git)(/|$)' -and
    $_.Extension -notin @('.pdb','.pfx','.p12','.key','.pem','.ps1','.cs','.csproj','.nupkg','.log') -and $_.Name -ne 'package-manifest.json' -and
    ($_.Extension -in @('.exe','.dll','.md','.txt','.xml','.dat','.bin') -or $_.Name -in @('NexoBar.deps.json','NexoBar.runtimeconfig.json') -or $relative -match '^(licenses|docs)/' -or $_.Name -match '^(LICENSE|LICENCE|COPYING)')
})
foreach ($file in $files) {
    if (($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "Link no portátil: $($file.Name)" }
    $relative = [IO.Path]::GetRelativePath($PortableDirectory, $file.FullName)
    $destination = Join-Path (Join-Path $stage 'app') $relative
    New-Item -ItemType Directory -Force (Split-Path $destination -Parent) | Out-Null
    Copy-Item -LiteralPath $file.FullName -Destination $destination
}
# Reject private material anywhere in the input tree rather than accidentally shipping it.
if (Get-ChildItem -LiteralPath $PortableDirectory -Recurse -File | Where-Object { $_.Extension -in @('.pfx','.p12','.key','.pem') }) { throw 'Material privado no portátil: remova-o da entrada do build.' }
Copy-Item -LiteralPath $SignedCompanion -Destination (Join-Path $stage 'companion/NexoBar.Widget.msix')
if ($PublicCertificate) { Copy-Item -LiteralPath $PublicCertificate -Destination (Join-Path $stage 'companion/publisher.cer') }
# Rust core: both executables must already be signed by the publisher certificate; they land in versions\<v>\nucleo\.
$NucleoDirectory = (Resolve-Path -LiteralPath $NucleoDirectory).Path
$nucleoStage = Join-Path $stage 'app/nucleo'
New-Item -ItemType Directory -Force $nucleoStage | Out-Null
foreach ($name in 'nexobar.exe', 'nexobar-telemetria.exe') {
    $source = Join-Path $NucleoDirectory $name
    if (!(Test-Path -LiteralPath $source)) { throw "Núcleo sem $name em $NucleoDirectory (rode windows/scripts/build-nucleo.ps1)." }
    $exeSignature = Get-AuthenticodeSignature -LiteralPath $source
    if (!$exeSignature.SignerCertificate -or $exeSignature.Status -notin 'Valid', 'UnknownError') { throw "$name sem assinatura utilizável: $($exeSignature.Status)." }
    if ($exeSignature.SignerCertificate.Subject -ne 'CN=NexoBar' -or !$exeSignature.TimeStamperCertificate) { throw "$name não está assinado por CN=NexoBar com carimbo de tempo." }
    if ([Convert]::ToHexString($exeSignature.SignerCertificate.RawData) -ne [Convert]::ToHexString($signature.SignerCertificate.RawData)) { throw "$name assinado por outro certificado que o do companion." }
    $exeText = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($source))
    foreach ($forbidden in 'VCRUNTIME140', 'MSVCP140', 'api-ms-win-crt') { if ($exeText.IndexOf($forbidden, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$name depende de ${forbidden}: CRT não estática." } }
    Copy-Item -LiteralPath $source -Destination (Join-Path $nucleoStage $name)
}
$smoke = Join-Path $context 'smoke'
$savedTel, $savedCfg = $env:TELEMETRIA_DIR, $env:NEXOBAR_CONFIG
try {
    $env:TELEMETRIA_DIR = Join-Path $smoke 'tel'; $env:NEXOBAR_CONFIG = Join-Path $smoke 'cfg'
    $run = Start-Process -FilePath (Join-Path $nucleoStage 'nexobar-telemetria.exe') -ArgumentList 'servico', '--uma-vez', '--sintetico' -Wait -PassThru -WindowStyle Hidden
    if ($run.ExitCode -ne 0) { throw "nexobar-telemetria.exe servico --uma-vez --sintetico saiu com $($run.ExitCode)." }
    if ((Get-Content -LiteralPath (Join-Path $env:TELEMETRIA_DIR 'estado.json') -Raw | ConvertFrom-Json).produtor -ne 'nexobar/0.7.5 (windows)') { throw 'produtor do núcleo diferente de nexobar/0.7.5 (windows).' }
}
finally { $env:TELEMETRIA_DIR, $env:NEXOBAR_CONFIG = $savedTel, $savedCfg; Remove-Item -LiteralPath $smoke -Recurse -Force -ErrorAction SilentlyContinue }
if (Test-Path -LiteralPath (Join-Path $NucleoDirectory 'LICENCAS-RUST.txt')) { Copy-Item -LiteralPath (Join-Path $NucleoDirectory 'LICENCAS-RUST.txt') -Destination $nucleoStage } else { throw 'LICENCAS-RUST.txt ausente do núcleo.' }
# Sensor service: self-contained single file, installed under Program Files by the elevated helper.
$PawnIODirectory = (Resolve-Path -LiteralPath $PawnIODirectory).Path
$pawnio = Join-Path $PawnIODirectory 'PawnIO_setup.exe'
# Official 2.2.0 release digest; any other binary is refused.
if ((Get-FileHash -LiteralPath $pawnio -Algorithm SHA256).Hash.ToLowerInvariant() -ne '1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032') { throw 'PawnIO_setup.exe diferente da release oficial 2.2.0.' }
$pawnioSignature = Get-AuthenticodeSignature -LiteralPath $pawnio
if ($pawnioSignature.Status -ne 'Valid' -or $pawnioSignature.SignerCertificate.Subject -notmatch '(^|, )CN=namazso\.eu(,|$)') { throw 'Assinatura do PawnIO inválida.' }
New-Item -ItemType Directory -Force (Join-Path $stage 'sensors/licenses') | Out-Null
if ($SensoresRustDirectory) {
    # Rust helper (nexobar-sensores-cpu): PawnIO by IOCTL, modules pinned by SHA-256; no .NET and no LHM in the service.
    $SensoresRustDirectory = (Resolve-Path -LiteralPath $SensoresRustDirectory).Path
    Write-Host 'Usando o serviço de sensores em Rust (-SensoresRustDirectory)…'
    $pinSource = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../crates/nexobar-sensores-cpu/src/modulos.rs') -Raw
    $pins = [ordered]@{}
    foreach ($match in [regex]::Matches($pinSource, 'arquivo:\s*"([^"]+)",\s*sha256:\s*"([0-9a-f]{64})"')) { $pins[$match.Groups[1].Value] = $match.Groups[2].Value }
    if ($pins.Count -ne 2) { throw 'modulos.rs deveria fixar exatamente dois módulos.' }
    $rustExe = Join-Path $SensoresRustDirectory 'NexoBar.Sensors.exe'
    if (!(Test-Path -LiteralPath $rustExe)) { throw 'NexoBar.Sensors.exe ausente de -SensoresRustDirectory.' }
    # Mesma porta do núcleo: assinatura válida (exe alterado depois de assinado dá HashMismatch), CN=NexoBar, carimbo
    # de tempo e o mesmo certificado do companion; depois a porta comum com build-sensores-cpu.ps1 (CRT, rede, fumaça).
    $rustSignature = Get-AuthenticodeSignature -LiteralPath $rustExe
    if (!$rustSignature.SignerCertificate -or $rustSignature.Status -notin 'Valid', 'UnknownError') { throw "NexoBar.Sensors.exe (Rust) sem assinatura utilizável: $($rustSignature.Status)." }
    if ($rustSignature.SignerCertificate.Subject -ne 'CN=NexoBar' -or !$rustSignature.TimeStamperCertificate) { throw 'NexoBar.Sensors.exe (Rust) não está assinado por CN=NexoBar com carimbo de tempo.' }
    if ([Convert]::ToHexString($rustSignature.SignerCertificate.RawData) -ne [Convert]::ToHexString($signature.SignerCertificate.RawData)) { throw 'NexoBar.Sensors.exe (Rust) assinado por outro certificado que o do companion.' }
    . (Join-Path $PSScriptRoot '../scripts/portao-sensores-rust.ps1')
    Assert-NexoBarSensoresRust -Exe $rustExe -WorkDirectory $context
    Copy-Item -LiteralPath $rustExe -Destination (Join-Path $stage 'sensors/NexoBar.Sensors.exe')
    foreach ($name in $pins.Keys) {
        $module = Join-Path $SensoresRustDirectory $name
        if (!(Test-Path -LiteralPath $module) -or (Get-FileHash -LiteralPath $module -Algorithm SHA256).Hash.ToLowerInvariant() -ne $pins[$name]) { throw "$name ausente ou diferente do SHA-256 fixado." }
        Copy-Item -LiteralPath $module -Destination (Join-Path $stage "sensors/$name")
    }
    foreach ($name in 'PawnIO.Modules-COPYING.txt', 'README-PawnIO-Modules.txt') {
        $license = Join-Path $SensoresRustDirectory "licenses/$name"
        if (!(Test-Path -LiteralPath $license)) { throw "licenses/$name ausente de -SensoresRustDirectory." }
        Copy-Item -LiteralPath $license -Destination (Join-Path $stage "sensors/licenses/$name")
    }
    Copy-Item -LiteralPath (Join-Path $SensoresRustDirectory 'LICENCAS-RUST.txt') -Destination (Join-Path $stage 'sensors/licenses/LICENCAS-RUST-SENSORES.txt')
}
else {
    $sensorsPublish = Join-Path $context 'sensors-publish'
    Write-Host 'Publicando serviço de sensores autocontido…'
    & dotnet publish (Join-Path $PSScriptRoot '../sensors/NexoBar.Sensors.csproj') -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true --artifacts-path (Join-Path $ArtifactsDirectory 'sensors') -o $sensorsPublish
    if ($LASTEXITCODE -ne 0) { throw 'Build do serviço de sensores falhou.' }
    Copy-Item -LiteralPath (Join-Path $sensorsPublish 'NexoBar.Sensors.exe') -Destination (Join-Path $stage 'sensors/NexoBar.Sensors.exe')
    Get-ChildItem -LiteralPath (Join-Path $PortableDirectory 'licenses') -File | Where-Object Name -match 'LibreHardwareMonitor|netcore\.app\.runtime' | Copy-Item -Destination (Join-Path $stage 'sensors/licenses')
}
Copy-Item -LiteralPath $pawnio -Destination (Join-Path $stage 'sensors/PawnIO_setup.exe')
Copy-Item -LiteralPath (Join-Path $PawnIODirectory 'COPYING.txt') -Destination (Join-Path $stage 'sensors/licenses/PawnIO-COPYING.txt')
Copy-Item -LiteralPath (Join-Path $PawnIODirectory 'README-PawnIO.txt') -Destination (Join-Path $stage 'sensors/licenses/README-PawnIO.txt')
$entries = @(Get-ChildItem -LiteralPath $stage -Recurse -File | Sort-Object FullName | ForEach-Object {
    [ordered]@{ Path = [IO.Path]::GetRelativePath($stage, $_.FullName).Replace('\','/'); Bytes = $_.Length; Sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
})
$manifest = [ordered]@{ SchemaVersion=1; Version='0.7.5'; Architecture='x64'; CompanionName='NexoBar.Widget'; CompanionPublisher='CN=NexoBar'; CompanionVersion=$companionVersion; Files=$entries }
$manifest | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $context 'manifest.json') -Encoding utf8NoBOM
$output = [IO.Compression.ZipFile]::Open((Join-Path $context 'payload.zip'), [IO.Compression.ZipArchiveMode]::Create)
try { foreach ($file in Get-ChildItem -LiteralPath $stage -Recurse -File) { [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($output, $file.FullName, [IO.Path]::GetRelativePath($stage,$file.FullName).Replace('\','/'), [IO.Compression.CompressionLevel]::Optimal) | Out-Null } }
finally { $output.Dispose() }
& dotnet run --project (Join-Path $PSScriptRoot 'tests/NexoBar.Setup.Tests.csproj') -c Release --artifacts-path $ArtifactsDirectory -- (Join-Path $ArtifactsDirectory 'tests')
if ($LASTEXITCODE -ne 0) { throw 'Fixtures de instalação falharam.' }
$publish = Join-Path $ArtifactsDirectory 'publish'
Write-Host 'Publicando instalador WPF autocontido…'
& dotnet publish (Join-Path $PSScriptRoot 'NexoBar.Setup.csproj') -c Release -r win-x64 --self-contained true --artifacts-path $ArtifactsDirectory -p:SetupPayloadDirectory=$context -o $publish
if ($LASTEXITCODE -ne 0) { throw 'Build self-contained falhou.' }
$exe = Join-Path $publish 'NexoBar-Setup-x64.exe'
if (!(Test-Path -LiteralPath $exe)) { throw 'Executável não produzido.' }
$env:DOTNET_BUNDLE_EXTRACT_BASE_DIR = Join-Path $ArtifactsDirectory 'runtime-extract'
Write-Host 'Verificando payload e assinatura MSIX incorporados (sem instalação)…'
$verification = Start-Process -FilePath $exe -ArgumentList '--verify-embedded-payload' -WindowStyle Hidden -PassThru -Wait -RedirectStandardOutput (Join-Path $ArtifactsDirectory 'embedded-verification.json') -RedirectStandardError (Join-Path $ArtifactsDirectory 'embedded-verification-error.txt')
if ($verification.ExitCode -ne 0) { throw "Payload incorporado recusado: $($verification.ExitCode). Leia embedded-verification-error.txt." }
[ordered]@{ exe=$exe; bytes=(Get-Item -LiteralPath $exe).Length; sha256=(Get-FileHash -LiteralPath $exe).Hash.ToLowerInvariant(); version='0.7.5'; selfContained=$true; singleFile=$true; signedExe=$false; payloadContext=$context; embeddedVerification=(Get-Content -Raw (Join-Path $ArtifactsDirectory 'embedded-verification.json')); deployment='não executado; Store/MSIX/trust simulados no harness' } | ConvertTo-Json -Depth 6 | Tee-Object -FilePath (Join-Path $ArtifactsDirectory 'build-result.json')
