#Requires -Version 7
<#
  Ferramenta de teste (não faz parte do instalador): abre um terminal com CLAUDE_CONFIG_DIR apontando para uma pasta
  isolada e roda `claude`, para a pessoa fazer o /login com OUTRA conta sem tocar no login atual de ~/.claude.
  O script não faz login, não lê nem grava credencial. A pasta é só da segunda conta.
  Uso: pwsh -NoProfile -File windows/scripts/test-claude-segunda-conta.ps1 [-ConfigDir D:\agentes\claude-conta2] [-Folder <pasta de trabalho>]
#>
[CmdletBinding()]
param([string]$ConfigDir = 'D:\agentes\claude-conta2', [string]$Folder = $HOME)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Teste Windows.' }
if (!(Test-Path (Split-Path $ConfigDir -Parent))) { $ConfigDir = Join-Path $HOME 'claude-conta2' }
New-Item -ItemType Directory -Force $ConfigDir | Out-Null
$inner = "`$env:CLAUDE_CONFIG_DIR = '$ConfigDir'; Set-Location '$Folder'; Write-Host 'CLAUDE_CONFIG_DIR=' `$env:CLAUDE_CONFIG_DIR; Write-Host 'Faça /login com a OUTRA conta, aceite a pasta como confiável e saia com /exit.'; claude"
Start-Process pwsh -ArgumentList '-NoExit', '-NoProfile', '-Command', $inner
Write-Host "Terminal aberto com CLAUDE_CONFIG_DIR=$ConfigDir"
