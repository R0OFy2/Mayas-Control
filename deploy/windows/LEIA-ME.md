# Mayas Control no Windows Server

Instalação nativa, sem Docker: um `mayas-server.exe` rodando como serviço do
Windows e usando o PostgreSQL já instalado no servidor.

## Requisitos

- Windows Server 2016 ou mais novo (x64).
- PostgreSQL **13 ou mais novo**. No Windows Server 2016 o instalador oficial
  (EDB) é testado até a versão **15**, que tem suporte até novembro de 2027.
  As versões 13 e 14 já saíram de suporte (nov/2025 e nov/2026), então vale
  atualizar para a 15 se o servidor estiver numa delas.
  Para ver a versão: `psql -U postgres -c "select version();"`.

## Pacote

O CI gera o artefato `mayas-control-windows-x64` (aba Actions do GitHub) com:

| Arquivo | Para quê |
| --- | --- |
| `mayas-server.exe` | Servidor com a interface web embutida. Não precisa de Visual C++ Redistributable. |
| `setup-database.sql` | Cria o usuário `mayas`, o papel `mayas_app` e o banco `mayas`. |
| `mayas.env.example` | Modelo da configuração. |
| `install.ps1` | Copia os arquivos, registra o serviço e libera a porta no firewall. |

## Passo a passo

1. **Preparar o banco** (uma vez), num prompt com o `psql` no PATH
   (normalmente `C:\Program Files\PostgreSQL\15\bin`):

   ```powershell
   psql -U postgres -v senha="uma-senha-forte" -f setup-database.sql
   ```

   A aplicação usa o usuário `mayas`, que **não** é superusuário. Isso é o que
   faz o isolamento entre salões (RLS) valer mesmo se houver um bug no código.
   Nunca aponte o Mayas para o usuário `postgres`.

2. **Instalar o serviço**, no PowerShell como administrador, dentro da pasta
   extraída:

   ```powershell
   .\install.ps1                       # instala em C:\MayasControl, porta 8080
   ```

   O script detecta o serviço do PostgreSQL (`postgresql-x64-15`, por exemplo)
   e faz o Mayas iniciar depois dele.

3. **Configurar** `C:\MayasControl\mayas.env`:

   ```ini
   DATABASE_URL=postgres://mayas:uma-senha-forte@localhost:5432/mayas
   ```

   O `install.ps1` também grava uma `DATA_KEY` nova (chave que cifra as
   anamneses e os termos). **Guarde uma cópia dessa linha fora do servidor**:
   sem ela, as fichas já preenchidas não podem ser lidas. O servidor não
   sobe em produção sem `DATA_KEY`.

4. **Iniciar e testar**:

   ```powershell
   C:\MayasControl\mayas-server.exe service start
   Invoke-RestMethod http://localhost:8080/api/health
   ```

   As migrações rodam sozinhas na partida. Os logs ficam em
   `C:\MayasControl\logs\mayas.log.AAAA-MM-DD`.

## Operação

| Ação | Comando |
| --- | --- |
| Parar / iniciar | `mayas-server.exe service stop` / `service start` (ou `services.msc`) |
| Atualizar versão | Rodar o `install.ps1` do pacote novo (mantém o `mayas.env`) |
| Remover | `mayas-server.exe service uninstall` |
| Rodar no console (diagnóstico) | `mayas-server.exe` dentro de `C:\MayasControl` |

Se o serviço cair, o Windows reinicia em 5 s, 30 s e 2 min.

## HTTPS

O binário fala HTTP. Para expor na internet, coloque na frente um proxy com
certificado (IIS com URL Rewrite + ARR, ou Caddy/nginx para Windows) e use
`BIND_ADDR=127.0.0.1:8080` para que só o proxy alcance o serviço.
