<#
.SYNOPSIS
  Instala ou atualiza o Mayas Control no servidor que já hospeda o NEX7/MayasHub,
  sem tocar nas pastas, tarefas, banco ou Caddy do Hub.

.DESCRIPTION
  Diferenças para o install.ps1 (que registra um serviço do Windows na 8080):
  - pasta própria (padrão C:\NEX7_Control);
  - escuta só em 127.0.0.1:8110 (o Caddy é quem recebe o tráfego);
  - usa o PostgreSQL 16 (porta 5433), nunca o 18 do Hub;
  - roda como TAREFA AGENDADA "NEX7 Control" (SYSTEM, ao ligar o servidor,
    com religamento), no mesmo padrão do "NEX7 Servidor";
  - NÃO cria regra de firewall (a porta não é aberta para a rede);
  - NÃO mexe no Caddyfile nem no túnel Cloudflare.

  Em atualização (mayas.env já existe) o banco e o mayas.env são preservados e
  o executável anterior fica em mayas-server.exe.anterior (para rollback).

.EXAMPLE
  # PowerShell como administrador, dentro da pasta extraída do .zip:
  .\install-control.ps1
  .\install-control.ps1 -SomenteVerificar     # só mostra o que faria
#>
param(
    [string]$Destino = "C:\NEX7_Control",
    [int]$Porta = 8110,
    [int]$PostgresVersao = 16,
    [string]$Dominio = "control.mayashub.com.br",
    [string]$NomeTarefa = "NEX7 Control",
    [switch]$SomenteVerificar
)

$ErrorActionPreference = "Stop"
$origem = $PSScriptRoot
. (Join-Path $origem "postgres.ps1")

function Get-TextoPlano([Security.SecureString]$s) {
    $ptr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($s)
    try { [Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr) }
    finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr) }
}

$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw "Abra o PowerShell como administrador."
}
if ($Destino -match '^[A-Za-z]:\\NEX7\\?$') { throw "Destino não pode ser a pasta do Hub (C:\NEX7)." }

$pg = Select-PostgresInstance -Versao $PostgresVersao
if ($pg.Porta -eq 5432 -and $PostgresVersao -ne 18) {
    Write-Warning "A instância escolhida está na 5432 (normalmente a do Hub). Confira com: Get-PostgresInstances"
}
Write-Host "PostgreSQL $($pg.Versao) ($($pg.Servico)) na porta $($pg.Porta)."
Write-Host "Destino: $Destino   Escuta: 127.0.0.1:$Porta   Tarefa: $NomeTarefa   Domínio: $Dominio"

# A porta não pode estar em uso por outra coisa (a nossa própria, em atualização, tudo bem).
$exe = Join-Path $Destino "mayas-server.exe"
$envFile = Join-Path $Destino "mayas.env"
$emUso = Get-NetTCPConnection -State Listen -LocalPort $Porta -ErrorAction SilentlyContinue
if ($emUso) {
    $dono = (Get-Process -Id $emUso[0].OwningProcess -ErrorAction SilentlyContinue).Path
    if ($dono -ne $exe) { throw "A porta $Porta já está em uso por $dono. Escolha outra com -Porta." }
}
if ($SomenteVerificar) { Write-Host "Verificação ok. Nada foi alterado."; return }

if ($pg.Status -ne "Running") { Start-Service $pg.Servico }

function Parar-Control {
    $t = Get-ScheduledTask -TaskName $NomeTarefa -ErrorAction SilentlyContinue
    if ($t) { Stop-ScheduledTask -TaskName $NomeTarefa -ErrorAction SilentlyContinue }
    # Só o processo cujo executável é o do Mayas Control; nunca outros.
    Get-Process -Name "mayas-server" -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $exe } | Stop-Process -Force
    Start-Sleep -Seconds 2
}

# 1. Banco (só na primeira instalação).
$databaseUrl = $null
if (-not (Test-Path $envFile)) {
    $senhaPostgres = Get-TextoPlano (Read-Host "Senha do usuário 'postgres' do PostgreSQL $($pg.Versao)" -AsSecureString)
    $senhaMayas = Get-TextoPlano (Read-Host "Defina uma senha para o usuário 'mayas' (mín. 12 caracteres)" -AsSecureString)
    if ($senhaMayas.Length -lt 12) { throw "Use uma senha de pelo menos 12 caracteres." }
    if ($senhaMayas.Contains('"')) { throw "A senha não pode conter aspas duplas." }
    $env:PGPASSWORD = $senhaPostgres
    try {
        & $pg.Psql -h localhost -p $pg.Porta -U postgres -d postgres -v senha="$senhaMayas" -f (Join-Path $origem "setup-database.sql")
        if ($LASTEXITCODE -ne 0) { throw "Falha ao preparar o banco (veja o psql acima)." }
    } finally { Remove-Item Env:PGPASSWORD -ErrorAction SilentlyContinue }
    $databaseUrl = "postgres://mayas:$([uri]::EscapeDataString($senhaMayas))@localhost:$($pg.Porta)/mayas"
}

# 2. Para a versão em execução (atualização) e guarda o executável anterior.
New-Item -ItemType Directory -Force -Path $Destino | Out-Null
if (Test-Path $exe) {
    Parar-Control
    Copy-Item $exe "$exe.anterior" -Force
}

# 3. Arquivos.
foreach ($f in "mayas-server.exe", "mayas.env.example", "setup-database.sql", "postgres.ps1",
               "backup-control.ps1", "atualizar-control.ps1", "CONTROL-NEX7.md") {
    $p = Join-Path $origem $f
    if (Test-Path $p) { Copy-Item $p (Join-Path $Destino $f) -Force }
}

if ($databaseUrl) {
    $linhas = @(
        "# Mayas Control no servidor NEX7. Gerado por install-control.ps1.",
        "DATABASE_URL=$databaseUrl",
        "BIND_ADDR=127.0.0.1:$Porta",
        "DATABASE_MAX_CONNECTIONS=10",
        "RUN_MIGRATIONS=true",
        "COOKIE_SECURE=true",
        "PUBLIC_DOMAIN=$Dominio",
        "STORAGE_DIR=$(Join-Path $Destino 'data\arquivos')",
        "LOG_DIR=logs",
        "LOG_FORMAT=pretty",
        "RUST_LOG=info,mayas=debug,tower_http=info"
    )
    [IO.File]::WriteAllLines($envFile, $linhas, (New-Object Text.UTF8Encoding($false)))
    icacls $envFile /inheritance:r /grant:r "*S-1-5-32-544:F" "*S-1-5-18:F" | Out-Null
    Write-Host "Gravado $envFile."
}
if (-not (Select-String -Path $envFile -Pattern '^\s*DATA_KEY=' -Quiet)) {
    $bytes = New-Object byte[] 32
    [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    $hex = -join ($bytes | ForEach-Object { $_.ToString("x2") })
    Add-Content -Path $envFile -Value "DATA_KEY=$hex"
    Write-Warning "Gerei DATA_KEY em $envFile. GUARDE UMA COPIA FORA DO SERVIDOR: sem ela as anamneses não abrem."
}
New-Item -ItemType Directory -Force -Path (Join-Path $Destino "data\arquivos"), (Join-Path $Destino "logs") | Out-Null

# 4. Tarefa agendada (SYSTEM, ao ligar, religa se cair), como o "NEX7 Servidor".
$acao = New-ScheduledTaskAction -Execute $exe -WorkingDirectory $Destino
$gatilho = New-ScheduledTaskTrigger -AtStartup
$gatilho.Delay = "PT45S"   # dá tempo do PostgreSQL subir
$cfg = New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) `
    -MultipleInstances IgnoreNew
$user = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest
Register-ScheduledTask -TaskName $NomeTarefa -Action $acao -Trigger $gatilho -Settings $cfg -Principal $user -Force `
    -Description "Mayas Control (127.0.0.1:$Porta). Gerenciado por install-control.ps1." | Out-Null
Write-Host "Tarefa '$NomeTarefa' registrada."

# 5. Inicia e testa localmente.
Start-ScheduledTask -TaskName $NomeTarefa
$ok = $false
for ($i = 0; $i -lt 40 -and -not $ok; $i++) {
    Start-Sleep -Seconds 1
    try { $ok = ((Invoke-RestMethod "http://127.0.0.1:$Porta/api/health" -TimeoutSec 2).status -eq "ok") } catch { }
}
if ($ok) { Write-Host "Mayas Control no ar em http://127.0.0.1:$Porta" -ForegroundColor Green }
else { Write-Warning "Sem resposta em 40 s. Veja $(Join-Path $Destino 'logs')." }
Write-Host "Próximos passos (Caddy, DNS, túnel e backup): veja CONTROL-NEX7.md. Nada disso foi feito aqui."
