#Requires -Version 7
[CmdletBinding()]
param(
    [ValidateSet('x64','arm64')][string]$Architecture = 'x64',
    [string]$ArtifactsDirectory,
    [string]$PackagesDirectory,
    [string]$Publisher = 'CN=NexoBar',
    [string]$MakeAppxPath,
    # Package revision (4th version field). Default: 5-minute ticks since 2026-11-01, so every rebuild of the same
    # app version is newer than the installed widget and the installer replaces it.
    [ValidateRange(0, 65535)][int]$Revision = [int][Math]::Floor(([DateTime]::UtcNow - [DateTime]::new(2026, 11, 1, 0, 0, 0, [DateTimeKind]::Utc)).TotalMinutes / 5),
    [switch]$ContractOnly
)
$ErrorActionPreference = 'Stop'
if (!$ArtifactsDirectory) { $ArtifactsDirectory = Join-Path ([IO.Path]::GetTempPath()) 'NexoBar/widbar-build' }
$ArtifactsDirectory = [IO.Path]::GetFullPath($ArtifactsDirectory)
New-Item -ItemType Directory -Force $ArtifactsDirectory | Out-Null
$env:DOTNET_CLI_HOME = Join-Path $ArtifactsDirectory 'dotnet-home'
# Impede o dotnet de gravar <DOTNET_CLI_HOME>\.dotnet\tools no PATH do usuário (acumulava uma entrada por build).
$env:DOTNET_ADD_GLOBAL_TOOLS_TO_PATH = '0'
if (!$PackagesDirectory) { $PackagesDirectory = Join-Path $ArtifactsDirectory 'nuget' }
$env:NUGET_PACKAGES = [IO.Path]::GetFullPath($PackagesDirectory)
$env:DOTNET_GENERATE_ASPNET_CERTIFICATE = 'false'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_NOLOGO = '1'
$sdk = & dotnet --version
if ($LASTEXITCODE -ne 0 -or $sdk -notmatch '^10\.') { throw '.NET SDK 10 é obrigatório.' }
& dotnet run --project (Join-Path $PSScriptRoot 'tests/Bridge.Tests.csproj') -c Release --artifacts-path (Join-Path $ArtifactsDirectory 'tests')
if ($LASTEXITCODE -ne 0) { throw 'Contratos da bridge falharam.' }
$project = Join-Path $PSScriptRoot 'NexoBar.Widget.csproj'
if ($ContractOnly) {
    & dotnet build $project -c Release -p:ContractBuild=true "-p:RuntimeIdentifier=win-$Architecture" --artifacts-path (Join-Path $ArtifactsDirectory 'contracts')
    if ($LASTEXITCODE -ne 0) { throw 'Compilação C# contra SDK real falhou.' }
    Write-Output 'Contrato C# compilado. Não é um executável WinUI/MSIX; XAML, ativação e UI exigem Windows.'
    exit 0
}
if (!$IsWindows) { throw 'WinUI/XAML e MakeAppx exigem Windows nativo. Use -ContractOnly para conferir C# no macOS/Linux.' }
& dotnet restore $project "-p:RuntimeIdentifier=win-$Architecture" --artifacts-path (Join-Path $ArtifactsDirectory 'build')
if ($LASTEXITCODE -ne 0) { throw 'Restore do companion falhou.' }
if (!$MakeAppxPath) {
    $lock = Get-Content (Join-Path $PSScriptRoot 'packages.lock.json') -Raw | ConvertFrom-Json
    $sdkToolsVersion = ($lock.dependencies.PSObject.Properties | Select-Object -First 1).Value.'Microsoft.Windows.SDK.BuildTools'.resolved
    $sdkTools = Join-Path $env:NUGET_PACKAGES "microsoft.windows.sdk.buildtools/$sdkToolsVersion/bin"
    if (Test-Path $sdkTools) {
        $MakeAppxPath = Get-ChildItem $sdkTools -Filter makeappx.exe -Recurse | Where-Object { $_.Directory.Name -eq 'x64' } | Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
    }
    if (!$MakeAppxPath) {
        $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
        if (Test-Path $kits) {
            $MakeAppxPath = Get-ChildItem $kits -Filter makeappx.exe -Recurse | Where-Object { $_.Directory.Name -eq 'x64' } | Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
        }
    }
}
if (!$MakeAppxPath -or !(Test-Path $MakeAppxPath)) { throw 'MakeAppx.exe ausente no pacote SDK restaurado e no Windows SDK. Informe -MakeAppxPath.' }
$stage = [IO.Path]::GetFullPath((Join-Path $ArtifactsDirectory "stage-$Architecture"))
if (![IO.Path]::GetRelativePath($ArtifactsDirectory, $stage).Equals("stage-$Architecture", [StringComparison]::OrdinalIgnoreCase)) { throw 'Stage fora do diretório de artefatos.' }
if (Test-Path $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
$payload = $stage
New-Item -ItemType Directory -Force $payload,(Join-Path $stage 'Public'),(Join-Path $stage 'Assets') | Out-Null
& dotnet publish $project -c Release "-p:RuntimeIdentifier=win-$Architecture" --self-contained true -p:WindowsAppSDKSelfContained=true --artifacts-path (Join-Path $ArtifactsDirectory 'build') -o $payload
if ($LASTEXITCODE -ne 0) { throw 'Compilação WinUI falhou.' }
Get-ChildItem $payload -Recurse -Filter '*.pdb' -File | Remove-Item -Force
$licenses = Join-Path $payload 'licenses'
New-Item -ItemType Directory -Force $licenses | Out-Null
$projectRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
Copy-Item (Join-Path $projectRoot 'LICENSE') (Join-Path $payload 'LICENSE') -Force
Copy-Item (Join-Path $projectRoot 'THIRD_PARTY_NOTICES.md') (Join-Path $payload 'THIRD_PARTY_NOTICES.md') -Force
Copy-Item (Join-Path $projectRoot 'docs/ATTRIBUTION.md') (Join-Path $licenses 'ATTRIBUTION.md') -Force
Copy-Item (Join-Path $PSScriptRoot 'LICENSE-WidBar-SDK.txt') $licenses
Get-ChildItem $env:NUGET_PACKAGES -Recurse -File | Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|THIRD.PARTY)' -and $_.Extension -notin '.dll','.xml' } | ForEach-Object {
    $name = [IO.Path]::GetRelativePath($env:NUGET_PACKAGES, $_.FullName).Replace([IO.Path]::DirectorySeparatorChar, '_')
    Copy-Item $_.FullName (Join-Path $licenses $name)
}
$catalog = Join-Path $PSScriptRoot 'obj/widbar/plugin.json'
if (!(Test-Path $catalog)) { throw 'SDK não gerou plugin.json.' }
Copy-Item $catalog (Join-Path $stage 'Public/plugin.json')
# Same executable, three catalog widgets (generic slots): the host starts one process per plugin id and the plugin reads its catalog item from the pipe name.
# Ids and public folders never change; only the display names and descriptions do. The SDK catalog file (Public) carries the Slot 1 text too.
$slots = @(@('Public','com.nexobar.indicators','NexoBar · Slot 1','Mostra o Slot 1 configurado no NexoBar (de fábrica: todos os indicadores).',600), @('PublicHardware','com.nexobar.hardware','NexoBar · Slot 2','Mostra o Slot 2 configurado no NexoBar (de fábrica: CPU, GPU, RAM, SSD e demais sensores).',450), @('PublicAi','com.nexobar.ai','NexoBar · Slot 3','Mostra o Slot 3 configurado no NexoBar (de fábrica: Claude, Codex, Kiro, Antigravity e demais cotas).',450))
foreach ($extra in $slots) {
    $folder = Join-Path $stage $extra[0]
    New-Item -ItemType Directory -Force $folder | Out-Null
    $json = (Get-Content $catalog -Raw | ConvertFrom-Json)
    $json.id = $extra[1]; $json.name = $extra[2]; $json.description = $extra[3]; $json.previewWidth = $extra[4]
    [IO.File]::WriteAllText((Join-Path $folder 'plugin.json'), ($json | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
}
[xml]$manifest = Get-Content (Join-Path $PSScriptRoot 'Package.appxmanifest')
$manifest.Package.Identity.Publisher = $Publisher
$manifest.Package.Identity.ProcessorArchitecture = $Architecture
$baseVersion = [Version]$manifest.Package.Identity.Version
$manifest.Package.Identity.Version = "$($baseVersion.Major).$($baseVersion.Minor).$($baseVersion.Build).$Revision"
$manifest.Save((Join-Path $stage 'AppxManifest.xml'))
# Reproducible package marks, rendered locally; no generated or remote artwork dependencies.
Add-Type -AssemblyName System.Drawing.Common
foreach ($entry in @(@('StoreLogo',50),@('Square150x150Logo',150),@('Square44x44Logo',44))) {
    $size = [int]$entry[1]
    $bitmap = [Drawing.Bitmap]::new($size,$size)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $graphics.Clear([Drawing.Color]::FromArgb(25,74,110))
    $font = [Drawing.Font]::new('Segoe UI',([single]($size*.55)),[Drawing.FontStyle]::Bold,[Drawing.GraphicsUnit]::Pixel)
    $format = [Drawing.StringFormat]::new(); $format.Alignment = 'Center'; $format.LineAlignment = 'Center'
    $graphics.DrawString('N',$font,[Drawing.Brushes]::White,[Drawing.RectangleF]::new(0,0,$size,$size),$format)
    $bitmap.Save((Join-Path $stage "Assets/$($entry[0]).png"),[Drawing.Imaging.ImageFormat]::Png)
    $format.Dispose(); $font.Dispose(); $graphics.Dispose(); $bitmap.Dispose()
}
$output = Join-Path $ArtifactsDirectory "NexoBar-WidBar-$Architecture-unsigned.msix"
& $MakeAppxPath pack /d $stage /p $output /o
if ($LASTEXITCODE -ne 0 -or !(Test-Path $output)) { throw 'Empacotamento MSIX falhou.' }
[ordered]@{ path=$output; sha256=(Get-FileHash $output -Algorithm SHA256).Hash.ToLowerInvariant(); sdk=$sdk; widBarSdk='2.1.0'; windowsAppSdk='2.3.1'; signed=$false; installed=$false; nativeUiVerified=$false } | ConvertTo-Json
