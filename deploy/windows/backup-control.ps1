<#
.SYNOPSIS
  Backup próprio do Mayas Control: dump do banco "mayas" (PostgreSQL 16),
  arquivos enviados (data\arquivos) e o mayas.env (com a DATA_KEY).
  Não toca nos backups do Hub. Guarda os últimos -Dias dias.

.EXAMPLE
  .\backup-control.ps1                         # backup agora
  .\backup-control.ps1 -Agendar                # cria a tarefa diária 03:30
  .\backup-control.ps1 -Pasta D:\Backups\Control
#>
param(
    [string]$Destino = "C:\NEX7_Control",
    [string]$Pasta = "C:\NEX7_Control\backups",
    [int]$Dias = 14,
    [switch]$Agendar
)
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "postgres.ps1")

if ($Agendar) {
    $script = Join-Path $Destino "backup-control.ps1"
    $acao = New-ScheduledTaskAction -Execute "powershell.exe" `
        -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$script`" -Destino `"$Destino`" -Pasta `"$Pasta`" -Dias $Dias"
    $user = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest
    Register-ScheduledTask -TaskName "NEX7 Control Backup" -Action $acao -Trigger (New-ScheduledTaskTrigger -Daily -At 3:30am) `
        -Principal $user -Force -Description "Backup diário do Mayas Control" | Out-Null
    Write-Host "Tarefa 'NEX7 Control Backup' criada (diária, 03:30)."
    return
}

$envFile = Join-Path $Destino "mayas.env"
$url = (Select-String -Path $envFile -Pattern '^DATABASE_URL=(.+)$').Matches[0].Groups[1].Value.Trim()
if ($url -notmatch '^postgres(?:ql)?://([^:]+):([^@]*)@([^:/]+):(\d+)/(.+)$') { throw "DATABASE_URL em formato inesperado." }
$usuario = $Matches[1]; $senha = [uri]::UnescapeDataString($Matches[2]); $porta = [int]$Matches[4]; $banco = $Matches[5]

$pg = Get-PostgresInstances | Where-Object { $_.Porta -eq $porta } | Select-Object -First 1
if (-not $pg) { throw "Nenhuma instância do PostgreSQL na porta $porta." }
$pgDump = Join-Path (Split-Path -Parent $pg.Psql) "pg_dump.exe"

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$dir = Join-Path $Pasta $stamp
New-Item -ItemType Directory -Force -Path $dir | Out-Null

$env:PGPASSWORD = $senha
try {
    & $pgDump -h localhost -p $porta -U $usuario -Fc -f (Join-Path $dir "mayas.dump") $banco
    if ($LASTEXITCODE -ne 0) { throw "pg_dump falhou." }
} finally { Remove-Item Env:PGPASSWORD -ErrorAction SilentlyContinue }

$arq = Join-Path $Destino "data\arquivos"
if (Test-Path $arq) { Compress-Archive -Path "$arq\*" -DestinationPath (Join-Path $dir "arquivos.zip") -ErrorAction SilentlyContinue }
Copy-Item $envFile (Join-Path $dir "mayas.env") -Force
icacls $dir /inheritance:r /grant:r "*S-1-5-32-544:(OI)(CI)F" "*S-1-5-18:(OI)(CI)F" | Out-Null

Get-ChildItem $Pasta -Directory | Where-Object { $_.Name -match '^\d{8}-\d{6}$' -and $_.LastWriteTime -lt (Get-Date).AddDays(-$Dias) } |
    Remove-Item -Recurse -Force
Write-Host "Backup em $dir"
Write-Host "Copie esta pasta para FORA do servidor (o mayas.env tem a DATA_KEY)."
