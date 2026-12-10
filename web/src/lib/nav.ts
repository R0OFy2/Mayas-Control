import type { Module } from '#lib/api/types.ts';

export type NavItem = { href: string; label: string; icon: string; module: Module; ownerOnly?: boolean; /** Só para quem é profissional. */ proOnly?: boolean };

/** Grupos da barra lateral (seção 3.4). Itens sem permissão não aparecem. */
export const NAV: [string, NavItem[]][] = [
	['Hoje', [
		{ href: '/minha-agenda', label: 'Minha agenda', icon: 'cal', module: 'agenda', proOnly: true },
		{ href: '/agenda', label: 'Agenda', icon: 'cal', module: 'agenda' },
		{ href: '/painel', label: 'Painel', icon: 'act', module: 'reports' }
	]],
	['Vender', [
		{ href: '/comandas', label: 'Comandas', icon: 'rec', module: 'sales' },
		{ href: '/pdv', label: 'Venda rápida', icon: 'scan', module: 'sales' },
		{ href: '/pacotes', label: 'Pacotes', icon: 'gift', module: 'packages' }
	]],
	['Equipe', [
		{ href: '/equipe', label: 'Profissionais', icon: 'users', module: 'team' },
		{ href: '/comissoes', label: 'Comissões', icon: 'pct', module: 'commissions' }
	]],
	['Dinheiro', [
		{ href: '/caixa', label: 'Caixa', icon: 'wallet', module: 'cash' },
		{ href: '/financeiro', label: 'Financeiro', icon: 'chart', module: 'finance' }
	]],
	['Clientes', [
		{ href: '/clientes', label: 'Clientes', icon: 'user', module: 'clients' },
		{ href: '/conversas', label: 'Conversas', icon: 'msg', module: 'marketing' }
	]],
	['Estoque', [
		{ href: '/catalogo', label: 'Serviços e produtos', icon: 'tag2', module: 'catalog' },
		{ href: '/estoque', label: 'Estoque e compras', icon: 'box', module: 'stock' }
	]],
	['Crescer', [
		{ href: '/marketing', label: 'Marketing', icon: 'grow', module: 'marketing' },
		{ href: '/relatorios', label: 'Relatórios', icon: 'chart', module: 'reports' }
	]],
	['Ajustes', [
		{ href: '/ajustes', label: 'Configurações', icon: 'gear', module: 'settings' },
		{ href: '/auditoria', label: 'Auditoria', icon: 'shield', module: 'audit' }
	]]
];

/** Rotas já implementadas (as outras entram módulo a módulo). */
export const READY = new Set<string>(['/equipe', '/ajustes', '/auditoria', '/inicio', '/clientes', '/catalogo', '/agenda', '/comandas', '/pdv', '/caixa', '/financeiro', '/comissoes', '/estoque', '/pacotes', '/marketing', '/painel', '/relatorios', '/ajustes/assinatura', '/ajustes/integracoes', '/ajustes/fichas', '/conversas', '/relatorios/retrospectiva', '/minha-agenda']);
