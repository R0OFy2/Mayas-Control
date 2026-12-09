# Funções para achar as instâncias do PostgreSQL instaladas como serviço do
# Windows (instalador EDB), sem depender do psql estar no PATH.
# Uso: . .\postgres.ps1; Get-PostgresInstances | Format-Table

function Get-PostgresInstances {
    $servicos = Get-Service -Name "postgresql*" -ErrorAction SilentlyContinue
    foreach ($s in $servicos) {
        $chave = "HKLM:\SYSTEM\CurrentControlSet\Services\$($s.Name)"
        $imagem = (Get-ItemProperty -Path $chave -Name ImagePath -ErrorAction SilentlyContinue).ImagePath
        if (-not $imagem) { continue }

        # Ex.: "C:\Program Files\PostgreSQL\18\bin\pg_ctl.exe" runservice -N "postgresql-x64-18" -D "C:\Program Files\PostgreSQL\18\data" -w
        $bin = $null
        if ($imagem -match '^\s*"([^"]+)"') { $bin = Split-Path -Parent $Matches[1] }
        elseif ($imagem -match '^\s*(\S+)') { $bin = Split-Path -Parent $Matches[1] }

        $dados = $null
        if ($imagem -match '-D\s+"([^"]+)"') { $dados = $Matches[1] }
        elseif ($imagem -match '-D\s+(\S+)') { $dados = $Matches[1] }

        $porta = 5432
        if ($dados) {
            $conf = Join-Path $dados "postgresql.conf"
            if (Test-Path $conf) {
                foreach ($linha in Get-Content $conf) {
                    if ($linha -match '^\s*port\s*=\s*(\d+)') { $porta = [int]$Matches[1] }
                }
            }
        }

        $versao = 0
        if ($dados -and (Test-Path (Join-Path $dados "PG_VERSION"))) {
            $versao = [int]((Get-Content (Join-Path $dados "PG_VERSION") -TotalCount 1).Trim())
        } elseif ($s.Name -match '(\d+)\s*$') {
            $versao = [int]$Matches[1]
        }

        [pscustomobject]@{
            Servico = $s.Name
            Versao  = $versao
            Porta   = $porta
            Status  = [string]$s.Status
            Psql    = if ($bin) { Join-Path $bin "psql.exe" } else { $null }
            Dados   = $dados
        }
    }
}

# Escolhe a instância: a da versão pedida ou, sem versão, a mais nova.
function Select-PostgresInstance([int]$Versao = 0) {
    $todas = @(Get-PostgresInstances)
    if ($todas.Count -eq 0) { throw "Nenhum serviço do PostgreSQL encontrado (postgresql*)." }
    if ($Versao -gt 0) {
        $escolhida = $todas | Where-Object { $_.Versao -eq $Versao } | Select-Object -First 1
        if (-not $escolhida) {
            $lista = ($todas | ForEach-Object { $_.Versao }) -join ", "
            throw "PostgreSQL $Versao não encontrado. Instâncias: $lista."
        }
    } else {
        $escolhida = $todas | Sort-Object Versao -Descending | Select-Object -First 1
    }
    if ($escolhida.Versao -lt 13) { throw "PostgreSQL $($escolhida.Versao) é antigo demais; o Mayas precisa do 13 ou mais novo." }
    if (-not (Test-Path $escolhida.Psql)) { throw "psql.exe não encontrado em $($escolhida.Psql)." }
    return $escolhida
}
