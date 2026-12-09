//! Pix "copia e cola" (BR Code no padrão EMV do Banco Central), usado no QR
//! da cobrança (FN-07). O provedor real devolve a URL do QR dinâmico; o
//! simulado monta o código com a chave do salão e o `txid`.

/// Onde o pagador encontra a cobrança.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locator<'a> {
    /// Chave Pix (e-mail, telefone, CPF/CNPJ ou aleatória).
    Key(&'a str),
    /// URL do QR dinâmico entregue pelo PSP, sem `https://`.
    Url(&'a str),
}

fn field(id: &str, value: &str) -> String {
    format!("{id}{:02}{value}", value.len())
}

/// Maiúsculas sem acento, só ASCII imprimível, cortado em `max`.
fn ascii(s: &str, max: usize) -> String {
    let folded: String = s
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'ç' | 'Ç' => 'C',
            'ñ' | 'Ñ' => 'N',
            c if c.is_ascii_graphic() || c == ' ' => c.to_ascii_uppercase(),
            _ => ' ',
        })
        .collect();
    folded.trim().chars().take(max).collect()
}

/// CRC16-CCITT (polinômio 0x1021, início 0xFFFF), exigido no campo 63.
#[must_use]
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for b in data {
        crc ^= u16::from(*b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Monta o BR Code. `txid` aceita só letras e números (até 25); vazio vira `***`.
#[must_use]
pub fn brcode(
    loc: Locator<'_>,
    amount_cents: i64,
    merchant: &str,
    city: &str,
    txid: &str,
) -> String {
    let account = match loc {
        Locator::Key(k) => field("00", "br.gov.bcb.pix") + &field("01", k.trim()),
        Locator::Url(u) => {
            field("00", "br.gov.bcb.pix") + &field("25", u.trim_start_matches("https://"))
        }
    };
    let tx: String = txid
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(25)
        .collect();
    let mut s = String::new();
    s += &field("00", "01");
    s += &field("01", "12");
    s += &field("26", &account);
    s += &field("52", "0000");
    s += &field("53", "986");
    if amount_cents > 0 {
        s += &field(
            "54",
            &format!("{}.{:02}", amount_cents / 100, amount_cents % 100),
        );
    }
    s += &field("58", "BR");
    s += &field("59", &ascii(merchant, 25));
    s += &field("60", &ascii(city, 15));
    s += &field("62", &field("05", if tx.is_empty() { "***" } else { &tx }));
    s += "6304";
    let crc = crc16(s.as_bytes());
    format!("{s}{crc:04X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_confere_com_o_vetor_padrao() {
        // Vetor de teste clássico do CRC-16/CCITT-FALSE.
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn brcode_tem_campos_e_crc_validos() {
        let c = brcode(
            Locator::Key("pix@salaoipe.com.br"),
            12_345,
            "Salão Ipê & Cia",
            "São Paulo",
            "MC-0001-xyz",
        );
        assert!(c.starts_with("000201010212"));
        assert!(c.contains("0014br.gov.bcb.pix0119pix@salaoipe.com.br"));
        assert!(c.contains("5406123.45"));
        assert!(c.contains("5915SALAO IPE & CIA"));
        assert!(c.contains("6009SAO PAULO"));
        assert!(c.contains("62130509MC0001xyz"));
        let (body, crc) = c.split_at(c.len() - 4);
        assert_eq!(format!("{:04X}", crc16(body.as_bytes())), crc);
        let u = brcode(Locator::Url("https://qr.psp.com/v2/abc"), 0, "X", "Y", "");
        assert!(u.contains("2517qr.psp.com/v2/abc"));
        assert!(u.contains("0503***"));
        assert!(
            u.contains("53039865802BR"),
            "sem valor, o campo 54 fica de fora"
        );
    }
}
