#Requires -Version 7
<#
  Assina o MSIX do companion com o certificado `CN=NexoBar` e carimbo de tempo RFC 3161.
  O carimbo mantém a assinatura válida depois que o certificado vence.

  A chave privada vem de -PfxPath/-PfxPassword ou, sem eles, do cofre do ~/.agents
  (NEXOBAR_ASSINATURA_PFX e NEXOBAR_ASSINATURA_SENHA, namespace PESSOAL). O PFX só entra no
  armazém do usuário (Cert:\CurrentUser\My) durante a assinatura, sem permitir exportação, e sai no fim.
  Nada de material privado fica no repositório nem no pacote.

  Com -CertificateThumbprint, o script assina com um certificado que já está em Cert:\CurrentUser\My
  (importado antes, uma vez, sem chave exportável): não lê o cofre, não importa e não remove o certificado.

  Uso:
    pwsh -NoProfile -File windows/widbar/sign.ps1 -Package <unsigned.msix> -Output <signed.msix>
    pwsh -NoProfile -File windows/widbar/sign.ps1 -ArtifactsDirectory <pasta> -ResolveToolOnly
    pwsh -NoProfile -File windows/widbar/sign.ps1 -Package <unsigned.msix> -ResolveToolOnly

  -ResolveToolOnly localiza o signtool.exe x64 e imprime {signTool, source}; sai antes de ler o cofre
  ou tocar em certificado. O signtool vem do pacote Microsoft.Windows.SDK.BuildTools que widbar/build.ps1
  restaura em <ArtifactsDirectory>/nuget. Sem -ArtifactsDirectory, usa a pasta do -Package se ela tiver a
  subpasta nuget; senão TEMP/NexoBar/widbar-build. Passe aqui a mesma pasta usada no build.
#>
[CmdletBinding(DefaultParameterSetName = 'Sign')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Sign')]
    [Parameter(ParameterSetName = 'Resolve')]
    [string]$Package,
    [Parameter(Mandatory, ParameterSetName = 'Sign')][string]$Output,
    [Parameter(Mandatory, ParameterSetName = 'Resolve')][switch]$ResolveToolOnly,
    [string]$PfxPath,
    [securestring]$PfxPassword,
    [string]$CertificateThumbprint,
    [string]$TimestampUrl = 'http://timestamp.digicert.com',
    [string]$SignToolPath,
    [string]$ArtifactsDirectory,
    [string]$PackagesDirectory,
    [string]$Subject = 'CN=NexoBar'
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'A assinatura MSIX exige Windows.' }
if ($Package) {
    $Package = (Resolve-Path -LiteralPath $Package).Path
    # The setup EXE (windows/setup) is signed by the same script and certificate as the companion MSIX.
    if ((Get-Item -LiteralPath $Package).Extension -notin '.msix', '.exe') { throw 'Informe um arquivo .msix ou .exe.' }
}

function Find-NexoBarSignTool {
    param([string]$Directory)
    if (!$Directory -or !(Test-Path -LiteralPath $Directory)) { return $null }
    Get-ChildItem -LiteralPath $Directory -Filter signtool.exe -Recurse -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Directory.Name -eq 'x64' } | Sort-Object FullName -Descending |
        Select-Object -First 1 -ExpandProperty FullName
}

if (!$ArtifactsDirectory) {
    $ArtifactsDirectory = Join-Path ([IO.Path]::GetTempPath()) 'NexoBar/widbar-build'
    if ($Package -and (Test-Path -LiteralPath (Join-Path (Split-Path $Package -Parent) 'nuget'))) {
        $ArtifactsDirectory = Split-Path $Package -Parent
    }
}
$ArtifactsDirectory = [IO.Path]::GetFullPath($ArtifactsDirectory)
if (!$PackagesDirectory) { $PackagesDirectory = Join-Path $ArtifactsDirectory 'nuget' }
$PackagesDirectory = [IO.Path]::GetFullPath($PackagesDirectory)

if ($SignToolPath) {
    if (!(Test-Path -LiteralPath $SignToolPath -PathType Leaf)) { throw "O caminho informado em -SignToolPath não existe: $SignToolPath" }
    $toolSource = 'parâmetro -SignToolPath'
}
else {
    $buildTools = 'microsoft.windows.sdk.buildtools'
    $lock = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'packages.lock.json') -Raw | ConvertFrom-Json
    $sdkToolsVersion = ($lock.dependencies.PSObject.Properties | Select-Object -First 1).Value.'Microsoft.Windows.SDK.BuildTools'.resolved
    $userHome = if ($env:USERPROFILE) { $env:USERPROFILE } else { $HOME }
    $places = @(
        @{ Source = 'pacote restaurado (versão do lock)'; Directory = Join-Path $PackagesDirectory "$buildTools/$sdkToolsVersion/bin" }
        @{ Source = 'pacote restaurado (outras versões)'; Directory = Join-Path $PackagesDirectory $buildTools }
        @{ Source = 'NUGET_PACKAGES'; Directory = $(if ($env:NUGET_PACKAGES) { Join-Path $env:NUGET_PACKAGES $buildTools }) }
        @{ Source = '~/.nuget/packages'; Directory = Join-Path $userHome ".nuget/packages/$buildTools" }
        @{ Source = 'Windows Kits'; Directory = $(if (${env:ProgramFiles(x86)}) { Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin' }) }
    )
    $SignToolPath = $null
    foreach ($place in $places) {
        $found = Find-NexoBarSignTool $place.Directory
        if ($found) { $SignToolPath = $found; $toolSource = $place.Source; break }
    }
    if (!$SignToolPath) {
        $lugares = $places | ForEach-Object { "  - $($_.Source): $($_.Directory ?? '(não definido)')" }
        throw (@('signtool.exe (x64) ausente. Lugares procurados:') + $lugares + @(
            'Rode `pwsh -NoProfile -File windows/widbar/build.ps1 -ArtifactsDirectory <pasta>` e passe o mesmo -ArtifactsDirectory aqui, ou informe -SignToolPath.'
        )) -join [Environment]::NewLine
    }
}

if ($ResolveToolOnly) {
    [ordered]@{ signTool = $SignToolPath; source = $toolSource } | ConvertTo-Json
    exit 0
}

$cleanup = @()
if ($CertificateThumbprint -and $PfxPath) { throw 'Use -CertificateThumbprint ou -PfxPath, não os dois.' }
if (!$PfxPath -and !$CertificateThumbprint) {
    $cofre = Join-Path $HOME '.agents/scripts/_comum/cofre.ps1'
    if (!(Test-Path $cofre)) { throw 'Sem -PfxPath e sem o cofre do ~/.agents nesta máquina.' }
    . $cofre
    $PfxPath = Get-CofreSecret -Nome NEXOBAR_ASSINATURA_PFX -Prefixo PESSOAL
    if (!$PfxPath) { throw 'Item PESSOAL/NEXOBAR_ASSINATURA_PFX ausente do cofre.' }
    $cleanup += $PfxPath   # cópia temporária que o cofre grava para o arquivo
    $plain = Get-CofreSecret -Nome NEXOBAR_ASSINATURA_SENHA -Prefixo PESSOAL
    if (!$plain) { throw 'Item PESSOAL/NEXOBAR_ASSINATURA_SENHA ausente do cofre.' }
    $PfxPassword = ConvertTo-SecureString $plain -AsPlainText -Force; $plain = $null
}
$imported = $null
$importedHere = $false
try {
    if ($CertificateThumbprint) {
        $imported = Get-Item -LiteralPath "Cert:\CurrentUser\My\$($CertificateThumbprint -replace '\s','')" -ErrorAction SilentlyContinue
        if (!$imported -or !$imported.HasPrivateKey) { throw "Certificado $CertificateThumbprint ausente de Cert:\CurrentUser\My ou sem chave privada." }
    }
    else {
        $imported = Import-PfxCertificate -FilePath $PfxPath -CertStoreLocation Cert:\CurrentUser\My -Password $PfxPassword
        $importedHere = $true
    }
    if ($imported.Subject -ne $Subject) { throw "Subject do certificado ($($imported.Subject)) diferente do publisher ($Subject)." }
    if ($imported.NotAfter -lt [DateTime]::Now.AddYears(1)) { throw "Certificado vence em $($imported.NotAfter.ToString('d')); gere outro." }
    New-Item -ItemType Directory -Force (Split-Path ([IO.Path]::GetFullPath($Output)) -Parent) | Out-Null
    Copy-Item -LiteralPath $Package -Destination $Output -Force
    & $SignToolPath sign /fd SHA256 /sha1 $imported.Thumbprint /tr $TimestampUrl /td SHA256 $Output
    if ($LASTEXITCODE -ne 0) { throw "signtool falhou ($LASTEXITCODE)." }
    $signature = Get-AuthenticodeSignature -LiteralPath $Output
    if (!$signature.TimeStamperCertificate) { throw 'Assinatura sem carimbo de tempo.' }
    [ordered]@{ output = (Resolve-Path -LiteralPath $Output).Path; sha256 = (Get-FileHash $Output -Algorithm SHA256).Hash.ToLowerInvariant()
        signer = $signature.SignerCertificate.Subject; thumbprint = $imported.Thumbprint; notAfter = $imported.NotAfter.ToString('o')
        timestamper = $signature.TimeStamperCertificate.Subject; status = [string]$signature.Status } | ConvertTo-Json
}
finally {
    if ($imported -and $importedHere) { Remove-Item -LiteralPath "Cert:\CurrentUser\My\$($imported.Thumbprint)" -DeleteKey -ErrorAction SilentlyContinue }
    foreach ($path in $cleanup) { Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue }
}
