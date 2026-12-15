# App Recepção (Tauri 2)

Abre o Mayas Control numa janela própria e liga o **agente local** em
`127.0.0.1:17777`, que fala com:

- **Impressora térmica** ESC/POS (Epson, Elgin, Bematech, Daruma, Tanca e compatíveis), em rede (porta 9100) ou pelo caminho do dispositivo (`/dev/usb/lp0`, `COM3`, `\\PC\Termica`). Papel de 58 ou 80 mm.
- **Gaveta** ligada à impressora (pulso no pino 2). Abrir sem venda pede motivo e fica na auditoria.
- **Maquininha**: o contrato está em `crates/mayas-devices/src/terminal.rs`. Hoje há a maquininha simulada; a adquirente real (Stone, Cielo, PagBank, Rede, TEF) é decisão em aberto.

O agente também existe sozinho (`cargo run -p mayas-devices --bin mayas-agente`) para quem usa o sistema no navegador.
Só aceita chamadas do domínio do Mayas (e subdomínios) e de `localhost`.

## Compilar

```sh
# Linux: libwebkit2gtk-4.1-dev, librsvg2-dev
cd apps/recepcao/src-tauri
cargo build --release          # binário
cargo install tauri-cli --version "^2" && cargo tauri build   # instaladores (NSIS/MSI, DMG, AppImage/deb)
```

Configuração: `config.json` (impressora, gaveta, maquininha; editada pela tela
Ajustes > App Recepção) e `app.json` (`{"app_url": "..."}`) na pasta de
configuração do app. `MAYAS_APP_URL` e `MAYAS_DOMAIN` sobrescrevem.
