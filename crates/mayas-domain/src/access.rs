//! Perfis de acesso e permissões (CF-02).
//!
//! Permissões são granulares por módulo e ação. Um perfil de acesso guarda
//! uma [`PermissionMatrix`]; cada usuário recebe a matriz do perfil e pode ter
//! uma matriz própria que a substitui. O proprietário (`Role::Owner`) sempre
//! pode tudo e é o único que mexe em assinatura e permissões.
//!
//! A ação [`Action::ViewAll`] é o escopo "todos": sem ela, o usuário só vê os
//! registros que são dele ("somente os seus"), por exemplo a própria agenda
//! ou as próprias comissões.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::account::TenantStatus;
use crate::people::Role;

/// Módulos do sistema que entram na matriz de permissões.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Module {
    Agenda,
    Clients,
    Catalog,
    Sales,
    Packages,
    Finance,
    Cash,
    Commissions,
    Team,
    Stock,
    Marketing,
    Reports,
    Settings,
    Audit,
}

impl Module {
    pub const ALL: [Self; 14] = [
        Self::Agenda,
        Self::Clients,
        Self::Catalog,
        Self::Sales,
        Self::Packages,
        Self::Finance,
        Self::Cash,
        Self::Commissions,
        Self::Team,
        Self::Stock,
        Self::Marketing,
        Self::Reports,
        Self::Settings,
        Self::Audit,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agenda => "agenda",
            Self::Clients => "clients",
            Self::Catalog => "catalog",
            Self::Sales => "sales",
            Self::Packages => "packages",
            Self::Finance => "finance",
            Self::Cash => "cash",
            Self::Commissions => "commissions",
            Self::Team => "team",
            Self::Stock => "stock",
            Self::Marketing => "marketing",
            Self::Reports => "reports",
            Self::Settings => "settings",
            Self::Audit => "audit",
        }
    }

    /// Rótulo em português para a tela de perfis.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Agenda => "Agenda",
            Self::Clients => "Clientes",
            Self::Catalog => "Serviços e produtos",
            Self::Sales => "Comandas",
            Self::Packages => "Pacotes",
            Self::Finance => "Financeiro",
            Self::Cash => "Caixa",
            Self::Commissions => "Comissões",
            Self::Team => "Equipe",
            Self::Stock => "Estoque e compras",
            Self::Marketing => "Marketing",
            Self::Reports => "Relatórios",
            Self::Settings => "Configurações",
            Self::Audit => "Auditoria",
        }
    }

    /// O que a ação "especial" libera em cada módulo.
    #[must_use]
    pub const fn special_label(self) -> &'static str {
        match self {
            Self::Agenda => "Encaixar sobre horário ocupado e editar o passado",
            Self::Clients => "Mesclar cadastros e anonimizar (LGPD)",
            Self::Catalog => "Edição em massa e importação",
            Self::Sales => "Alterar comanda já faturada",
            Self::Packages => "Estender validade e estornar sessão",
            Self::Finance => "Lançar retroativo e alterar após conferência",
            Self::Cash => "Movimentar com caixa fechado e ver o esperado",
            Self::Commissions => "Fechar e pagar comissões",
            Self::Team => "Definir regras de comissão",
            Self::Stock => "Ajustar saldo sem compra",
            Self::Marketing => "Enviar campanhas",
            Self::Reports => "Exportar relatórios",
            Self::Settings => "Alterar dados da empresa",
            Self::Audit => "Exportar log de auditoria",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// Ações por módulo (seção 2: acessar, criar, editar, excluir, ver todos,
/// especiais).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Access,
    Create,
    Edit,
    Delete,
    ViewAll,
    Special,
}

impl Action {
    pub const ALL: [Self; 6] = [
        Self::Access,
        Self::Create,
        Self::Edit,
        Self::Delete,
        Self::ViewAll,
        Self::Special,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Access => "access",
            Self::Create => "create",
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::ViewAll => "view_all",
            Self::Special => "special",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Access => "Acessar",
            Self::Create => "Criar",
            Self::Edit => "Editar",
            Self::Delete => "Excluir",
            Self::ViewAll => "Ver todos",
            Self::Special => "Especial",
        }
    }

    /// Ações que mudam dados (barradas em modo leitura).
    #[must_use]
    pub const fn is_write(self) -> bool {
        matches!(
            self,
            Self::Create | Self::Edit | Self::Delete | Self::Special
        )
    }
}

/// Matriz módulo × ação. Serializa como `{ "agenda": ["access", ...] }`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PermissionMatrix(BTreeMap<Module, BTreeSet<Action>>);

impl PermissionMatrix {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Tudo liberado.
    #[must_use]
    pub fn full() -> Self {
        let mut m = Self::new();
        for module in Module::ALL {
            m.set(module, &Action::ALL);
        }
        m
    }

    pub fn set(&mut self, module: Module, actions: &[Action]) -> &mut Self {
        let set: BTreeSet<Action> = actions.iter().copied().collect();
        if set.is_empty() {
            self.0.remove(&module);
        } else {
            self.0.insert(module, set);
        }
        self
    }

    #[must_use]
    pub fn with(mut self, module: Module, actions: &[Action]) -> Self {
        self.set(module, actions);
        self
    }

    /// A ação está liberada? Qualquer ação exige também `Access` no módulo.
    #[must_use]
    pub fn allows(&self, module: Module, action: Action) -> bool {
        self.0
            .get(&module)
            .is_some_and(|a| a.contains(&Action::Access) && a.contains(&action))
    }

    #[must_use]
    pub fn actions(&self, module: Module) -> Vec<Action> {
        self.0
            .get(&module)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Remove ações sem `Access` (não teriam efeito) para guardar a matriz
    /// sempre normalizada.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.0.retain(|_, a| a.contains(&Action::Access));
        self
    }

    /// Matriz padrão de cada perfil de usuário (seção 2).
    #[must_use]
    pub fn default_for(role: Role) -> Self {
        use Action::{
            Access as A, Create as C, Delete as D, Edit as E, Special as S, ViewAll as V,
        };
        use Module::*;
        match role {
            Role::Owner => Self::full(),
            Role::Manager => {
                let mut m = Self::full();
                // Configurações da empresa ficam com o dono por padrão.
                m.set(Settings, &[A]);
                m
            }
            Role::Reception => Self::new()
                .with(Agenda, &[A, C, E, D, V, S])
                .with(Clients, &[A, C, E, V])
                .with(Catalog, &[A, V])
                .with(Sales, &[A, C, E, V])
                .with(Packages, &[A, C, V])
                .with(Cash, &[A, C, E])
                .with(Marketing, &[A, V])
                .with(Team, &[A]),
            Role::Professional => Self::new()
                .with(Agenda, &[A, C, E])
                .with(Clients, &[A, C, E])
                .with(Catalog, &[A, V])
                .with(Sales, &[A, C, E])
                .with(Commissions, &[A])
                .with(Stock, &[A, C]),
            Role::Stock => Self::new()
                .with(Stock, &[A, C, E, D, V, S])
                .with(Catalog, &[A, C, E, V])
                .with(Finance, &[A, C]),
            Role::Accountant => Self::new()
                .with(Finance, &[A, V])
                .with(Cash, &[A, V])
                .with(Sales, &[A, V])
                .with(Commissions, &[A, V])
                .with(Reports, &[A, V, S])
                .with(Audit, &[A, V]),
        }
    }
}

/// Permissões efetivas de um usuário numa requisição.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grants {
    pub role: Role,
    pub matrix: PermissionMatrix,
}

impl Grants {
    /// Matriz do usuário (se houver) tem precedência sobre a do perfil.
    #[must_use]
    pub fn resolve(
        role: Role,
        profile: Option<PermissionMatrix>,
        user_override: Option<PermissionMatrix>,
    ) -> Self {
        let matrix = user_override
            .or(profile)
            .unwrap_or_else(|| PermissionMatrix::default_for(role));
        Self { role, matrix }
    }

    #[must_use]
    pub fn is_owner(&self) -> bool {
        self.role == Role::Owner
    }

    #[must_use]
    pub fn allows(&self, module: Module, action: Action) -> bool {
        self.is_owner() || self.matrix.allows(module, action)
    }

    /// Escopo de leitura do módulo: todos ou só os registros do usuário.
    #[must_use]
    pub fn scope(&self, module: Module) -> Scope {
        if self.allows(module, Action::ViewAll) {
            Scope::All
        } else {
            Scope::Own
        }
    }

    /// Matriz efetiva para o front esconder o que o servidor já bloqueia.
    #[must_use]
    pub fn effective(&self) -> PermissionMatrix {
        if self.is_owner() {
            PermissionMatrix::full()
        } else {
            self.matrix.clone().normalized()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    All,
    Own,
}

/// O salão pode gravar neste módulo, dada a situação da assinatura? (CF-05)
///
/// - Teste e ativo: tudo.
/// - Em atraso (até 15 dias de carência): a agenda continua funcionando
///   (inclusive cadastrar cliente na hora de agendar); o resto fica só
///   leitura.
/// - Modo leitura e cancelado: nada grava, exceto Configurações, para o dono
///   conseguir pagar e reativar.
#[must_use]
pub fn tenant_can_write(status: TenantStatus, module: Module) -> bool {
    match status {
        TenantStatus::Trial | TenantStatus::Active => true,
        TenantStatus::PastDue => {
            matches!(module, Module::Agenda | Module::Clients | Module::Settings)
        }
        TenantStatus::ReadOnly | TenantStatus::Cancelled => module == Module::Settings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dono_pode_tudo_mesmo_com_matriz_vazia() {
        let g = Grants::resolve(Role::Owner, Some(PermissionMatrix::new()), None);
        for m in Module::ALL {
            for a in Action::ALL {
                assert!(g.allows(m, a));
            }
        }
    }

    #[test]
    fn acao_sem_acesso_nao_vale() {
        let m = PermissionMatrix::new().with(Module::Finance, &[Action::Create]);
        assert!(!m.allows(Module::Finance, Action::Create));
        assert!(m.clone().normalized().actions(Module::Finance).is_empty());
    }

    #[test]
    fn recepcao_nao_ve_financeiro_completo() {
        let g = Grants::resolve(Role::Reception, None, None);
        assert!(g.allows(Module::Agenda, Action::ViewAll));
        assert!(g.allows(Module::Cash, Action::Create));
        assert!(!g.allows(Module::Finance, Action::Access));
        assert!(!g.allows(Module::Settings, Action::Access));
    }

    #[test]
    fn profissional_ve_somente_os_seus() {
        let g = Grants::resolve(Role::Professional, None, None);
        assert_eq!(g.scope(Module::Agenda), Scope::Own);
        assert_eq!(g.scope(Module::Commissions), Scope::Own);
        assert_eq!(g.scope(Module::Catalog), Scope::All);
    }

    #[test]
    fn matriz_do_usuario_substitui_a_do_perfil() {
        let perfil = PermissionMatrix::new().with(Module::Agenda, &[Action::Access]);
        let pessoal = PermissionMatrix::new().with(Module::Reports, &[Action::Access]);
        let g = Grants::resolve(Role::Reception, Some(perfil.clone()), Some(pessoal));
        assert!(g.allows(Module::Reports, Action::Access));
        assert!(!g.allows(Module::Agenda, Action::Access));
        let g = Grants::resolve(Role::Reception, Some(perfil), None);
        assert!(g.allows(Module::Agenda, Action::Access));
    }

    #[test]
    fn matriz_serializa_compacta() {
        let m = PermissionMatrix::new().with(Module::Agenda, &[Action::Edit, Action::Access]);
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(json, r#"{"agenda":["access","edit"]}"#);
        let back: PermissionMatrix = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn carencia_mantem_agenda_e_bloqueia_o_resto() {
        assert!(tenant_can_write(TenantStatus::PastDue, Module::Agenda));
        assert!(!tenant_can_write(TenantStatus::PastDue, Module::Finance));
        assert!(!tenant_can_write(TenantStatus::ReadOnly, Module::Agenda));
        assert!(tenant_can_write(TenantStatus::ReadOnly, Module::Settings));
        assert!(tenant_can_write(TenantStatus::Trial, Module::Stock));
    }

    #[test]
    fn modulos_e_acoes_ida_e_volta() {
        for m in Module::ALL {
            assert_eq!(Module::parse(m.as_str()), Some(m));
        }
        assert!(Action::Special.is_write());
        assert!(!Action::ViewAll.is_write());
    }
}
