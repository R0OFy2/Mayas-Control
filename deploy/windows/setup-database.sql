-- Prepara o PostgreSQL existente para o Mayas Control.
-- Rode UMA vez, como superusuário, no servidor:
--
--   "C:\Program Files\PostgreSQL\18\bin\psql.exe" -p 5432 -U postgres -v senha="troque-esta-senha" -f setup-database.sql
--
-- Cria:
--   mayas      usuário de login da aplicação, dono do banco, SEM superusuário
--              e SEM BYPASSRLS (assim o RLS vale mesmo se houver bug no código)
--   mayas_app  papel sem login que a aplicação assume em cada transação
--   mayas      banco de dados em UTF-8
--
-- Requer PostgreSQL 13 ou mais novo. O install.ps1 roda este arquivo sozinho.

\set ON_ERROR_STOP on

SELECT current_setting('server_version_num')::int >= 130000 AS versao_ok \gset
\if :versao_ok
\else
    \echo 'PostgreSQL 13 ou mais novo é necessário.'
    \quit
\endif

SELECT NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'mayas_app') AS criar_app \gset
\if :criar_app
    CREATE ROLE mayas_app NOLOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE;
\endif

SELECT NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'mayas') AS criar_login \gset
\if :criar_login
    CREATE ROLE mayas LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE PASSWORD :'senha';
\else
    ALTER ROLE mayas LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD :'senha';
\endif

GRANT mayas_app TO mayas;

SELECT NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'mayas') AS criar_banco \gset
\if :criar_banco
    CREATE DATABASE mayas OWNER mayas ENCODING 'UTF8' TEMPLATE template0;
\endif

\connect mayas
ALTER SCHEMA public OWNER TO mayas;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
REVOKE ALL ON DATABASE mayas FROM PUBLIC;
GRANT CONNECT ON DATABASE mayas TO mayas;

\echo 'Pronto. Configure DATABASE_URL=postgres://mayas:<senha>@localhost:5432/mayas no mayas.env.'
