# Mayas Control no servidor NEX7 (Windows Server 2016)

Passo a passo para instalar o Mayas Control **ao lado** do MayasHub/NEX7 e dos
outros sistemas, em `https://control.mayashub.com.br`. Tudo que mexe no que já
existe (Caddy, DNS, túnel) está marcado **[A APROVAR]**: o pacote não faz isso
sozinho.

## O que fica onde

| Item | Valor |
| --- | --- |
| Pasta | `C:\NEX7_Control` (o Hub continua em `C:\NEX7`, intocado) |
| Escuta | `127.0.0.1:8110` (só a própria máquina; sem regra de firewall) |
| Banco | PostgreSQL **16**, porta **5433**, banco `mayas`, usuário `mayas` (sem superusuário). O 18 (porta 5432, do Hub) não é usado |
| Execução | tarefa agendada **NEX7 Control** (SYSTEM, ao ligar, religa a cada 1 min se cair). Sem NSSM e sem `cloudflared service install` |
| Backup | tarefa agendada **NEX7 Control Backup** (diária, 03:30) em `C:\NEX7_Control\backups` |
| Caminho público | túnel Cloudflare, catch-all, `http://localhost:8091` (Caddy), roteado pelo Host para `127.0.0.1:8110` |

## 1. Pré-requisitos (só leitura, pode rodar agora)

PowerShell como administrador:

```powershell
Get-NetTCPConnection -State Listen -LocalPort 8110 -ErrorAction SilentlyContinue   # deve voltar vazio
Get-Service postgresql*                                                           # o 16 deve estar Running
Get-ScheduledTask | Where-Object TaskName -like "NEX7*"                          # só para ver os nomes do Hub
```

Precisa também de ~500 MB livres em `C:` e da senha do usuário `postgres` **do
PostgreSQL 16** (não a do 18).

## 2. Obter o pacote

No GitHub, aba **Actions** do repositório, abra a última execução verde do CI
e baixe o artefato `mayas-control-windows-x64`. Extraia em uma pasta temporária
(ex.: `C:\Temp\mayas-pacote`). Ele traz `mayas-server.exe` e os scripts
`install-control.ps1`, `backup-control.ps1`, `atualizar-control.ps1`.

## 3. Instalar

```powershell
cd C:\Temp\mayas-pacote
Set-ExecutionPolicy -Scope Process Bypass       # só nesta janela
.\install-control.ps1 -SomenteVerificar          # confere porta e PostgreSQL; não altera nada
.\install-control.ps1
```

O script, nesta ordem:

1. escolhe o PostgreSQL 16 (`-PostgresVersao 16`, padrão) e avisa se ele estiver na 5432;
2. recusa continuar se a 8110 estiver ocupada por outro programa;
3. pede a senha do `postgres` do PG 16 e cria o usuário `mayas`, o papel `mayas_app` e o banco `mayas` (não mexe nos outros bancos);
4. copia os arquivos para `C:\NEX7_Control` e grava o `mayas.env` (legível só por administradores);
5. registra e inicia a tarefa **NEX7 Control** e testa `http://127.0.0.1:8110/api/health`.

### Variáveis do `C:\NEX7_Control\mayas.env`

| Variável | Valor | Observação |
| --- | --- | --- |
| `DATABASE_URL` | `postgres://mayas:<senha>@localhost:5433/mayas` | gravada pelo script, senha com URL-encoding |
| `BIND_ADDR` | `127.0.0.1:8110` | |
| `COOKIE_SECURE` | `true` | cookies só por HTTPS. Em produção, `DATA_KEY` passa a ser obrigatória |
| `DATA_KEY` | 64 caracteres hexadecimais | gerada na instalação. **Copie a linha para fora do servidor**: sem ela as anamneses e termos já gravados não abrem |
| `PUBLIC_DOMAIN` | `control.mayashub.com.br` | usado nos links enviados às clientes e no redirecionamento de `<salão>.<domínio>` |
| `STORAGE_DIR` | `C:\NEX7_Control\data\arquivos` | fotos e documentos |
| `LOG_DIR` | `logs` | `C:\NEX7_Control\logs\mayas.log.AAAA-MM-DD` |
| `RUN_MIGRATIONS` | `true` | migrações rodam sozinhas ao iniciar |

Integrações opcionais (WhatsApp, cobrança, Pix...) estão comentadas em
`mayas.env.example`; ligue só quando for usar.

Observação: `PUBLIC_DOMAIN=control.mayashub.com.br` faz o redirecionamento por
subdomínio (`slug.control.mayashub.com.br`) depender de um DNS curinga
`*.control.mayashub.com.br`, que **não** está previsto aqui. As páginas
públicas continuam funcionando em `https://control.mayashub.com.br/s/<slug>`.

## 4. Teste local (ainda sem internet)

```powershell
Invoke-RestMethod http://127.0.0.1:8110/api/health          # status ok
Start-Process http://127.0.0.1:8110                          # no próprio servidor
Get-Content C:\NEX7_Control\logs\mayas.log.* -Tail 30
```

Neste ponto o Mayas funciona só dentro do servidor. Cookies `Secure` não
mantêm login em `http://`; para testar o login de ponta a ponta use o passo 6.

## 5. Caddy **[A APROVAR]**

O `C:\NEX7\caddy\Caddyfile` é **reescrito inteiro** pelos scripts do Hub
(`instalar-https-windows.ps1`). Por isso este pacote não o edita. Duas opções:

**Opção A (a mais simples): colar um bloco no Caddyfile.** Confira antes como
os blocos existentes são escritos (provavelmente `http://...:8091`, já que o
TLS é do túnel) e siga o mesmo estilo:

```caddyfile
http://control.mayashub.com.br:8091 {
	encode zstd gzip
	reverse_proxy 127.0.0.1:8110 {
		header_up X-Forwarded-For {http.request.header.CF-Connecting-IP}
	}
}
```

**Opção B: arquivo separado**, em `C:\NEX7_Control\Caddyfile.control` com o
mesmo bloco, e **uma** linha no Caddyfile principal: `import C:/NEX7_Control/Caddyfile.control`.

Em ambos os casos, validar antes de recarregar (use o `caddy.exe` que o Hub já
usa; não instale outro):

```powershell
caddy validate --config C:\NEX7\caddy\Caddyfile
caddy reload   --config C:\NEX7\caddy\Caddyfile     # ou reiniciar a tarefa "NEX7 HTTPS (Caddy)"
```

Faça uma cópia do Caddyfile antes (`Copy-Item ... Caddyfile.bak-AAAAMMDD`).

**Risco:** se o Hub rodar `instalar-https-windows.ps1` de novo, ele reescreve o
Caddyfile e o bloco (opção A) ou o `import` (opção B) some. O Control sai do ar
(o catch-all do túnel cairia em outro bloco) até o trecho ser recolocado.
Guarde o trecho junto do roteiro de atualização do Hub, ou peça que o gerador
do Hub inclua o `import`. Os dados do Mayas não são afetados.

## 6. DNS e túnel Cloudflare **[A APROVAR]**

Nada disto foi feito nem é feito pelos scripts.

1. **Rota do túnel.** O catch-all (`http://localhost:8091`) já entrega qualquer
   Host ao Caddy, então **não precisa de regra nova** se o túnel usa o
   `C:\NEX7\cloudflared\config.yml` com o catch-all. Se as rotas estiverem no
   painel Cloudflare Zero Trust (túnel "gerenciado remotamente"), o arquivo é
   ignorado: confirme lá. Em ambos os casos, nada de `service install`.
2. **DNS.** Criar um CNAME `control` na zona `mayashub.com.br` apontando para
   `<ID-DO-TÚNEL>.cfargotunnel.com`, com proxy ligado (laranja). Pode ser pelo
   painel ou por `cloudflared tunnel route dns <túnel> control.mayashub.com.br`.
3. Testar de fora: `https://control.mayashub.com.br/api/health`.

## 7. Primeiro acesso

O backoffice da equipe Mayas é criado pela linha de comando:

```powershell
cd C:\NEX7_Control
.\mayas-server.exe staff add voce@exemplo.com.br "Seu Nome" admin   # pede a senha
```

Depois, crie o primeiro salão pela tela de cadastro do próprio sistema.

## 8. Backup

```powershell
cd C:\NEX7_Control
.\backup-control.ps1              # backup agora: mayas.dump + arquivos.zip + mayas.env
.\backup-control.ps1 -Agendar     # tarefa diária 03:30 (guarda 14 dias)
```

Cada backup vai para `C:\NEX7_Control\backups\AAAAMMDD-HHMMSS`. **Copie para
fora do servidor** (o `mayas.env` contém a `DATA_KEY`). Restaurar o banco:

```powershell
& "C:\Program Files\PostgreSQL\16\bin\pg_restore.exe" -h localhost -p 5433 -U mayas -d mayas --clean --if-exists C:\NEX7_Control\backups\<pasta>\mayas.dump
```

(Pare a tarefa **NEX7 Control** antes e inicie depois.)

## 9. Atualização e rollback

```powershell
# pacote novo extraído em C:\Temp\mayas-pacote2
cd C:\NEX7_Control
.\atualizar-control.ps1 -NovoExe C:\Temp\mayas-pacote2\mayas-server.exe
```

Faz backup, para só o processo do Control, guarda o executável antigo como
`mayas-server.exe.anterior`, troca e testa o `/api/health`. Migrações rodam
sozinhas na subida.

**Rollback:** `.\atualizar-control.ps1 -Rollback` volta o executável anterior.
Se a versão nova já aplicou migrações, o executável antigo pode não funcionar
com o banco novo: nesse caso restaure também o dump feito antes da atualização
(passo 8). Rollback total de banco perde o que foi gravado depois do backup.

## 10. Remover

```powershell
Stop-ScheduledTask "NEX7 Control"; Unregister-ScheduledTask "NEX7 Control" -Confirm:$false
Unregister-ScheduledTask "NEX7 Control Backup" -Confirm:$false
# Remover pasta e banco só depois de copiar os backups:
# Remove-Item C:\NEX7_Control -Recurse ; DROP DATABASE mayas; DROP ROLE mayas, mayas_app;
```

## Ver também

`LEIA-ME.md` descreve a instalação genérica (serviço do Windows na 8080, PG 18
por padrão). **Não use** `install.ps1` neste servidor: ele cria serviço e regra
de firewall e escolhe o PostgreSQL 18.
