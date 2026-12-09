//! Formatos de serialização de datas para a API (JSON).
//!
//! `timestamptz` sai em RFC 3339 (`time::serde::rfc3339`); datas sem hora
//! (aniversário, vencimento) saem como `AAAA-MM-DD`.

time::serde::format_description!(pub date, Date, "[year]-[month]-[day]");
