<#
.SYNOPSIS
  Instala ou atualiza o Mayas Control como serviço do Windows.

.EXAMPLE
  # Prompt do PowerShell como administrador, dentro da pasta extraída do .zip:
  .\install.ps1                         # instala em C:\MayasControl
  .\install.ps1 -Destino D:\Mayas -Porta 8080
#>
param(
    [string]$Destino = "C:\MayasControl",
    [int]$Porta = 8080
)

$ErrorActionPreference = "Stop"

$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw "Abra o PowerShell como administrador."
}

$origem = $PSScriptRoot
$exe = Join-Path $Destino "mayas-server.exe"

# Atualização: para e remove o serviço antigo antes de copiar o binário novo.
if (Get-Service -Name MayasControl -ErrorAction SilentlyContinue) {
    Write-Host "Parando o serviço atual..."
    & $exe service uninstall
    Start-Sleep -Seconds 2
}

New-Item -ItemType Directory -Force -Path $Destino | Out-Null
Copy-Item (Join-Path $origem "mayas-server.exe") $exe -Force
Copy-Item (Join-Path $origem "mayas.env.example") $Destino -Force
Copy-Item (Join-Path $origem "setup-database.sql") $Destino -Force

$envFile = Join-Path $Destino "mayas.env"
if (-not (Test-Path $envFile)) {
    Copy-Item (Join-Path $origem "mayas.env.example") $envFile
    Write-Warning "Criei $envFile. Edite DATABASE_URL com a senha do usuário mayas antes de iniciar."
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

# Faz o serviço esperar o PostgreSQL, se o serviço dele for encontrado.
$pg = Get-Service | Where-Object { $_.Name -like "postgresql*" } | Select-Object -First 1
if ($pg) {
    Write-Host "Dependência: $($pg.Name)"
    & $exe service install --depends-on $pg.Name
} else {
    Write-Warning "Serviço do PostgreSQL não encontrado; instalando sem dependência."
    & $exe service install
}
if ($LASTEXITCODE -ne 0) { throw "Falha ao instalar o serviço." }

$regra = "Mayas Control HTTP $Porta"
if (-not (Get-NetFirewallRule -DisplayName $regra -ErrorAction SilentlyContinue)) {
    New-NetFirewallRule -DisplayName $regra -Direction Inbound -Protocol TCP -LocalPort $Porta -Action Allow | Out-Null
    Write-Host "Liberada a porta $Porta no firewall."
}

Write-Host ""
Write-Host "Instalado em $Destino."
Write-Host "1. Edite $envFile (DATABASE_URL)."
Write-Host "2. Inicie: & '$exe' service start   (ou pelo services.msc)"
Write-Host "3. Teste:  Invoke-RestMethod http://localhost:$Porta/api/health"
Write-Host "Logs em $(Join-Path $Destino 'logs')."
