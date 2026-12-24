<#
.SYNOPSIS
  Atualiza ou desfaz (rollback) o Mayas Control instalado por install-control.ps1.

.EXAMPLE
  .\atualizar-control.ps1 -NovoExe C:\temp\pacote\mayas-server.exe   # atualiza (faz backup antes)
  .\atualizar-control.ps1 -Rollback                                   # volta ao executável anterior
#>
param(
    [string]$NovoExe,
    [switch]$Rollback,
    [string]$Destino = "C:\NEX7_Control",
    [int]$Porta = 8110,
    [string]$NomeTarefa = "NEX7 Control"
)
$ErrorActionPreference = "Stop"
$exe = Join-Path $Destino "mayas-server.exe"
if (-not (Test-Path $exe)) { throw "Mayas Control não encontrado em $Destino." }
if (-not $Rollback -and -not (Test-Path $NovoExe)) { throw "Informe -NovoExe com o caminho do novo mayas-server.exe, ou use -Rollback." }

if (-not $Rollback) {
    & (Join-Path $PSScriptRoot "backup-control.ps1") -Destino $Destino -Pasta (Join-Path $Destino "backups")
}
Stop-ScheduledTask -TaskName $NomeTarefa -ErrorAction SilentlyContinue
Get-Process -Name "mayas-server" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
Start-Sleep -Seconds 2

if ($Rollback) {
    if (-not (Test-Path "$exe.anterior")) { throw "Não há $exe.anterior." }
    Copy-Item $exe "$exe.rollback-$(Get-Date -Format yyyyMMdd-HHmmss)" -Force
    Copy-Item "$exe.anterior" $exe -Force
    Write-Warning "Se a versão nova aplicou migrações no banco, restaure também o dump (veja CONTROL-NEX7.md)."
} else {
    Copy-Item $exe "$exe.anterior" -Force
    Copy-Item $NovoExe $exe -Force
}

Start-ScheduledTask -TaskName $NomeTarefa
$ok = $false
for ($i = 0; $i -lt 40 -and -not $ok; $i++) {
    Start-Sleep -Seconds 1
    try { $ok = ((Invoke-RestMethod "http://127.0.0.1:$Porta/api/health" -TimeoutSec 2).status -eq "ok") } catch { }
}
if ($ok) { Write-Host "No ar: $(& $exe --version)" -ForegroundColor Green } else { Write-Warning "Sem resposta. Veja $Destino\logs." }
