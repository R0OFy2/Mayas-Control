//! Formatos de serialização de datas para a API (JSON).
//!
//! `timestamptz` sai em RFC 3339 (`time::serde::rfc3339`); datas sem hora
//! (aniversário, vencimento) saem como `AAAA-MM-DD`.

time::serde::format_description!(pub date, Date, "[year]-[month]-[day]");

/// `Option<Date>` como `AAAA-MM-DD` ou `null`. Feito à mão porque o módulo
/// gerado pelo `time` não aceita `null` dentro de `#[serde(flatten)]`.
pub mod date_opt {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;

    pub fn serialize<S: Serializer>(d: &Option<Date>, s: S) -> Result<S::Ok, S::Error> {
        super::date::option::serialize(d, s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Date>, D::Error> {
        let raw: Option<String> = Option::deserialize(d)?;
        match raw.as_deref().map(str::trim) {
            None | Some("") => Ok(None),
            Some(s) => Date::parse(s, super::DATE).map(Some).map_err(|_| {
                serde::de::Error::custom(format!("data inválida: {s} (use AAAA-MM-DD)"))
            }),
        }
    }
}

const DATE: &[time::format_description::BorrowedFormatItem<'static>] =
    time::macros::format_description!("[year]-[month]-[day]");

/// Data no formato brasileiro (dd/mm/aaaa), para mensagens e auditoria.
#[must_use]
pub fn br_date(d: time::Date) -> String {
    format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
}

#[cfg(test)]
mod tests {
    #[derive(serde::Deserialize)]
    struct Inner {
        #[serde(default, with = "super::date_opt")]
        d: Option<time::Date>,
    }
    #[derive(serde::Deserialize)]
    struct Outer {
        #[serde(flatten)]
        i: Inner,
    }

    #[test]
    fn data_opcional_aceita_null_com_flatten() {
        let o: Outer = serde_json::from_str(r#"{"d":null}"#).unwrap();
        assert!(o.i.d.is_none());
        let o: Outer = serde_json::from_str(r#"{"d":"2026-12-09"}"#).unwrap();
        assert_eq!(o.i.d.unwrap().day(), 9);
        let o: Outer = serde_json::from_str(r#"{"d":""}"#).unwrap();
        assert!(o.i.d.is_none());
        assert!(serde_json::from_str::<Outer>(r#"{"d":"09/12/2026"}"#).is_err());
    }
}
