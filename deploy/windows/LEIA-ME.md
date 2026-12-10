# Mayas Control no Windows Server

Instalação nativa, sem Docker: um `mayas-server.exe` rodando como serviço do
Windows e usando um PostgreSQL já instalado no servidor.

## Requisitos

- Windows Server 2016 ou mais novo (x64).
- PostgreSQL 13 ou mais novo, instalado como serviço. O CI testa nas versões
  **16 e 18**, as duas instaladas no servidor de produção.

### Qual instância usar

O servidor tem duas instâncias (`postgresql-x64-16` e `postgresql-x64-18`),
cada uma na sua porta. O `install.ps1` usa a **mais nova (18)** por padrão,
que tem suporte até novembro de 2030. Para usar a 16:
`.\install.ps1 -PostgresVersao 16`.

Para ver as instâncias, portas e onde está o `psql.exe` de cada uma (ele não
precisa estar no PATH):

```powershell
. .\postgres.ps1
Get-PostgresInstances | Format-Table
```

O Mayas cria um banco e um usuário próprios (`mayas`) e não mexe nos bancos
de outros sistemas que já usam a mesma instância.

## Pacote

O CI gera o artefato `mayas-control-windows-x64` (aba Actions do GitHub):

| Arquivo | Para quê |
| --- | --- |
| `mayas-server.exe` | Servidor com a interface web embutida. Não precisa de Visual C++ Redistributable. |
| `install.ps1` | Instala ou atualiza tudo: banco, configuração, serviço, firewall. |
| `postgres.ps1` | Acha as instâncias do PostgreSQL pelos serviços do Windows. |
| `setup-database.sql` | Cria o usuário `mayas`, o papel `mayas_app` e o banco `mayas` (o `install.ps1` roda sozinho). |
| `mayas.env.example` | Modelo da configuração. |

## Instalação

No PowerShell **como administrador**, dentro da pasta extraída do .zip:

```powershell
Set-ExecutionPolicy -Scope Process Bypass   # libera scripts só nesta janela
.\install.ps1
```

O script:

1. lista as instâncias do PostgreSQL e escolhe a 18 (ou a de `-PostgresVersao`);
2. pede a senha do usuário `postgres` dessa instância e uma senha nova para o
   usuário `mayas`, e cria o banco;
3. copia os arquivos para `C:\MayasControl` e grava o `mayas.env` com a porta
   certa (o arquivo fica legível só por administradores);
4. registra o serviço **MayasControl**, que inicia depois do PostgreSQL;
5. libera a porta 8080 no firewall, inicia e testa `http://localhost:8080`.

Opções: `-Destino D:\Mayas`, `-Porta 8081`, `-PostgresVersao 16`.

A aplicação usa o usuário `mayas`, que **não** é superusuário. É isso que faz
o isolamento entre salões (RLS) valer mesmo se houver bug no código. Nunca
aponte o Mayas para o usuário `postgres`.

Na primeira instalação o `install.ps1` também grava uma `DATA_KEY` nova no
`mayas.env` (chave que cifra as anamneses e os termos). **Guarde uma cópia
dessa linha fora do servidor**: sem ela, as fichas já preenchidas não podem
ser lidas, e o servidor não sobe em produção sem `DATA_KEY`.

## Operação

| Ação | Como |
| --- | --- |
| Parar / iniciar | `C:\MayasControl\mayas-server.exe service stop` / `service start` (ou `services.msc`) |
| Atualizar versão | Rodar o `install.ps1` do pacote novo. Ele mantém o `mayas.env` e não mexe no banco. |
| Remover | `C:\MayasControl\mayas-server.exe service uninstall` |
| Diagnóstico no console | `cd C:\MayasControl; .\mayas-server.exe` |
| Logs | `C:\MayasControl\logs\mayas.log.AAAA-MM-DD` |

As migrações do banco rodam sozinhas quando o serviço inicia. Se o serviço
cair, o Windows reinicia em 5 s, 30 s e 2 min.

## HTTPS

O binário fala HTTP. Para expor na internet, coloque na frente um proxy com
certificado (IIS com URL Rewrite + ARR, ou Caddy/nginx para Windows) e use
`BIND_ADDR=127.0.0.1:8080` no `mayas.env` para que só o proxy alcance o serviço.
