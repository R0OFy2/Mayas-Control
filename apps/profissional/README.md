# App Profissional (Tauri 2, Android e iOS)

Abre a **Minha agenda** do Mayas Control (`/minha-agenda`) numa janela própria
e entrega à página o aparelho que recebe avisos push (`window.__MAYAS_PUSH__`).
A tela cadastra o aparelho em `POST /api/me/push-devices`; o servidor põe cada
aviso (novo agendamento, cancelamento, cliente que chegou) na fila e a rotina
envia pelo provedor, hoje o **simulado** (`integrations/push.rs`). FCM e APNs
são decisão em aberto (seção 10.3).

O token vem de `push.json` na pasta de configuração do app
(`{"platform":"android|ios","token":"...","label":"..."}`, gravado pela camada
nativa do provedor) ou de `MAYAS_PUSH_TOKEN` e `MAYAS_PUSH_PLATFORM`.
`MAYAS_APP_URL` (ou `app.json`) muda o endereço; só aceita https ou localhost.

## Testar no computador

```sh
cd apps/profissional/src-tauri
cargo test                       # token, script e endereço
MAYAS_APP_URL=http://localhost:5173/minha-agenda MAYAS_PUSH_TOKEN=dev-token-0001 cargo run
```

## Celular (não gerado nesta máquina)

Precisa do SDK/NDK do Android ou do Xcode, que não existem no ambiente de
desenvolvimento do projeto, então os projetos nativos (`gen/android`,
`gen/apple`) e os instaladores ainda não foram gerados nem testados.

```sh
cargo install tauri-cli --version "^2"
cargo tauri android init && cargo tauri android build   # APK/AAB
cargo tauri ios init && cargo tauri ios build          # só no macOS
```

Antes de publicar nas lojas: escolher o provedor de push, gravar o token em
`push.json` pelo serviço nativo e configurar as contas de desenvolvedor.
