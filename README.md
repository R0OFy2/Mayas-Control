# Mayas Control

Sistema de gestão para salões de beleza, vendido como SaaS multiempresa.
Este repositório contém a fundação técnica descrita na seção 4 do escopo:
monolito modular em Rust sobre PostgreSQL, com uma SPA SvelteKit servida
pelo próprio binário.

## Estrutura

| Caminho | O que é |
| --- | --- |
| `crates/mayas-domain` | Entidades, regras e cálculos puros. Sem banco nem rede. IDs UUID v7 tipados, `Money` em centavos, `Version`. |
| `crates/mayas-db` | SQLx (consultas checadas em compilação), migrações versionadas, RLS por tenant via `TenantTx`. |
| `crates/mayas-api` | Rotas Axum 0.8, erros padronizados, OpenAPI (utoipa) em `/api/openapi.json`. |
| `crates/mayas-server` | Binário: lê configuração (ambiente ou `mayas.env`), aplica migrações, serve `/api` e a SPA embutida. No Windows, roda como serviço. |
| `deploy/windows/` | Instalação no Windows Server: preparo do banco, configuração e serviço. |
| `web/` | SvelteKit em modo SPA (Svelte 5 + TypeScript) com os tokens da seção 3.3 em `src/lib/styles/tokens.css`. |
| `scripts/check-bundle-size.mjs` | Orçamento de 150 KB (gzip) de JS inicial por rota. |
| `.sqlx/` | Metadados das consultas para compilar sem banco (`SQLX_OFFLINE=true`). |

As crates `mayas-realtime`, `mayas-jobs`, `mayas-integrations`, `mayas-sync` e
`mayas-docs` da seção 4.2 entram junto com os módulos que precisam delas.

## Produção: Windows Server

O servidor de produção é um Windows Server 2016 com PostgreSQL instalado
nativamente, sem Docker. O CI gera um pacote com `mayas-server.exe` (roda como
serviço do Windows) e os scripts de instalação. Passo a passo em
[`deploy/windows/LEIA-ME.md`](deploy/windows/LEIA-ME.md).

O código é testado no CI contra PostgreSQL 15 (o mais novo com instalador
oficial para o Windows Server 2016) e 17.

## Rodando localmente

Pré-requisitos: Rust estável, Node 22 e um PostgreSQL 13+ (o `docker-compose`
é só uma conveniência para desenvolvimento).

```sh
cp .env.example .env
docker compose up -d db                 # Postgres 17

cd web && npm install && npm run build  # gera web/build
cd ..
cargo run -p mayas-server               # http://localhost:8080
```

Para trabalhar no front com recarga automática, deixe o servidor rodando e
use `npm run dev` em `web/` (o Vite repassa `/api` para a porta 8080).

Para subir tudo em contêiner: `docker compose --profile app up --build`.

## Testes

```sh
docker compose up -d db
DATABASE_URL=postgres://mayas:mayas@localhost:5432/mayas cargo test --workspace
cd web && npm run check && npm run build && npm run size
```

`crates/mayas-db/tests/tenant_isolation.rs` cria um banco novo por teste e
tenta ler, alterar, mover e referenciar dados de outro salão. Todos esses
caminhos precisam falhar.

## Isolamento entre salões

Banco compartilhado com `tenant_id` em toda tabela de negócio e Row-Level
Security. Cada requisição usa uma `TenantTx`, que dentro da transação executa:

```sql
SET LOCAL ROLE mayas_app;                               -- papel sujeito a RLS
SELECT set_config('app.tenant_id', '<uuid>', true);     -- = SET LOCAL, parametrizado
```

As políticas comparam `tenant_id` com `mayas_current_tenant()`. Sem contexto
a função devolve `NULL` e nada é visível. As tabelas usam `FORCE ROW LEVEL
SECURITY`, então nem o dono delas escapa. Os repositórios recebem
`&mut TenantTx`, não uma conexão solta, para que o compilador impeça consultar
dados de salão fora desse contexto.

Em produção, a URL do banco deve usar um papel **sem** superusuário e sem
`BYPASSRLS` (o `deploy/windows/setup-database.sql` cria o usuário `mayas`
assim); o `SET LOCAL ROLE` é uma segunda camada, não a única.

## Convenções de dados (seção 7.1)

- `id uuid` gerado no cliente (UUID v7), sem `DEFAULT` no banco.
- Dinheiro em `bigint` de centavos + `currency char(3)`; nunca ponto flutuante.
- Datas em `timestamptz` (UTC); fuso do salão em `tenants.timezone`.
- `deleted_at` para exclusão lógica em cadastros.
- `version bigint` incrementada por gatilho a cada `UPDATE` (bloqueio otimista).
- Auditoria em `audit_events` (só inserção).

### Checklist para uma tabela nova

1. Colunas `tenant_id uuid NOT NULL REFERENCES tenants (id)`, `id uuid PRIMARY KEY`,
   `created_at`, `updated_at`, `version` (e `deleted_at` se for cadastro).
2. `UNIQUE (tenant_id, id)` se outras tabelas forem apontar para ela, e FKs
   compostas `(tenant_id, x_id)` nas que apontam.
3. `SELECT mayas_enable_tenant_rls('nome_da_tabela');` (RLS, FORCE, política e gatilho de versão).
4. Acrescentar a tabela ao teste `sql_cru_sem_filtro_tambem_fica_isolado`.
5. Regenerar `.sqlx`: `cargo sqlx prepare --workspace` com o banco migrado.

## CI

`.github/workflows/ci.yml` roda fmt, clippy, testes
(PostgreSQL 15 e 17), verificação dos metadados SQLx, build e pacote do
binário para Windows, `cargo audit` e `cargo deny`, checagem de
tipos e build do front, o orçamento de 150 KB de JS inicial e o limite de
40 MB da imagem.
