<#
.SYNOPSIS
  Instala ou atualiza o Mayas Control como serviço do Windows, usando um
  PostgreSQL já instalado no servidor.

.DESCRIPTION
  1. Acha as instâncias do PostgreSQL pelos serviços do Windows (não precisa
     do psql no PATH) e usa a mais nova, ou a de -PostgresVersao.
  2. Na primeira instalação, cria o usuário/banco do Mayas nessa instância
     (pede a senha do usuário "postgres" e define a do usuário "mayas").
  3. Copia o executável, grava o mayas.env com a porta certa, registra o
     serviço dependendo do serviço do PostgreSQL, libera a porta no firewall,
     inicia e testa.

.EXAMPLE
  # PowerShell como administrador, dentro da pasta extraída do .zip:
  .\install.ps1                          # usa o PostgreSQL mais novo
  .\install.ps1 -PostgresVersao 16       # usa a instância do 16
  .\install.ps1 -Destino D:\Mayas -Porta 8081
#>
param(
    [string]$Destino = "C:\MayasControl",
    [int]$Porta = 8080,
    [int]$PostgresVersao = 0,
    [switch]$PularBanco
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

Write-Host "Instâncias do PostgreSQL encontradas:"
Get-PostgresInstances | Format-Table Servico, Versao, Porta, Status -AutoSize | Out-Host
$pg = Select-PostgresInstance -Versao $PostgresVersao
Write-Host "Usando PostgreSQL $($pg.Versao) ($($pg.Servico)) na porta $($pg.Porta)."
if ($pg.Status -ne "Running") {
    Write-Host "Iniciando $($pg.Servico)..."
    Start-Service $pg.Servico
}

$exe = Join-Path $Destino "mayas-server.exe"
$envFile = Join-Path $Destino "mayas.env"

# 1. Banco (só na primeira instalação, quando ainda não há mayas.env).
if (-not (Test-Path $envFile) -and -not $PularBanco) {
    $senhaPostgres = Get-TextoPlano (Read-Host "Senha do usuário 'postgres' do PostgreSQL $($pg.Versao)" -AsSecureString)
    $senhaMayas = Get-TextoPlano (Read-Host "Defina uma senha para o usuário 'mayas' (usado pelo sistema)" -AsSecureString)
    if ($senhaMayas.Length -lt 12) { throw "Use uma senha de pelo menos 12 caracteres para o usuário mayas." }
    if ($senhaMayas.Contains('"')) { throw "A senha do usuário mayas não pode conter aspas duplas." }

    $env:PGPASSWORD = $senhaPostgres
    try {
        & $pg.Psql -h localhost -p $pg.Porta -U postgres -d postgres -v senha="$senhaMayas" -f (Join-Path $origem "setup-database.sql")
        if ($LASTEXITCODE -ne 0) { throw "Falha ao preparar o banco (veja a mensagem do psql acima)." }
    } finally {
        Remove-Item Env:PGPASSWORD -ErrorAction SilentlyContinue
    }
    $senhaUrl = [uri]::EscapeDataString($senhaMayas)
    $databaseUrl = "postgres://mayas:$senhaUrl@localhost:$($pg.Porta)/mayas"
} else {
    $databaseUrl = $null
}

# 2. Para o serviço antigo, se for atualização.
if (Get-Service -Name MayasControl -ErrorAction SilentlyContinue) {
    Write-Host "Removendo o serviço atual para atualizar..."
    & $exe service uninstall
    Start-Sleep -Seconds 2
}

# 3. Arquivos.
New-Item -ItemType Directory -Force -Path $Destino | Out-Null
foreach ($f in "mayas-server.exe", "mayas.env.example", "setup-database.sql", "postgres.ps1", "LEIA-ME.md") {
    Copy-Item (Join-Path $origem $f) (Join-Path $Destino $f) -Force
}

if ($databaseUrl) {
    $conteudo = Get-Content (Join-Path $origem "mayas.env.example") |
        ForEach-Object {
            if ($_ -match '^DATABASE_URL=') { "DATABASE_URL=$databaseUrl" }
            elseif ($_ -match '^BIND_ADDR=') { "BIND_ADDR=0.0.0.0:$Porta" }
            else { $_ }
        }
    # UTF-8 sem BOM (o PowerShell 5.1 colocaria BOM com -Encoding UTF8).
    [IO.File]::WriteAllLines($envFile, $conteudo, (New-Object Text.UTF8Encoding($false)))
    # Só administradores e o sistema leem o arquivo com a senha.
    icacls $envFile /inheritance:r /grant:r "*S-1-5-32-544:F" "*S-1-5-18:F" | Out-Null
    Write-Host "Gravado $envFile."
} elseif (-not (Test-Path $envFile)) {
    Copy-Item (Join-Path $origem "mayas.env.example") $envFile
    Write-Warning "Criei $envFile a partir do modelo. Edite DATABASE_URL antes de iniciar."
}

# Chave que cifra anamneses e documentos no banco (AN-01 a AN-03). Gerada uma
# vez; sem ela os dados cifrados não abrem. Guarde uma cópia fora do servidor.
if (-not (Select-String -Path $envFile -Pattern '^\s*DATA_KEY=' -Quiet)) {
    $bytes = New-Object byte[] 32
    [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    $hex = -join ($bytes | ForEach-Object { $_.ToString("x2") })
    Add-Content -Path $envFile -Value "`r`n# Chave dos dados sensíveis (gerada na instalação). Faça cópia segura.`r`nDATA_KEY=$hex"
    Write-Warning "Gerei DATA_KEY em $envFile. Guarde uma cópia dessa linha em local seguro: sem ela as anamneses não abrem."
}

# 4. Serviço, dependendo do serviço do PostgreSQL escolhido.
& $exe service install --depends-on $pg.Servico
if ($LASTEXITCODE -ne 0) { throw "Falha ao instalar o serviço." }

$regra = "Mayas Control HTTP $Porta"
if (-not (Get-NetFirewallRule -DisplayName $regra -ErrorAction SilentlyContinue)) {
    New-NetFirewallRule -DisplayName $regra -Direction Inbound -Protocol TCP -LocalPort $Porta -Action Allow | Out-Null
    Write-Host "Liberada a porta $Porta no firewall."
}

# 5. Inicia e testa.
& $exe service start
$ok = $false
for ($i = 0; $i -lt 30 -and -not $ok; $i++) {
    Start-Sleep -Seconds 1
    try {
        $r = Invoke-RestMethod "http://localhost:$Porta/api/health" -TimeoutSec 2
        $ok = ($r.status -eq "ok")
    } catch { }
}
Write-Host ""
if ($ok) {
    Write-Host "Mayas Control no ar: http://localhost:$Porta" -ForegroundColor Green
} else {
    Write-Warning "O serviço não respondeu em 30 s. Veja os logs em $(Join-Path $Destino 'logs')."
}
