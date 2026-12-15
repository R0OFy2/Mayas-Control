//! Clientes: busca, duplicados (CL-06), carteira de crédito/cashback/débito
//! e métricas do painel do cliente (CL-02).

use serde::{Deserialize, Serialize};

use crate::br;

/// Texto normalizado para busca: minúsculas, sem acento, espaços simples.
#[must_use]
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        let base = fold_accent(c).to_ascii_lowercase();
        if base.is_alphanumeric() {
            out.push(base);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim_end().to_owned()
}

fn fold_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        other => other,
    }
}

/// Texto indexado do cliente: nome, apelido, e-mail, documento e telefones
/// (inteiros e os 4 últimos dígitos, para achar pelo "final").
#[must_use]
pub fn search_text(
    name: &str,
    nickname: Option<&str>,
    email: Option<&str>,
    document: Option<&str>,
    phones: &[&str],
) -> String {
    let mut parts = vec![normalize(name)];
    if let Some(n) = nickname {
        parts.push(normalize(n));
    }
    if let Some(e) = email {
        parts.push(e.to_lowercase());
    }
    if let Some(d) = document {
        parts.push(br::only_digits(d));
    }
    for p in phones {
        let d = br::only_digits(p);
        if !d.is_empty() {
            parts.push(br::phone_tail(&d, 4));
            parts.push(d);
        }
    }
    parts.retain(|s| !s.is_empty());
    parts.join(" ")
}

/// Semelhança entre nomes (0 a 1) por tokens: quantos tokens do menor
/// aparecem no maior, com peso para o primeiro nome.
#[must_use]
pub fn name_similarity(a: &str, b: &str) -> f64 {
    let ta: Vec<String> = normalize(a)
        .split(' ')
        .filter(|t| t.len() > 1)
        .map(str::to_owned)
        .collect();
    let tb: Vec<String> = normalize(b)
        .split(' ')
        .filter(|t| t.len() > 1)
        .map(str::to_owned)
        .collect();
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let (small, big) = if ta.len() <= tb.len() {
        (&ta, &tb)
    } else {
        (&tb, &ta)
    };
    let common = small.iter().filter(|t| big.contains(t)).count();
    let mut score = common as f64 / small.len() as f64;
    if ta[0] != tb[0] {
        score *= 0.6;
    }
    score
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateReason {
    SamePhone,
    SameDocument,
    SameEmail,
    SimilarName,
}

/// Dados mínimos para comparar dois cadastros.
#[derive(Debug, Clone)]
pub struct DupKey<'a> {
    pub name: &'a str,
    pub phone: Option<&'a str>,
    pub email: Option<&'a str>,
    pub document: Option<&'a str>,
}

/// Por que dois cadastros parecem a mesma pessoa (CL-06), em ordem de força.
/// Telefone igual com nome muito diferente não é duplicado (família que
/// divide celular); vira só "nome parecido" se os nomes se parecerem.
#[must_use]
pub fn duplicate_reasons(a: &DupKey<'_>, b: &DupKey<'_>) -> Vec<DuplicateReason> {
    let mut r = Vec::new();
    let sim = name_similarity(a.name, b.name);
    let eq = |x: Option<&str>, y: Option<&str>, f: &dyn Fn(&str) -> String| match (x, y) {
        (Some(x), Some(y)) => {
            let (x, y) = (f(x), f(y));
            !x.is_empty() && x == y
        }
        _ => false,
    };
    if eq(a.document, b.document, &br::only_digits) {
        r.push(DuplicateReason::SameDocument);
    }
    let phone_key = |p: &str| br::normalize_phone(p).unwrap_or_else(|| br::only_digits(p));
    if eq(a.phone, b.phone, &phone_key) && sim >= 0.5 {
        r.push(DuplicateReason::SamePhone);
    }
    if eq(a.email, b.email, &str::to_lowercase) && sim >= 0.3 {
        r.push(DuplicateReason::SameEmail);
    }
    let full = |n: &str| normalize(n).split(' ').filter(|t| t.len() > 1).count() >= 2;
    if r.is_empty() && full(a.name) && normalize(a.name) == normalize(b.name) {
        r.push(DuplicateReason::SimilarName);
    }
    r
}

/// Carteiras do cliente. Saldos são sempre derivados de movimentos (7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wallet {
    /// Crédito: sinal pago, troco deixado, devolução.
    Credit,
    /// Cashback: com validade.
    Cashback,
    /// Débito: valor que o cliente ficou devendo (fiado).
    Debt,
}

impl Wallet {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Credit => "credit",
            Self::Cashback => "cashback",
            Self::Debt => "debt",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [Self::Credit, Self::Cashback, Self::Debt]
            .into_iter()
            .find(|w| w.as_str() == s)
    }
}

/// Um movimento de carteira. `amount` positivo entra, negativo sai.
/// `expires_on` (dias desde 1970) só faz sentido para entradas de cashback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerEntry {
    pub amount_cents: i64,
    pub expires_on_day: Option<i64>,
    pub day: i64,
}

/// Saldo disponível em `today`. Saídas consomem primeiro as entradas que
/// vencem antes (FIFO por validade); entradas vencidas não contam.
#[must_use]
pub fn wallet_balance(entries: &[LedgerEntry], today: i64) -> i64 {
    let mut credits: Vec<(i64, i64, i64)> = entries
        .iter()
        .filter(|e| e.amount_cents > 0)
        .map(|e| (e.expires_on_day.unwrap_or(i64::MAX), e.day, e.amount_cents))
        .collect();
    credits.sort();
    let mut debits: Vec<&LedgerEntry> = entries.iter().filter(|e| e.amount_cents < 0).collect();
    debits.sort_by_key(|e| e.day);
    for d in debits {
        let mut need = -d.amount_cents;
        for c in credits.iter_mut() {
            // Só consome entradas que existiam e não tinham vencido no dia da saída.
            if need == 0 {
                break;
            }
            if c.2 == 0 || c.1 > d.day || c.0 < d.day {
                continue;
            }
            let take = need.min(c.2);
            c.2 -= take;
            need -= take;
        }
    }
    credits
        .iter()
        .filter(|c| c.0 >= today && c.1 <= today)
        .map(|c| c.2)
        .sum()
}

/// Métricas do painel do cliente (CL-02).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClientMetrics {
    pub days_since_last_visit: Option<i64>,
    pub visits: i64,
    pub revenue_cents: i64,
    pub average_ticket_cents: i64,
    /// Pontos-base (10000 = 100%).
    pub cancellation_rate_bp: i64,
    pub return_rate_bp: i64,
}

/// Calcula as métricas a partir dos fatos brutos.
/// - `visit_days`: dias (desde 1970) com atendimento faturado, ordenados ou não.
/// - `appointments` / `cancelled`: agendamentos totais e cancelados/faltas.
/// - `return_window_days`: até quantos dias depois a volta conta como retorno.
#[must_use]
pub fn client_metrics(
    visit_days: &[i64],
    revenue_cents: i64,
    orders: i64,
    appointments: i64,
    cancelled: i64,
    today: i64,
    return_window_days: i64,
) -> ClientMetrics {
    let mut days = visit_days.to_vec();
    days.sort_unstable();
    days.dedup();
    let returns = days
        .windows(2)
        .filter(|w| w[1] - w[0] <= return_window_days)
        .count() as i64;
    let rate = |n: i64, d: i64| if d > 0 { n * 10_000 / d } else { 0 };
    ClientMetrics {
        days_since_last_visit: days.last().map(|d| today - d),
        visits: days.len() as i64,
        revenue_cents,
        average_ticket_cents: if orders > 0 {
            revenue_cents / orders
        } else {
            0
        },
        cancellation_rate_bp: rate(cancelled, appointments),
        return_rate_bp: rate(returns, (days.len() as i64 - 1).max(0)),
    }
}

/// Finalidades de consentimento LGPD (CL-07, seção 8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentPurpose {
    Marketing,
    Image,
    HealthData,
    Whatsapp,
}

impl ConsentPurpose {
    pub const ALL: [Self; 4] = [
        Self::Marketing,
        Self::Image,
        Self::HealthData,
        Self::Whatsapp,
    ];
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Marketing => "marketing",
            Self::Image => "image",
            Self::HealthData => "health_data",
            Self::Whatsapp => "whatsapp",
        }
    }
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Marketing => "Receber promoções e campanhas",
            Self::Image => "Uso de imagem (fotos antes e depois)",
            Self::HealthData => "Dados de saúde da anamnese",
            Self::Whatsapp => "Lembretes e recibos por WhatsApp",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

// ---- Segmentação RFM (CL-08) ----

/// Notas de 1 a 5 por quintil. Valores iguais recebem a mesma nota.
/// `higher_is_better`: frequência e valor (true); recência em dias (false).
#[must_use]
pub fn quintile_scores(values: &[i64], higher_is_better: bool) -> Vec<u8> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let mut sorted: Vec<i64> = values.to_vec();
    sorted.sort_unstable();
    values
        .iter()
        .map(|v| {
            // Posição do primeiro valor igual: empates na mesma nota.
            let below = sorted.partition_point(|x| x < v);
            let rank = if higher_is_better {
                below
            } else {
                n - sorted.partition_point(|x| x <= v)
            };
            u8::try_from(1 + rank * 5 / n).unwrap_or(5).min(5)
        })
        .collect()
}

/// Segmentos RFM, do mais valioso ao que mais precisa de reconquista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Segment {
    Champions,
    Loyal,
    Promising,
    Attention,
    AtRisk,
    Hibernating,
}

impl Segment {
    pub const ALL: [Self; 6] = [
        Self::Champions,
        Self::Loyal,
        Self::Promising,
        Self::Attention,
        Self::AtRisk,
        Self::Hibernating,
    ];

    #[must_use]
    pub const fn classify(r: u8, f: u8, m: u8) -> Self {
        if r >= 4 && f >= 4 && m >= 4 {
            Self::Champions
        } else if r >= 3 && f >= 4 {
            Self::Loyal
        } else if r >= 4 {
            Self::Promising
        } else if r <= 2 && f >= 3 {
            Self::AtRisk
        } else if r <= 2 {
            Self::Hibernating
        } else {
            Self::Attention
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Champions => "champions",
            Self::Loyal => "loyal",
            Self::Promising => "promising",
            Self::Attention => "attention",
            Self::AtRisk => "at_risk",
            Self::Hibernating => "hibernating",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.as_str() == s)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Champions => "Campeãs",
            Self::Loyal => "Fiéis",
            Self::Promising => "Promissoras",
            Self::Attention => "Precisam de atenção",
            Self::AtRisk => "Em risco",
            Self::Hibernating => "Sumidas",
        }
    }

    /// O que fazer com o grupo (texto de ajuda na tela).
    #[must_use]
    pub const fn advice(self) -> &'static str {
        match self {
            Self::Champions => {
                "Vêm sempre, há pouco tempo e gastam bem. Agradeça, ofereça novidades primeiro e peça indicação."
            }
            Self::Loyal => {
                "Voltam com frequência. Bom público para pacotes e programa de cashback."
            }
            Self::Promising => {
                "Vieram há pouco, ainda poucas vezes. Garanta o retorno: lembrete de manutenção e um bom atendimento."
            }
            Self::Attention => {
                "Frequência e gasto medianos, sem vir há algum tempo. Um convite com horário sugerido costuma trazer de volta."
            }
            Self::AtRisk => {
                "Vinham bastante e sumiram. Vale contato pessoal antes que virem ex-clientes."
            }
            Self::Hibernating => {
                "Poucas visitas e faz tempo. Campanha de reconquista com condição especial."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RfmInput {
    pub recency_days: i64,
    pub frequency: i64,
    pub monetary_cents: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RfmScore {
    pub r: u8,
    pub f: u8,
    pub m: u8,
    pub segment: Segment,
}

/// Notas e segmento de cada cliente, comparando com as demais do salão.
#[must_use]
pub fn rfm(rows: &[RfmInput]) -> Vec<RfmScore> {
    let rec: Vec<i64> = rows.iter().map(|x| x.recency_days).collect();
    let fre: Vec<i64> = rows.iter().map(|x| x.frequency).collect();
    let mon: Vec<i64> = rows.iter().map(|x| x.monetary_cents).collect();
    let (r, f, m) = (
        quintile_scores(&rec, false),
        quintile_scores(&fre, true),
        quintile_scores(&mon, true),
    );
    (0..rows.len())
        .map(|i| RfmScore {
            r: r[i],
            f: f[i],
            m: m[i],
            segment: Segment::classify(r[i], f[i], m[i]),
        })
        .collect()
}

// ---- Termo de uso de imagem (CL-04) ----

/// Alcance da autorização de imagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageScope {
    /// Só no prontuário da cliente, para acompanhar o resultado.
    Internal,
    /// Também em redes sociais, site e materiais do salão.
    Social,
}

impl ImageScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Internal => "internal",
            Self::Social => "social",
        }
    }
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "internal" => Some(Self::Internal),
            "social" => Some(Self::Social),
            _ => None,
        }
    }
}

/// Texto do termo que a cliente lê e assina. Vai inteiro para o registro,
/// com o hash, para provar o que foi aceito.
#[must_use]
pub fn image_term_text(salon: &str, client: &str, scope: ImageScope) -> String {
    let uso = match scope {
        ImageScope::Internal => {
            "exclusivamente no meu histórico de atendimento, para acompanhar o resultado dos procedimentos, sem divulgação"
        }
        ImageScope::Social => {
            "no meu histórico de atendimento e também na divulgação do trabalho do salão (redes sociais, site e materiais impressos), sem fins de venda da imagem a terceiros"
        }
    };
    format!(
        "Eu, {client}, autorizo {salon} a fotografar o antes e o depois dos meus procedimentos e a usar essas imagens {uso}. \
         A autorização é gratuita e vale até eu pedir o cancelamento, o que posso fazer a qualquer momento pelo salão; \
         a partir daí nenhuma foto nova é tirada e as já publicadas deixam de ser usadas em novas divulgações. \
         Meus dados seguem a Lei Geral de Proteção de Dados (Lei 13.709/2018)."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_acento_e_espaco() {
        assert_eq!(
            normalize("  Mariána   ALBUQUERQUE-Sá "),
            "mariana albuquerque sa"
        );
    }

    #[test]
    fn texto_de_busca_tem_final_do_telefone() {
        let t = search_text("Ana Lúcia", Some("Aninha"), None, None, &["+5511987654321"]);
        assert!(t.contains("ana lucia"));
        assert!(t.contains("aninha"));
        assert!(t.contains(" 4321 "));
    }

    #[test]
    fn semelhanca_de_nomes() {
        assert!(name_similarity("Mariana Albuquerque", "mariana albuquerque") > 0.99);
        assert!(name_similarity("Mariana Albuquerque", "Mariana A. Silva") >= 0.5);
        assert!(name_similarity("João Silva", "Maria Silva") < 0.5);
    }

    #[test]
    fn duplicado_por_telefone_exige_nome_parecido() {
        let a = DupKey {
            name: "Mariana Albuquerque",
            phone: Some("+5511987654321"),
            email: None,
            document: None,
        };
        let b = DupKey {
            name: "Mariana A.",
            phone: Some("(11) 98765-4321"),
            email: None,
            document: None,
        };
        assert_eq!(duplicate_reasons(&a, &b), vec![DuplicateReason::SamePhone]);
        let mae = DupKey {
            name: "Rosa Albuquerque",
            ..b.clone()
        };
        assert!(
            duplicate_reasons(&a, &mae).is_empty(),
            "família dividindo celular"
        );
        let cpf_a = DupKey {
            document: Some("529.982.247-25"),
            ..a.clone()
        };
        let cpf_b = DupKey {
            name: "M. Albuquerque",
            phone: None,
            email: None,
            document: Some("52998224725"),
        };
        assert_eq!(
            duplicate_reasons(&cpf_a, &cpf_b),
            vec![DuplicateReason::SameDocument]
        );
    }

    #[test]
    fn saldo_de_cashback_respeita_validade_e_fifo() {
        // dia 0: +10 vence dia 30; dia 5: +20 vence dia 100; dia 10: -15.
        let e = [
            LedgerEntry {
                amount_cents: 1000,
                expires_on_day: Some(30),
                day: 0,
            },
            LedgerEntry {
                amount_cents: 2000,
                expires_on_day: Some(100),
                day: 5,
            },
            LedgerEntry {
                amount_cents: -1500,
                expires_on_day: None,
                day: 10,
            },
        ];
        // A saída consome os 10 que vencem antes e 5 dos 20.
        assert_eq!(wallet_balance(&e, 20), 1500);
        assert_eq!(wallet_balance(&e, 40), 1500);
        assert_eq!(wallet_balance(&e, 101), 0);
        // Sem a saída, no dia 40 os 10 já venceram.
        assert_eq!(wallet_balance(&e[..2], 40), 2000);
    }

    #[test]
    fn credito_sem_validade_nao_vence() {
        let e = [
            LedgerEntry {
                amount_cents: 5000,
                expires_on_day: None,
                day: 0,
            },
            LedgerEntry {
                amount_cents: -2000,
                expires_on_day: None,
                day: 3,
            },
        ];
        assert_eq!(wallet_balance(&e, 10_000), 3000);
    }

    #[test]
    fn metricas_do_cliente() {
        let m = client_metrics(&[100, 130, 300, 300], 45_000, 3, 5, 1, 318, 60);
        assert_eq!(m.days_since_last_visit, Some(18));
        assert_eq!(m.visits, 3);
        assert_eq!(m.average_ticket_cents, 15_000);
        assert_eq!(m.cancellation_rate_bp, 2_000);
        // intervalos 30 (retorno) e 170 (não): 1 de 2.
        assert_eq!(m.return_rate_bp, 5_000);
        assert_eq!(
            client_metrics(&[], 0, 0, 0, 0, 1, 60),
            ClientMetrics::default()
        );
    }

    #[test]
    fn rfm_por_quintis() {
        assert_eq!(
            quintile_scores(&[10, 20, 30, 40, 50], true),
            vec![1, 2, 3, 4, 5]
        );
        assert_eq!(
            quintile_scores(&[10, 20, 30, 40, 50], false),
            vec![5, 4, 3, 2, 1]
        );
        assert_eq!(
            quintile_scores(&[7, 7, 7], true),
            vec![1, 1, 1],
            "empate fica junto"
        );
        assert_eq!(quintile_scores(&[7, 7, 7], false), vec![1, 1, 1]);
        assert!(quintile_scores(&[], true).is_empty());
        let s = quintile_scores(&(1..=100).collect::<Vec<_>>(), true);
        assert_eq!((s[0], s[19], s[20], s[99]), (1, 1, 2, 5));

        use Segment as S;
        assert_eq!(S::classify(5, 5, 5), S::Champions);
        assert_eq!(S::classify(3, 4, 2), S::Loyal);
        assert_eq!(S::classify(5, 1, 1), S::Promising);
        assert_eq!(S::classify(1, 4, 5), S::AtRisk);
        assert_eq!(S::classify(1, 1, 1), S::Hibernating);
        assert_eq!(S::classify(3, 2, 3), S::Attention);
        for x in S::ALL {
            assert_eq!(S::parse(x.as_str()), Some(x));
        }

        let rows = [
            RfmInput {
                recency_days: 5,
                frequency: 12,
                monetary_cents: 300_000,
            },
            RfmInput {
                recency_days: 300,
                frequency: 10,
                monetary_cents: 200_000,
            },
            RfmInput {
                recency_days: 10,
                frequency: 1,
                monetary_cents: 8_000,
            },
            RfmInput {
                recency_days: 330,
                frequency: 1,
                monetary_cents: 5_000,
            },
            RfmInput {
                recency_days: 90,
                frequency: 3,
                monetary_cents: 40_000,
            },
        ];
        let out: Vec<Segment> = rfm(&rows).into_iter().map(|x| x.segment).collect();
        assert_eq!(
            out,
            vec![
                S::Champions,
                S::AtRisk,
                S::Promising,
                S::Hibernating,
                S::Attention
            ]
        );
    }

    #[test]
    fn termo_de_imagem() {
        let t = image_term_text("Studio Lírio", "Ana Souza", ImageScope::Internal);
        assert!(
            t.contains("Ana Souza") && t.contains("Studio Lírio") && t.contains("sem divulgação")
        );
        let s = image_term_text("Studio Lírio", "Ana Souza", ImageScope::Social);
        assert!(s.contains("redes sociais"));
        assert_ne!(t, s);
        assert_eq!(ImageScope::parse("social"), Some(ImageScope::Social));
        assert_eq!(ImageScope::parse("x"), None);
    }
}
