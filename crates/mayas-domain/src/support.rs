//! Suporte com IA (PL-06): o que o assistente sabe da conta, a base de ajuda
//! e a resposta do assistente simulado (casamento por palavras-chave e
//! dicas a partir da tela e do resumo da conta). Sem I/O.
//!
//! O provedor de IA real é decisão em aberto (seção 10.3). O simulado usa só
//! esta base; um provedor real recebe o mesmo [`Context`] e o histórico.

use serde::{Deserialize, Serialize};

/// Resumo da conta que o assistente vê. Nunca leva dados de clientes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    /// Caminho da tela aberta (ex.: `/agenda`).
    pub page: String,
    pub page_name: String,
    pub user_name: String,
    pub is_owner: bool,
    pub salon: String,
    pub plan: String,
    /// trial, active, past_due, read_only, cancelled.
    pub status: String,
    pub trial_days_left: Option<i64>,
    pub professionals: i64,
    pub services: i64,
    pub clients: i64,
    pub appointments_today: i64,
    pub open_invoices: i64,
    pub messages_failed_24h: i64,
    pub whatsapp_connected: bool,
    pub online_booking: bool,
    /// Passos do "Primeiros passos" que faltam.
    pub onboarding_pending: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub label: String,
    pub href: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub links: Vec<Link>,
    /// Sugere falar com uma pessoa (não entendeu ou o assunto pede).
    pub suggest_handoff: bool,
    pub topic: Option<&'static str>,
}

struct Article {
    key: &'static str,
    /// Palavras ou trechos, já sem acento e em minúsculas.
    keywords: &'static [&'static str],
    /// Telas onde o assunto é o mais provável.
    pages: &'static [&'static str],
    text: &'static str,
    links: &'static [(&'static str, &'static str)],
}

const ARTICLES: &[Article] = &[
    Article {
        key: "agendar",
        keywords: &[
            "agendar",
            "agendamento",
            "marcar",
            "horario",
            "encaixe",
            "agenda",
        ],
        pages: &["/agenda"],
        text: "Para agendar, clique num horário vazio da agenda (ou em \"Novo agendamento\"), escolha a cliente, o serviço e a profissional. Para encaixar fora do expediente ou num horário ocupado, é preciso a permissão especial da Agenda.",
        links: &[("Abrir a agenda", "/agenda")],
    },
    Article {
        key: "remarcar",
        keywords: &[
            "cancelar horario",
            "cancelar agendamento",
            "remarcar",
            "desmarcar",
            "falta",
            "mover",
            "arrastar",
            "no show",
        ],
        // Empate com "agendar" fica com este (vem depois na lista).
        pages: &["/agenda"],
        text: "Para remarcar, arraste o agendamento para o novo horário ou abra o agendamento e troque a data. Para cancelar ou marcar falta, abra o agendamento e use \"Cancelar\" ou \"Faltou\": o motivo fica registrado no histórico da cliente.",
        links: &[("Abrir a agenda", "/agenda")],
    },
    Article {
        key: "reserva_online",
        keywords: &[
            "online",
            "link de agendamento",
            "pagina do salao",
            "reserva",
            "instagram",
            "sinal",
        ],
        pages: &["/s/"],
        text: "A página do salão permite que as clientes agendem sozinhas pelo celular. Em Marketing > Página e reserva você liga o agendamento online, escolhe quais serviços e profissionais aparecem e se cobra sinal. Depois é só colocar o link no Instagram e no WhatsApp.",
        links: &[("Página e reserva", "/marketing?visao=pagina")],
    },
    Article {
        key: "mensagens",
        keywords: &[
            "whatsapp",
            "mensagem",
            "mensagens",
            "lembrete",
            "sms",
            "nao chegou",
            "nao recebeu",
            "zap",
            "automacao",
        ],
        pages: &["/marketing", "/conversas"],
        text: "Lembretes, aniversários e outras mensagens automáticas ficam em Marketing > Automações. Em Marketing > Mensagens você vê cada envio, se foi entregue ou lido e o motivo de uma falha, e pode reenviar.",
        links: &[
            ("Central de mensagens", "/marketing?visao=mensagens"),
            ("Automações", "/marketing?visao=automacoes"),
        ],
    },
    Article {
        key: "comissoes",
        keywords: &[
            "comissao",
            "comissoes",
            "fechamento",
            "vale",
            "repasse",
            "meta",
            "parceria",
        ],
        pages: &["/comissoes"],
        text: "A comissão é calculada sozinha em cada comanda faturada, pela regra do serviço ou da profissional. Em Comissões você confere o extrato, desconta vales e faz o fechamento do período; o recibo pode ser assinado pelo celular.",
        links: &[("Abrir comissões", "/comissoes")],
    },
    Article {
        key: "caixa",
        keywords: &[
            "caixa",
            "sangria",
            "suprimento",
            "quebra de caixa",
            "abrir o caixa",
            "fechar o caixa",
        ],
        pages: &["/caixa"],
        text: "Abra o caixa no começo do dia com o fundo de troco. Durante o dia, registre sangrias e suprimentos. No fechamento, conte o dinheiro: a diferença vira quebra de caixa e fica registrada com quem fechou.",
        links: &[("Abrir o caixa", "/caixa")],
    },
    Article {
        key: "comandas",
        keywords: &[
            "comanda",
            "pagamento",
            "fiado",
            "desconto",
            "troco",
            "faturar",
            "pix",
            "cartao",
            "gorjeta",
            "cashback",
        ],
        pages: &["/comandas", "/pdv"],
        text: "A comanda nasce do agendamento ou em Comandas > Nova. Adicione serviços e produtos e, ao faturar, escolha as formas de pagamento (pode dividir, deixar parte fiado ou usar crédito e cashback da cliente). Comanda faturada pode ser reaberta por quem tem a permissão especial.",
        links: &[("Abrir comandas", "/comandas")],
    },
    Article {
        key: "notas",
        keywords: &[
            "nota fiscal",
            "nfse",
            "nfs-e",
            "nfce",
            "nfc-e",
            "prefeitura",
            "fiscal",
            "nota",
        ],
        pages: &["/ajustes/notas-fiscais"],
        text: "Para emitir notas, preencha os dados fiscais e o certificado em Ajustes > Notas fiscais. Depois a nota pode sair sozinha ao faturar ou pelo botão na comanda. Nota recusada mostra o motivo e pode ser reemitida.",
        links: &[("Notas fiscais", "/ajustes/notas-fiscais")],
    },
    Article {
        key: "estoque",
        keywords: &[
            "estoque",
            "produto",
            "compra",
            "validade",
            "lote",
            "inventario",
            "fornecedor",
            "xml",
        ],
        pages: &["/estoque", "/catalogo"],
        text: "Em Estoque você registra compras (pode importar o XML da nota), acompanha validades por lote e faz inventário. O consumo nos serviços sai sozinho pela ficha técnica do serviço.",
        links: &[("Abrir estoque", "/estoque")],
    },
    Article {
        key: "clientes",
        keywords: &[
            "importar",
            "planilha",
            "cliente",
            "clientes",
            "aniversario",
            "historico",
            "lgpd",
        ],
        pages: &["/clientes"],
        text: "Em Clientes você cadastra, busca e vê o histórico de cada cliente. Para trazer a base do sistema anterior, use Importar e envie a planilha: o sistema mostra uma prévia e avisa sobre duplicadas antes de gravar.",
        links: &[("Abrir clientes", "/clientes")],
    },
    Article {
        key: "equipe",
        keywords: &[
            "permissao",
            "acesso",
            "usuario",
            "equipe",
            "profissional",
            "perfil",
            "convidar",
            "expediente",
        ],
        pages: &["/equipe", "/ajustes/perfis"],
        text: "Em Equipe você cadastra profissionais, expediente e quem agenda online, e cria usuários com um perfil de acesso. Os perfis definem o que cada pessoa vê e faz, módulo por módulo.",
        links: &[("Abrir equipe", "/equipe")],
    },
    Article {
        key: "senha",
        keywords: &[
            "senha",
            "login",
            "esqueci",
            "bloqueado",
            "nao consigo entrar",
            "dois fatores",
        ],
        pages: &[],
        text: "Na tela de entrada, use \"Esqueci a senha\" para receber um link por e-mail. Se alguém da equipe não consegue entrar, quem cuida da Equipe pode redefinir a senha dela em Equipe > Usuários.",
        links: &[("Usuários da equipe", "/equipe")],
    },
    Article {
        key: "assinatura",
        keywords: &[
            "plano",
            "assinatura do sistema",
            "minha assinatura",
            "fatura",
            "boleto",
            "cobranca",
            "mensalidade",
            "modo leitura",
            "upgrade",
        ],
        pages: &["/ajustes/assinatura"],
        text: "Em Ajustes > Minha assinatura você vê o plano, as faturas, troca o dia de vencimento e muda de plano. A troca para um plano maior vale na hora, com cobrança proporcional.",
        links: &[("Minha assinatura", "/ajustes/assinatura")],
    },
    Article {
        key: "relatorios",
        keywords: &[
            "relatorio",
            "relatorios",
            "exportar",
            "faturamento",
            "painel",
            "excel",
            "csv",
            "ticket medio",
        ],
        pages: &["/relatorios", "/painel"],
        text: "O Painel mostra os números do mês comparados com o período anterior. Em Relatórios há financeiro, vendas, agendamentos, clientes, profissionais, estoque e mensagens; dá para exportar em CSV, salvar favoritos e receber por e-mail.",
        links: &[("Abrir relatórios", "/relatorios")],
    },
    Article {
        key: "pacotes",
        keywords: &["pacote", "pacotes", "sessao", "sessoes"],
        pages: &["/pacotes"],
        text: "Crie modelos de pacote em Pacotes e venda pela comanda. Cada sessão usada sai a R$ 0 na comanda, a comissão é calculada sobre o valor da sessão, e o sistema avisa a cliente antes de vencer.",
        links: &[("Abrir pacotes", "/pacotes")],
    },
    Article {
        key: "anamnese",
        keywords: &[
            "anamnese",
            "ficha",
            "termo",
            "consentimento",
            "assinatura digital",
        ],
        pages: &["/ajustes/fichas"],
        text: "Monte as fichas de anamnese e termos em Ajustes > Fichas (há modelos prontos). Envie para a cliente assinar pelo celular ou preencha no salão; a ficha assinada fica guardada com segurança e vira PDF.",
        links: &[("Fichas e termos", "/ajustes/fichas")],
    },
    Article {
        key: "unidades",
        keywords: &[
            "unidade",
            "filial",
            "outra loja",
            "segunda loja",
            "rede",
            "multiunidade",
        ],
        pages: &["/ajustes/unidades"],
        text: "No plano Rede cada unidade tem agenda, caixa e estoque próprios. Crie as unidades em Ajustes > Unidades, escolha a unidade de cada profissional em Equipe e, em Acessos ao sistema, marque onde cada pessoa trabalha. A unidade em uso fica no topo da barra lateral; em Relatórios > Unidades você compara todas lado a lado.",
        links: &[
            ("Abrir unidades", "/ajustes/unidades"),
            ("Relatório por unidade", "/relatorios?visao=unidades"),
        ],
    },
];

/// Pedidos explícitos de falar com uma pessoa.
const HUMAN: &[&str] = &[
    "atendente",
    "humano",
    "falar com alguem",
    "falar com uma pessoa",
    "pessoa de verdade",
    "suporte humano",
    "ligar",
];

/// Minúsculas, sem acentos, espaços simples.
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() || c == '-' || c == '/' => c,
            _ => ' ',
        };
        if c == ' ' && out.ends_with(' ') {
            continue;
        }
        out.push(c);
    }
    out.trim().to_owned()
}

fn has(text: &str, kw: &str) -> bool {
    // Trecho com espaço: procura direto; palavra solta: casa o começo de uma
    // palavra (assim "agendamentos" casa "agendamento").
    if kw.contains(' ') {
        return text.contains(kw);
    }
    text.split(' ').any(|w| w.starts_with(kw))
}

fn score(a: &Article, text: &str, page: &str) -> i32 {
    let mut s: i32 = a
        .keywords
        .iter()
        .map(|k| {
            if has(text, k) {
                if k.contains(' ') { 3 } else { 2 }
            } else {
                0
            }
        })
        .sum();
    if s > 0 && a.pages.iter().any(|p| page.starts_with(p)) {
        s += 1;
    }
    s
}

/// Nome da tela para o assistente e para a equipe.
pub fn page_name(path: &str) -> &'static str {
    const PAGES: &[(&str, &str)] = &[
        ("/agenda", "Agenda"),
        ("/painel", "Painel"),
        ("/comandas", "Comandas"),
        ("/pdv", "Venda rápida"),
        ("/pacotes", "Pacotes"),
        ("/equipe", "Equipe"),
        ("/comissoes", "Comissões"),
        ("/caixa", "Caixa"),
        ("/financeiro", "Financeiro"),
        ("/clientes", "Clientes"),
        ("/conversas", "Conversas"),
        ("/catalogo", "Serviços e produtos"),
        ("/estoque", "Estoque e compras"),
        ("/marketing", "Marketing"),
        ("/relatorios", "Relatórios"),
        ("/ajustes/assinatura", "Minha assinatura"),
        ("/ajustes/notas-fiscais", "Notas fiscais"),
        ("/ajustes/fichas", "Fichas e termos"),
        ("/ajustes", "Configurações"),
        ("/inicio", "Primeiros passos"),
    ];
    PAGES
        .iter()
        .find(|(p, _)| path.starts_with(p))
        .map_or("Outra tela", |(_, n)| n)
}

/// Pergunta genérica sobre a tela ("como funciona isso?", "ajuda").
fn generic(text: &str) -> bool {
    [
        "como funciona",
        "o que e isso",
        "essa tela",
        "esta tela",
        "ajuda",
        "nao entendi",
        "como usar",
        "por onde comeco",
    ]
    .iter()
    .any(|k| text.contains(k))
        || text.split(' ').count() <= 2
}

fn links(a: &Article) -> Vec<Link> {
    a.links
        .iter()
        .map(|(l, h)| Link {
            label: (*l).to_owned(),
            href: (*h).to_owned(),
        })
        .collect()
}

/// Dicas tiradas da conta para o assunto.
fn hints(key: &str, c: &Context) -> Vec<String> {
    let mut h = Vec::new();
    match key {
        "mensagens" => {
            if !c.whatsapp_connected {
                h.push("O WhatsApp do salão ainda não está conectado neste servidor, então as mensagens saem em modo simulado e não chegam às clientes.".to_owned());
            }
            if c.messages_failed_24h > 0 {
                h.push(format!(
                    "Vi {} {} com falha nas últimas 24 horas. Em Marketing > Mensagens dá para ver o motivo e reenviar.",
                    c.messages_failed_24h,
                    if c.messages_failed_24h == 1 { "mensagem" } else { "mensagens" }
                ));
            }
        }
        "assinatura" => match c.status.as_str() {
            "read_only" => h.push("A conta está em modo leitura porque há fatura vencida. Ao pagar, tudo volta a funcionar na hora.".to_owned()),
            "past_due" => h.push(format!("Há {} fatura(s) em aberto na assinatura.", c.open_invoices.max(1))),
            "trial" => {
                if let Some(d) = c.trial_days_left {
                    h.push(format!("Seu teste grátis termina em {d} {}.", if d == 1 { "dia" } else { "dias" }));
                }
            }
            _ => {}
        },
        "agendar" | "reserva_online" => {
            if c.professionals == 0 {
                h.push("Antes, cadastre ao menos uma profissional com expediente em Equipe.".to_owned());
            }
            if c.services == 0 {
                h.push("Também falta cadastrar os serviços com duração e preço em Serviços e produtos.".to_owned());
            }
            if key == "reserva_online" && !c.online_booking {
                h.push("O agendamento online ainda está desligado neste salão.".to_owned());
            }
        }
        "equipe" if !c.is_owner => {
            h.push("Mudar permissões é com o dono ou com quem cuida da Equipe.".to_owned());
        }
        "clientes" if c.clients == 0 => {
            h.push("Ainda não há clientes cadastradas: importar a planilha é o caminho mais rápido.".to_owned());
        }
        _ => {}
    }
    h
}

/// Resposta do assistente simulado para a última mensagem da pessoa.
pub fn reply(message: &str, c: &Context) -> Reply {
    let text = normalize(message);
    if HUMAN.iter().any(|k| text.contains(k)) {
        return Reply {
            text: "Claro. Toque em \"Falar com uma pessoa\" e alguém da equipe Mayas continua esta conversa. Ela vê o que conversamos e a tela em que você está, então não precisa repetir.".to_owned(),
            links: Vec::new(),
            suggest_handoff: true,
            topic: Some("humano"),
        };
    }
    let best = ARTICLES
        .iter()
        .map(|a| (score(a, &text, &c.page), a))
        .filter(|(s, _)| *s > 0)
        .max_by_key(|(s, _)| *s)
        .map(|(_, a)| a)
        .or_else(|| {
            generic(&text)
                .then(|| {
                    ARTICLES
                        .iter()
                        .find(|a| a.pages.iter().any(|p| c.page.starts_with(p)))
                })
                .flatten()
        });
    let Some(a) = best else {
        let mut t = String::from("Não tenho certeza de como ajudar com isso.");
        if !c.onboarding_pending.is_empty() && c.is_owner {
            t.push_str(&format!(
                " Se estiver começando, faltam estes primeiros passos: {}.",
                c.onboarding_pending.join(", ")
            ));
        }
        t.push_str(" Posso te passar para uma pessoa da equipe Mayas: ela vê esta conversa e a tela em que você está.");
        return Reply {
            text: t,
            links: if c.onboarding_pending.is_empty() {
                Vec::new()
            } else {
                vec![Link {
                    label: "Primeiros passos".to_owned(),
                    href: "/inicio".to_owned(),
                }]
            },
            suggest_handoff: true,
            topic: None,
        };
    };
    let mut t = a.text.to_owned();
    for h in hints(a.key, c) {
        t.push_str("\n\n");
        t.push_str(&h);
    }
    Reply {
        text: t,
        links: links(a),
        // Fatura vencida ou falha de mensagem: uma pessoa resolve melhor.
        suggest_handoff: (a.key == "assinatura" && c.status == "read_only")
            || (a.key == "mensagens" && c.messages_failed_24h > 0),
        topic: Some(a.key),
    }
}

/// Saudação ao abrir a ajuda, já com o nome da tela.
pub fn greeting(c: &Context) -> String {
    let first = c.user_name.split(' ').next().unwrap_or("");
    format!(
        "Oi{}! Sou o assistente do Mayas Control. Vejo que você está em {}. Me conte o que precisa; se eu não resolver, passo para uma pessoa da equipe.",
        if first.is_empty() {
            String::new()
        } else {
            format!(", {first}")
        },
        c.page_name
    )
}

/// Mensagem da pessoa: 1 a 2000 caracteres.
pub fn check_message(body: &str) -> Result<String, (&'static str, &'static str)> {
    let b = body.trim();
    if b.is_empty() {
        return Err(("body", "Escreva sua mensagem."));
    }
    if b.chars().count() > 2000 {
        return Err(("body", "Escreva no máximo 2000 caracteres."));
    }
    Ok(b.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(page: &str) -> Context {
        Context {
            page: page.into(),
            page_name: page_name(page).into(),
            user_name: "Helena Prado".into(),
            is_owner: true,
            status: "active".into(),
            professionals: 2,
            services: 5,
            clients: 40,
            whatsapp_connected: true,
            online_booking: true,
            ..Context::default()
        }
    }

    #[test]
    fn normaliza() {
        assert_eq!(normalize("  Comissão  da   Ana! "), "comissao da ana");
        assert_eq!(normalize("NÃO chegou"), "nao chegou");
    }

    #[test]
    fn acha_o_assunto() {
        assert_eq!(
            reply("Como faço o fechamento de comissão?", &ctx("/agenda")).topic,
            Some("comissoes")
        );
        assert_eq!(
            reply("o lembrete não chegou pra cliente", &ctx("/agenda")).topic,
            Some("mensagens")
        );
        assert_eq!(
            reply("quero emitir nota fiscal", &ctx("/")).topic,
            Some("notas")
        );
        assert_eq!(
            reply("como remarcar um horário", &ctx("/agenda")).topic,
            Some("remarcar")
        );
        assert_eq!(
            reply("Agendamentos de amanhã", &ctx("/")).topic,
            Some("agendar")
        );
        // Pergunta genérica usa a tela aberta.
        assert_eq!(
            reply("como funciona essa tela?", &ctx("/caixa")).topic,
            Some("caixa")
        );
        assert_eq!(reply("ajuda", &ctx("/estoque")).topic, Some("estoque"));
        assert!(
            reply("ajuda", &ctx("/estoque"))
                .links
                .iter()
                .any(|l| l.href == "/estoque")
        );
    }

    #[test]
    fn nao_entendeu_ou_pediu_pessoa() {
        let r = reply(
            "qual a previsão do tempo amanhã em Campinas",
            &ctx("/agenda"),
        );
        assert_eq!(r.topic, None);
        assert!(r.suggest_handoff);
        let r = reply("quero falar com um atendente", &ctx("/agenda"));
        assert_eq!(r.topic, Some("humano"));
        assert!(r.suggest_handoff);
        let mut c = ctx("/x");
        c.onboarding_pending = vec!["Serviços e preços".into()];
        let r = reply("blablabla qualquer coisa estranha", &c);
        assert!(r.text.contains("Serviços e preços"));
        assert_eq!(r.links[0].href, "/inicio");
    }

    #[test]
    fn dicas_da_conta() {
        let mut c = ctx("/marketing");
        c.whatsapp_connected = false;
        c.messages_failed_24h = 3;
        let r = reply("mensagem de whatsapp", &c);
        assert!(r.text.contains("modo simulado"));
        assert!(r.text.contains("Vi 3 mensagens com falha"));
        assert!(r.suggest_handoff);
        let mut c = ctx("/");
        c.status = "read_only".into();
        let r = reply("minha fatura venceu, como pago o boleto", &c);
        assert_eq!(r.topic, Some("assinatura"));
        assert!(r.text.contains("modo leitura"));
        assert!(r.suggest_handoff);
        c.status = "trial".into();
        c.trial_days_left = Some(1);
        assert!(
            reply("qual meu plano", &c)
                .text
                .contains("termina em 1 dia.")
        );
        let mut c = ctx("/agenda");
        c.professionals = 0;
        assert!(
            reply("como agendar", &c)
                .text
                .contains("cadastre ao menos uma profissional")
        );
        let mut c = ctx("/equipe");
        c.is_owner = false;
        assert!(
            reply("dar permissão para a recepção", &c)
                .text
                .contains("com o dono")
        );
    }

    #[test]
    fn saudacao_e_validacao() {
        let g = greeting(&ctx("/comandas"));
        assert!(g.starts_with("Oi, Helena!"));
        assert!(g.contains("Comandas"));
        assert_eq!(page_name("/ajustes/fichas/novo"), "Fichas e termos");
        assert_eq!(page_name("/ajustes/empresa"), "Configurações");
        assert!(check_message("   ").is_err());
        assert!(check_message(&"a".repeat(2001)).is_err());
        assert_eq!(check_message(" oi ").unwrap(), "oi");
    }
}
