//! Sugestão de compra (ES-07) e consumo fora do padrão por profissional
//! (ES-08). Quantidades em milésimos da unidade de consumo (g, ml, un);
//! compras em embalagens.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Dias de histórico para o consumo médio.
    pub lookback_days: u32,
    /// Dias entre pedir e receber.
    pub lead_days: u32,
    /// Para quantos dias de consumo comprar.
    pub cover_days: u32,
    /// Quanto acima da média da equipe vira alerta (pontos-base; 3000 = 30%).
    pub tolerance_bp: u32,
    /// Serviços mínimos no período para comparar a profissional.
    pub min_services: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lookback_days: 60,
            lead_days: 7,
            cover_days: 30,
            tolerance_bp: 3000,
            min_services: 5,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), (&'static str, &'static str)> {
        if !(14..=365).contains(&self.lookback_days) {
            return Err(("lookback_days", "Use de 14 a 365 dias de histórico."));
        }
        if self.lead_days > 90 {
            return Err(("lead_days", "Prazo de entrega de até 90 dias."));
        }
        if !(7..=180).contains(&self.cover_days) {
            return Err(("cover_days", "Compre para 7 a 180 dias."));
        }
        if !(1000..=20000).contains(&self.tolerance_bp) {
            return Err(("tolerance_bp", "Tolerância de 10% a 200%."));
        }
        if self.min_services == 0 || self.min_services > 200 {
            return Err(("min_services", "Use de 1 a 200 serviços."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Zerado ou abaixo do mínimo.
    Critical,
    /// Acaba antes de uma compra feita hoje chegar (com folga de 7 dias).
    Soon,
    Ok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stock {
    pub balance_milli: i64,
    /// Saídas (venda, consumo, venda interna) no histórico.
    pub out_milli: i64,
    pub min_milli: i64,
    /// Já pedido (compras em rascunho), na unidade de consumo.
    pub incoming_milli: i64,
    /// Conteúdo de uma embalagem.
    pub content_milli: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Suggestion {
    pub daily_milli: i64,
    /// Dias até acabar no ritmo atual (`None` = sem consumo).
    pub days_left: Option<i64>,
    pub need_milli: i64,
    /// Embalagens a comprar, inteiras, em milésimos (2000 = 2 embalagens).
    pub packages_milli: i64,
    pub status: Status,
}

#[must_use]
pub fn suggest(s: &Stock, cfg: &Settings) -> Suggestion {
    let days = i64::from(cfg.lookback_days.max(1));
    let daily = (s.out_milli.max(0) + days - 1) / days;
    let days_left = (daily > 0).then(|| s.balance_milli.max(0) / daily);
    let horizon = i64::from(cfg.lead_days + cfg.cover_days);
    let target = (daily * horizon)
        .max(s.min_milli * 2)
        .max(s.min_milli + daily * i64::from(cfg.lead_days));
    let target = if daily == 0 && s.min_milli == 0 {
        0
    } else {
        target
    };
    let need = (target - s.balance_milli.max(0) - s.incoming_milli).max(0);
    let content = s.content_milli.max(1);
    let packages = (need + content - 1) / content * 1000;
    let status = if s.balance_milli <= 0 && (daily > 0 || s.min_milli > 0)
        || s.balance_milli < s.min_milli
    {
        Status::Critical
    } else if days_left.is_some_and(|d| d <= i64::from(cfg.lead_days) + 7) {
        Status::Soon
    } else {
        Status::Ok
    };
    Suggestion {
        daily_milli: daily,
        days_left,
        need_milli: need,
        packages_milli: packages,
        status,
    }
}

/// Uso de um produto por uma profissional no período.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub professional_id: Uuid,
    pub product_id: Uuid,
    pub qty_milli: i64,
    /// Serviços feitos que usam o produto (ou todos, se nenhum serviço tem receita com ele).
    pub services: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outlier {
    pub professional_id: Uuid,
    pub product_id: Uuid,
    /// Consumo por serviço dela e das colegas (milésimos por serviço).
    pub rate_milli: i64,
    pub team_rate_milli: i64,
    /// Quanto acima das colegas, em pontos-base.
    pub over_bp: i64,
    /// Consumo a mais no período, comparado ao ritmo das colegas.
    pub excess_milli: i64,
}

/// Compara cada profissional com as colegas (sem contar ela mesma) que
/// fizeram ao menos `min_services` serviços com o produto.
#[must_use]
pub fn outliers(rows: &[Usage], cfg: &Settings, min_excess: impl Fn(Uuid) -> i64) -> Vec<Outlier> {
    let min = i64::from(cfg.min_services);
    let mut out = Vec::new();
    for r in rows.iter().filter(|r| r.services >= min && r.qty_milli > 0) {
        let peers: Vec<&Usage> = rows
            .iter()
            .filter(|o| {
                o.product_id == r.product_id
                    && o.professional_id != r.professional_id
                    && o.services >= min
            })
            .collect();
        if peers.is_empty() {
            continue;
        }
        let pq: i64 = peers.iter().map(|o| o.qty_milli.max(0)).sum();
        let ps: i64 = peers.iter().map(|o| o.services).sum();
        let team = pq / ps.max(1);
        let rate = r.qty_milli / r.services;
        if team <= 0 {
            continue;
        }
        let over = (rate - team) * 10_000 / team;
        let excess = r.qty_milli - team * r.services;
        if over > i64::from(cfg.tolerance_bp) && excess >= min_excess(r.product_id) {
            out.push(Outlier {
                professional_id: r.professional_id,
                product_id: r.product_id,
                rate_milli: rate,
                team_rate_milli: team,
                over_bp: over,
                excess_milli: excess,
            });
        }
    }
    out.sort_by_key(|o| std::cmp::Reverse(o.over_bp));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sugere_por_consumo_e_minimo() {
        let cfg = Settings::default();
        // 600 ml em 60 dias = 10 ml/dia; saldo 50 ml: acaba em 5 dias.
        let s = suggest(
            &Stock {
                balance_milli: 50_000,
                out_milli: 600_000,
                min_milli: 100_000,
                incoming_milli: 0,
                content_milli: 250_000,
            },
            &cfg,
        );
        assert_eq!(s.daily_milli, 10_000);
        assert_eq!(s.days_left, Some(5));
        assert_eq!(s.status, Status::Critical);
        // Alvo: 37 dias × 10 ml = 370 ml; precisa 320 ml → 2 frascos de 250 ml.
        assert_eq!(s.need_milli, 320_000);
        assert_eq!(s.packages_milli, 2000);
        // Já pedido conta.
        let s2 = suggest(
            &Stock {
                balance_milli: 50_000,
                out_milli: 600_000,
                min_milli: 100_000,
                incoming_milli: 250_000,
                content_milli: 250_000,
            },
            &cfg,
        );
        assert_eq!(s2.packages_milli, 1000);
    }

    #[test]
    fn sem_consumo_respeita_minimo() {
        let cfg = Settings::default();
        let s = suggest(
            &Stock {
                balance_milli: 0,
                out_milli: 0,
                min_milli: 2000,
                incoming_milli: 0,
                content_milli: 1000,
            },
            &cfg,
        );
        assert_eq!(s.status, Status::Critical);
        assert_eq!(s.packages_milli, 4000);
        let s = suggest(
            &Stock {
                balance_milli: 5000,
                out_milli: 0,
                min_milli: 0,
                incoming_milli: 0,
                content_milli: 1000,
            },
            &cfg,
        );
        assert_eq!(s.status, Status::Ok);
        assert_eq!(s.packages_milli, 0);
        assert_eq!(s.days_left, None);
        // Acaba em 10 dias com prazo de 7: atenção.
        let s = suggest(
            &Stock {
                balance_milli: 100_000,
                out_milli: 600_000,
                min_milli: 0,
                incoming_milli: 0,
                content_milli: 1000,
            },
            &cfg,
        );
        assert_eq!(s.status, Status::Soon);
    }

    #[test]
    fn acha_consumo_fora_do_padrao() {
        let cfg = Settings::default();
        let (a, b, c, p) = (
            Uuid::now_v7(),
            Uuid::now_v7(),
            Uuid::now_v7(),
            Uuid::now_v7(),
        );
        let rows = vec![
            Usage {
                professional_id: a,
                product_id: p,
                qty_milli: 600_000,
                services: 10,
            }, // 60 por serviço
            Usage {
                professional_id: b,
                product_id: p,
                qty_milli: 400_000,
                services: 10,
            }, // 40
            Usage {
                professional_id: c,
                product_id: p,
                qty_milli: 30_000,
                services: 2,
            }, // poucas: fora
        ];
        let o = outliers(&rows, &cfg, |_| 10_000);
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].professional_id, a);
        assert_eq!(o[0].team_rate_milli, 40_000);
        assert_eq!(o[0].over_bp, 5000);
        assert_eq!(o[0].excess_milli, 200_000);
        // Tolerância maior: some.
        let wide = Settings {
            tolerance_bp: 6000,
            ..cfg
        };
        assert!(outliers(&rows, &wide, |_| 10_000).is_empty());
        let mut bad = cfg;
        bad.cover_days = 2;
        assert!(bad.validate().is_err());
    }
}
