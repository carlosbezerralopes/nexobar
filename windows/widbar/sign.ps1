#Requires -Version 7
<#
  Assina o MSIX do companion com o certificado `CN=NexoBar` e carimbo de tempo RFC 3161.
  O carimbo mantém a assinatura válida depois que o certificado vence.

  A chave privada vem de -PfxPath/-PfxPassword ou, sem eles, do cofre do ~/.agents
  (NEXOBAR_ASSINATURA_PFX e NEXOBAR_ASSINATURA_SENHA, namespace PESSOAL). O PFX só entra no
  armazém do usuário (Cert:\CurrentUser\My) durante a assinatura, sem permitir exportação, e sai no fim.
  Nada de material privado fica no repositório nem no pacote.

  Uso:
    pwsh -NoProfile -File windows/widbar/sign.ps1 -Package <unsigned.msix> -Output <signed.msix>
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$Output,
    [string]$PfxPath,
    [securestring]$PfxPassword,
    [string]$TimestampUrl = 'http://timestamp.digicert.com',
    [string]$SignToolPath,
    [string]$Subject = 'CN=NexoBar'
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'A assinatura MSIX exige Windows.' }
$Package = (Resolve-Path -LiteralPath $Package).Path
if ((Get-Item -LiteralPath $Package).Extension -ne '.msix') { throw 'Informe um arquivo .msix.' }

if (!$SignToolPath) {
    $roots = @($env:NUGET_PACKAGES, (Join-Path $HOME '.nuget/packages'), (Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin')) | Where-Object { $_ -and (Test-Path $_) }
    $SignToolPath = $roots | ForEach-Object { Get-ChildItem $_ -Filter signtool.exe -Recurse -ErrorAction SilentlyContinue } |
        Where-Object { $_.Directory.Name -eq 'x64' } | Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
}
if (!$SignToolPath -or !(Test-Path $SignToolPath)) { throw 'signtool.exe ausente. Rode widbar/build.ps1 antes (restaura Microsoft.Windows.SDK.BuildTools) ou informe -SignToolPath.' }

$cleanup = @()
if (!$PfxPath) {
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
try {
    $imported = Import-PfxCertificate -FilePath $PfxPath -CertStoreLocation Cert:\CurrentUser\My -Password $PfxPassword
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
    if ($imported) { Remove-Item -LiteralPath "Cert:\CurrentUser\My\$($imported.Thumbprint)" -DeleteKey -ErrorAction SilentlyContinue }
    foreach ($path in $cleanup) { Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue }
}
