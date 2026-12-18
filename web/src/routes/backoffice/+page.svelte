<script lang="ts">
	// Backoffice da equipe Mayas (seção 4.5). Conta própria, separada do app.
	import { goto } from '$app/navigation';
	import { ApiError, del, get, post, put, qs } from '#lib/api/client.ts';
	import { brl, dateBR, dateTimeBR } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Bars from '#lib/reports/Bars.svelte';
	import HBars from '#lib/reports/HBars.svelte';

	type Staff = { id: string; email: string; full_name: string; role: string; active: boolean; last_login_at: string | null };
	type Overview = { tenants: number; trial: number; active: number; past_due: number; read_only: number; cancelled: number; mrr_cents: number; signups_30d: number; open_invoices_cents: number };
	type MsgH = { channel: string; total: number; sent: number; delivered: number; failed: number; queued: number; simulated: number };
	type Failing = { tenant_id: string; tenant_name: string; failed: number; total: number; last_error: string | null };
	type TenantRow = { id: string; name: string; slug: string; status: string; plan: string | null; price_cents: number | null; business_type: string | null; created_at: string; trial_ends_at: string | null; professionals: number; appointments_30d: number; orders_30d: number; first_appointment: boolean; first_order: boolean; last_activity_at: string | null; owner_email: string | null };
	type Usage = { clients: number; users: number; appointments_30d: number; online_bookings_30d: number; orders_30d: number; sales_30d_cents: number; messages_30d: number; messages_failed_30d: number; webhooks: number; api_keys: number };
	type InvoiceRow = { id: string; tenant_id: string; tenant_name: string; kind: string; plan: string; due_on: string; amount_cents: number; status: string; method: string | null; paid_at: string | null; refunded_cents: number };
	type FlagState = { key: string; description: string; on: boolean; tenant_override: boolean | null };
	type Ev = { id: string; staff_name: string | null; action: string; tenant_id: string | null; tenant_name: string | null; detail: Record<string, unknown> | null; occurred_at: string };
	type Detail = { tenant: TenantRow; usage: Usage; invoices: InvoiceRow[]; flags: FlagState[]; support_until: string | null; log: Ev[] };
	type Flag = { key: string; description: string; enabled: boolean; plans: string[]; rollout_pct: number; overrides_on: number; overrides_off: number };
	type Update = { id: string; status: string; message: string; created_at: string };
	type MonthM = { month: string; mrr_cents: number; paying: number; paying_start: number; churned: number; churned_cents: number; churn_bp: number; revenue_churn_bp: number };
	type CohortM = { month: string; signups: number; first_appointment: number; first_order: number; activated: number; paid: number; median_days_to_order: number | null; activation_bp: number; conversion_bp: number };
	type Metrics = { months: MonthM[]; cohorts: CohortM[]; nps: { answers: number; promoters: number; passives: number; detractors: number; score: number | null }; nps_comments: { tenant_id: string; tenant_name: string; score: number; comment: string; created_at: string }[]; active_tenants_30d: number; modules: { module: string; name: string; tenants: number; events: number; adoption_bp: number }[] };
	type SupRow = { id: string; tenant_id: string; tenant_name: string; user_name: string; user_email: string; status: string; page: string; staff_id: string | null; handed_off_at: string | null; last_message_at: string; last_author: string | null; last_body: string | null };
	type SupMsg = { id: string; author: string; staff_name: string | null; body: string; links: { label: string; href: string }[]; created_at: string };
	type SupConv = { id: string; tenant_id: string; status: string; page: string; context: Record<string, unknown>; handed_off_at: string | null; created_at: string };
	type SupDetail = { conversation: SupConv; messages: SupMsg[]; tenant: TenantRow };
	type Incident = { id: string; title: string; impact: string; status: string; components: string[]; started_at: string; resolved_at: string | null; updates: Update[] };

	let me = $state<Staff | null>(null);
	type Tab = 'geral' | 'metricas' | 'suporte' | 'saloes' | 'faturas' | 'mensagens' | 'flags' | 'status' | 'equipe' | 'registro';
	let tab = $state<Tab>('geral');
	const form = new FormState();

	async function guard<T>(fn: () => Promise<T>): Promise<T | undefined> {
		try {
			return await fn();
		} catch (e) {
			if (e instanceof ApiError && e.status === 401) goto('/backoffice/entrar');
			else toasts.error(e instanceof ApiError ? e.message : 'Falha de conexão');
			return undefined;
		}
	}
	$effect(() => { guard(() => get<Staff>('/staff/me')).then((r) => { if (r) { me = r; loadTab(); } }); });
	let lastTab: Tab | null = null;
	$effect(() => { const t = tab; if (me && t !== lastTab) loadTab(); });

	let ov = $state<{ overview: Overview; messages_24h: MsgH[]; failing: Failing[]; open_incidents: number } | null>(null);
	let mt = $state<Metrics | null>(null);
	let sup = $state<{ items: SupRow[]; waiting: number } | null>(null);
	let supStatus = $state('');
	let tenants = $state<TenantRow[]>([]);
	let tq = $state('');
	let tstatus = $state('');
	let invoices = $state<InvoiceRow[]>([]);
	let istatus = $state('open');
	let msgs = $state<{ last_24h: MsgH[]; last_7d: MsgH[]; failing: Failing[] } | null>(null);
	let flags = $state<Flag[]>([]);
	let incidents = $state<Incident[]>([]);
	let team = $state<Staff[]>([]);
	let log = $state<Ev[]>([]);

	async function loadTab() {
		lastTab = tab;
		if (tab === 'geral') ov = (await guard(() => get('/staff/overview'))) ?? ov;
		if (tab === 'metricas') mt = (await guard(() => get<Metrics>('/staff/metrics'))) ?? mt;
		if (tab === 'suporte') await loadSup();
		if (tab === 'saloes') await loadTenants();
		if (tab === 'faturas') invoices = (await guard(() => get<InvoiceRow[]>('/staff/invoices' + qs({ status: istatus || null })))) ?? [];
		if (tab === 'mensagens') msgs = (await guard(() => get('/staff/messages'))) ?? msgs;
		if (tab === 'flags') flags = (await guard(() => get<Flag[]>('/staff/flags'))) ?? [];
		if (tab === 'status') incidents = (await guard(() => get<Incident[]>('/staff/incidents'))) ?? [];
		if (tab === 'equipe') team = (await guard(() => get<Staff[]>('/staff/team'))) ?? [];
		if (tab === 'registro') log = (await guard(() => get<Ev[]>('/staff/log'))) ?? [];
	}
	async function loadTenants() {
		tenants = (await guard(() => get<TenantRow[]>('/staff/tenants' + qs({ q: tq || null, status: tstatus || null })))) ?? [];
	}
	async function logout() {
		await post('/staff/logout');
		goto('/backoffice/entrar');
	}

	const STATUS: Record<string, [string, string]> = {
		trial: ['Teste', 'var(--st-nc)'], active: ['Em dia', 'var(--st-conf)'], past_due: ['Em atraso', 'var(--st-agu)'],
		read_only: ['Modo leitura', 'var(--st-canc)'], cancelled: ['Cancelado', 'var(--st-fat)']
	};
	const PLAN: Record<string, string> = { solo: 'Solo', equipe: 'Equipe', salao: 'Salão', rede: 'Rede' };
	const INV: Record<string, string> = { open: 'Em aberto', paid: 'Paga', void: 'Anulada', refunded: 'Reembolsada' };
	const CH: Record<string, string> = { whatsapp: 'WhatsApp', sms: 'SMS', email: 'E-mail' };
	const pct = (a: number, b: number) => (b ? `${Math.round((a / b) * 1000) / 10}%`.replace('.', ',') : '—');
	const bp = (v: number) => `${(v / 100).toLocaleString('pt-BR', { maximumFractionDigits: 1 })}%`;
	const MES = ['jan', 'fev', 'mar', 'abr', 'mai', 'jun', 'jul', 'ago', 'set', 'out', 'nov', 'dez'];
	const mes = (iso: string) => `${MES[Number(iso.slice(5, 7)) - 1]}/${iso.slice(2, 4)}`;
	const kmoney = (c: number) => (c >= 100000 ? `R$ ${(c / 100000).toLocaleString('pt-BR', { maximumFractionDigits: 1 })} mil` : brl(c).replace(',00', ''));

	// ---- suporte (PL-06)
	async function loadSup() {
		sup = (await guard(() => get<{ items: SupRow[]; waiting: number }>('/staff/support' + qs({ status: supStatus || null })))) ?? sup;
	}
	let lastSup = '';
	$effect(() => { const st = supStatus; if (me && tab === 'suporte' && st !== lastSup) { lastSup = st; loadSup(); } });
	let sd = $state<SupDetail | null>(null);
	let sdOpen = $state(false);
	let reply = $state('');
	async function openSup(r: SupRow) {
		sd = (await guard(() => get<SupDetail>(`/staff/support/${r.tenant_id}/${r.id}`))) ?? null;
		reply = '';
		sdOpen = !!sd;
	}
	async function sendReply() {
		if (!sd || !reply.trim()) return;
		const c = sd.conversation;
		const r = await form.run(() => post<SupDetail>(`/staff/support/${c.tenant_id}/${c.id}/reply`, { body: reply }), 'Resposta enviada');
		if (r) { sd = r; reply = ''; loadSup(); }
	}
	async function closeSup() {
		if (!sd) return;
		const c = sd.conversation;
		const r = await form.run(() => post<SupDetail>(`/staff/support/${c.tenant_id}/${c.id}/close`), 'Atendimento encerrado');
		if (r) { sd = r; loadSup(); }
	}
	const SUPST: Record<string, [string, string]> = { waiting: ['Esperando', 'var(--st-agu)'], staff: ['Em atendimento', 'var(--st-conf)'], closed: ['Encerrada', 'var(--st-fat)'], bot: ['Com o assistente', 'var(--st-nc)'] };
	const FACTS: [string, string][] = [['page_name', 'Tela'], ['plan', 'Plano'], ['status', 'Situação'], ['trial_days_left', 'Dias de teste'], ['professionals', 'Profissionais'], ['services', 'Serviços'], ['clients', 'Clientes'], ['appointments_today', 'Agendamentos hoje'], ['open_invoices', 'Faturas em aberto'], ['messages_failed_24h', 'Mensagens com falha (24 h)'], ['whatsapp_connected', 'WhatsApp conectado'], ['online_booking', 'Agendamento online']];
	const fact = (k: string, v: unknown) => (v === null || v === undefined || v === '' ? '—' : typeof v === 'boolean' ? (v ? 'Sim' : 'Não') : k === 'status' ? (STATUS[String(v)]?.[0] ?? String(v)) : k === 'plan' ? (PLAN[String(v)] ?? String(v)) : String(v));

	// ---- salão
	let detail = $state<Detail | null>(null);
	let detailOpen = $state(false);
	async function openTenant(id: string) {
		detail = (await guard(() => get<Detail>(`/staff/tenants/${id}`))) ?? null;
		detailOpen = !!detail;
	}
	async function setOverride(f: FlagState, v: boolean | null) {
		if (!detail) return;
		const id = detail.tenant.id;
		const r = await form.run(() => put(`/staff/tenants/${id}/flags/${f.key}`, { enabled: v }), 'Flag atualizada');
		if (r !== undefined) await openTenant(id);
	}
	async function supportSession() {
		if (!detail) return;
		const id = detail.tenant.id;
		if (!(await dialog.confirm('Entrar na conta em modo suporte?', `Você vai usar o sistema como o dono de ${detail.tenant.name}, por no máximo 2 horas. Fica registrado no log do salão e no nosso.`, 'Entrar', false))) return;
		// abre a aba antes do await: depois dele o navegador bloqueia a janela nova
		const w = window.open('about:blank', '_blank');
		const r = await form.run(() => post(`/staff/tenants/${id}/support-session`).then(() => true));
		if (r && w) w.location.href = '/inicio';
		else if (r) location.href = '/inicio';
		else w?.close();
	}

	// ---- flags
	let flagOpen = $state(false);
	let fKey = $state('');
	let fDesc = $state('');
	let fOn = $state(false);
	let fPlans = $state<string[]>([]);
	let fPct = $state(0);
	let fEditing = $state(false);
	function openFlag(f: Flag | null) {
		fEditing = !!f; fKey = f?.key ?? ''; fDesc = f?.description ?? ''; fOn = f?.enabled ?? false; fPlans = f ? [...f.plans] : []; fPct = f?.rollout_pct ?? 0;
		flagOpen = true;
	}
	async function saveFlag(e: Event) {
		e.preventDefault();
		const r = await form.run(() => post<Flag[]>('/staff/flags', { key: fKey, description: fDesc, enabled: fOn, plans: fPlans, rollout_pct: Number(fPct) }), 'Flag salva');
		if (r) { flags = r; flagOpen = false; }
	}
	async function removeFlag() {
		if (!(await dialog.confirm(`Excluir a flag ${fKey}?`, 'Os ajustes por salão também somem. O recurso volta ao comportamento sem a flag.', 'Excluir'))) return;
		const r = await form.run(() => del<Flag[]>(`/staff/flags/${fKey}`), 'Flag excluída');
		if (r) { flags = r; flagOpen = false; }
	}

	// ---- status
	const COMPONENTS: [string, string][] = [['app', 'Sistema'], ['booking', 'Página e reserva'], ['messages', 'Mensagens'], ['payments', 'Pagamentos'], ['api', 'API e webhooks']];
	const STEP: Record<string, string> = { scheduled: 'Agendada', investigating: 'Investigando', identified: 'Causa encontrada', monitoring: 'Acompanhando', resolved: 'Resolvido' };
	const IMPACT: Record<string, string> = { minor: 'Instabilidade', major: 'Fora do ar', maintenance: 'Manutenção' };
	let incOpen = $state(false);
	let incEditing = $state<Incident | null>(null);
	let iTitle = $state('');
	let iImpact = $state('minor');
	let iStatus = $state('investigating');
	let iComps = $state<string[]>([]);
	let iMsg = $state('');
	function openIncident(i: Incident | null) {
		incEditing = i; iTitle = i?.title ?? ''; iImpact = i?.impact ?? 'minor'; iStatus = i ? (i.status === 'resolved' ? 'resolved' : i.status) : 'investigating'; iComps = i ? [...i.components] : []; iMsg = '';
		incOpen = true;
	}
	async function saveIncident(e: Event) {
		e.preventDefault();
		const r = incEditing
			? await form.run(() => post<Incident[]>(`/staff/incidents/${incEditing!.id}/updates`, { status: iStatus, message: iMsg }), 'Atualização publicada')
			: await form.run(() => post<Incident[]>('/staff/incidents', { title: iTitle, impact: iImpact, status: iStatus, components: iComps, message: iMsg }), 'Incidente publicado');
		if (r) { incidents = r; incOpen = false; }
	}

	// ---- equipe
	let sOpen = $state(false);
	let sEmail = $state('');
	let sName = $state('');
	let sRole = $state('support');
	let sPw = $state('');
	async function addStaff(e: Event) {
		e.preventDefault();
		const r = await form.run(() => post<Staff[]>('/staff/team', { email: sEmail, full_name: sName, role: sRole, password: sPw }), 'Pessoa adicionada');
		if (r) { team = r; sOpen = false; sEmail = ''; sName = ''; sPw = ''; }
	}
	async function toggleStaff(s: Staff) {
		const r = await form.run(() => put<Staff[]>(`/staff/team/${s.id}/active`, { active: !s.active }), s.active ? 'Acesso desativado' : 'Acesso reativado');
		if (r) team = r;
	}
	// detalhe do registro em texto, sem ids nem JSON cru
	function fmtDetail(d: Record<string, unknown> | null): string {
		if (!d) return '';
		const out: string[] = [];
		for (const [k, v] of Object.entries(d)) {
			if (v === null || v === '' || k === 'id' || k === 'staff_id' || k === 'tenant_id') continue;
			if (k === 'until' && typeof v === 'number') out.push(`até ${dateTimeBR(new Date(v * 1000).toISOString())}`);
			else if (k === 'status') out.push(STEP[String(v)] ?? String(v));
			else if (k === 'impact') out.push(IMPACT[String(v)] ?? String(v));
			else if (k === 'enabled') out.push(v === null ? 'regra geral' : v ? 'ligada' : 'desligada');
			else if (k === 'plans' && Array.isArray(v)) { if (v.length) out.push(`planos ${v.map((x) => PLAN[x] ?? x).join(', ')}`); }
			else if (k === 'rollout_pct') { if (v) out.push(`${v}% dos salões`); }
			else if (k === 'active') out.push(v ? 'reativado' : 'desativado');
			else if (k === 'role') out.push(v === 'admin' ? 'Administração' : 'Suporte');
			else if (k === 'ip') out.push(`IP ${v}`);
			else out.push(String(v));
		}
		return out.join(' · ');
	}
	const ACTION: Record<string, string> = {
		'staff.login': 'Entrou no backoffice', 'tenant.viewed': 'Abriu o salão', 'support.session_started': 'Entrou em modo suporte',
		'flag.saved': 'Salvou flag', 'flag.deleted': 'Excluiu flag', 'flag.tenant_set': 'Ajustou flag do salão',
		'incident.created': 'Publicou incidente', 'incident.updated': 'Atualizou incidente', 'staff.saved': 'Salvou pessoa da equipe', 'staff.active': 'Mudou acesso da equipe'
	};
</script>

<svelte:head><title>Backoffice · Mayas Control</title></svelte:head>

{#if me}
	<div class="bo">
		<header class="bo-h">
			<div class="brand"><span class="mark">M</span><div><b>Backoffice</b><span>{me.full_name} · {me.role === 'admin' ? 'Administração' : 'Suporte'}</span></div></div>
			<div class="tabs-wrap"><Seg label="Seções" bind:value={tab} options={[['geral', 'Visão geral'], ['metricas', 'Métricas'], ['suporte', sup?.waiting ? `Suporte (${sup.waiting})` : 'Suporte'], ['saloes', 'Salões'], ['faturas', 'Faturas'], ['mensagens', 'Mensagens'], ['flags', 'Flags'], ['status', 'Status'], ...(me.role === 'admin' ? [['equipe', 'Equipe'] as [Tab, string]] : []), ['registro', 'Registro']]} /></div>
			<button class="btn ghost" onclick={logout}><Icon name="out" />Sair</button>
		</header>

		<main class="bo-b">
			{#if tab === 'geral'}
				{#if ov}
					<div class="kpis">
						<div class="kpi"><span class="cap">Receita mensal recorrente</span><b class="v">{brl(ov.overview.mrr_cents)}</b></div>
						<div class="kpi"><span class="cap">Salões</span><b class="v">{ov.overview.tenants}</b><span class="cap">{ov.overview.signups_30d} novos em 30 dias</span></div>
						<div class="kpi"><span class="cap">Em teste</span><b class="v">{ov.overview.trial}</b></div>
						<div class="kpi"><span class="cap">Em dia</span><b class="v">{ov.overview.active}</b></div>
						<div class="kpi"><span class="cap">Em atraso ou leitura</span><b class="v">{ov.overview.past_due + ov.overview.read_only}</b><span class="cap">{brl(ov.overview.open_invoices_cents)} em aberto</span></div>
						<div class="kpi"><span class="cap">Cancelados</span><b class="v">{ov.overview.cancelled}</b></div>
					</div>
					{#if ov.open_incidents}<div class="banner err" role="status"><Icon name="alert" />{ov.open_incidents} incidente(s) aberto(s) na página de status. <button class="lnk" onclick={() => (tab = 'status')}>Ver</button></div>{/if}
					<h2>Mensagens nas últimas 24 h</h2>
					{@render msgTable(ov.messages_24h)}
					{#if ov.failing.length}<h2>Salões com falha de mensagem</h2>{@render failTable(ov.failing)}{/if}
				{:else}<div class="card skeleton" style="height:160px"></div>{/if}
			{:else if tab === 'metricas'}
				{#if !mt}<div class="card skeleton" style="height:240px"></div>{:else}
					{@const cur = mt.months[mt.months.length - 1]}
					{@const prev = mt.months[mt.months.length - 2]}
					{@const coh = mt.cohorts[mt.cohorts.length - 1]}
					<div class="kpis">
						<div class="kpi"><span class="cap">Receita mensal recorrente</span><b class="v">{brl(cur?.mrr_cents ?? 0)}</b><span class="cap">{cur?.paying ?? 0} pagantes{#if prev && prev.mrr_cents}{' · '}{cur && cur.mrr_cents >= prev.mrr_cents ? '+' : '−'}{pct(Math.abs((cur?.mrr_cents ?? 0) - prev.mrr_cents), prev.mrr_cents)} no mês{/if}</span></div>
						<div class="kpi"><span class="cap">Churn do mês</span><b class="v">{bp(cur?.churn_bp ?? 0)}</b><span class="cap">{cur?.churned ?? 0} cancelaram de {cur?.paying_start ?? 0} · receita {bp(cur?.revenue_churn_bp ?? 0)}</span></div>
						<div class="kpi"><span class="cap">NPS (90 dias)</span><b class="v">{mt.nps.score ?? '—'}</b><span class="cap">{mt.nps.answers} respostas de donos</span></div>
						<div class="kpi"><span class="cap">Ativação neste mês</span><b class="v">{coh && coh.signups ? bp(coh.activation_bp) : '—'}</b><span class="cap">{coh?.activated ?? 0} de {coh?.signups ?? 0} novos com agendamento e comanda</span></div>
					</div>
					<div class="mt-grid">
						<section class="card mt-card">
							<h2>Receita mensal recorrente (12 meses)</h2>
							{#if mt.months.every((m) => m.mrr_cents === 0)}<p class="sec">Nenhum salão pagante ainda.</p>{:else}
								<Bars title="Receita mensal recorrente por mês" bars={mt.months.map((m) => ({ key: m.month, label: mes(m.month), value: m.mrr_cents, tip: `${m.paying} pagantes · ${m.churned} cancelaram` }))} fmt={kmoney} height={180} />
							{/if}
						</section>
						<section class="card mt-card">
							<h2>Uso por módulo (30 dias)</h2>
							<p class="sec mt-sub">Salões que usaram cada módulo, de {mt.active_tenants_30d} salões que usaram o sistema no período.</p>
							{#if mt.active_tenants_30d === 0}<p class="sec">Nenhum salão ativo nos últimos 30 dias.</p>{:else}
								<HBars title="Uso por módulo" rows={mt.modules.filter((m) => m.tenants > 0).map((m) => ({ key: m.module, label: m.name, value: m.tenants, text: `${m.tenants} ${m.tenants === 1 ? 'salão' : 'salões'}`, sub: bp(m.adoption_bp) }))} />
								{@const unused = mt.modules.filter((m) => m.tenants === 0)}
								{#if unused.length}<p class="sec mt-sub">Sem uso: {unused.map((m) => m.name).join(', ')}.</p>{/if}
							{/if}
						</section>
					</div>
					<h2>Ativação por safra de cadastro</h2>
					<div class="card" style="overflow:auto">
						<table class="tbl">
							<thead><tr><th>Mês do cadastro</th><th class="num">Cadastros</th><th class="num">1º agendamento</th><th class="num">1ª comanda</th><th class="num">Ativados</th><th class="num">Dias até a 1ª comanda</th><th class="num">Viraram pagantes</th></tr></thead>
							<tbody>
								{#each [...mt.cohorts].reverse() as c (c.month)}
									<tr style="cursor:default">
										<td>{mes(c.month)}</td><td class="num">{c.signups}</td>
										<td class="num">{c.first_appointment} <span class="cap">{pct(c.first_appointment, c.signups)}</span></td>
										<td class="num">{c.first_order} <span class="cap">{pct(c.first_order, c.signups)}</span></td>
										<td class="num"><b>{c.signups ? bp(c.activation_bp) : '—'}</b></td>
										<td class="num">{c.median_days_to_order ?? '—'}</td>
										<td class="num">{c.paid} <span class="cap">{c.signups ? bp(c.conversion_bp) : ''}</span></td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
					<p class="sec mt-sub">Ativado = fez o primeiro agendamento e faturou a primeira comanda. Dias até a 1ª comanda é a mediana.</p>
					<div class="mt-grid">
						<section class="card mt-card">
							<h2>Churn por mês</h2>
							<table class="tbl">
								<thead><tr><th>Mês</th><th class="num">Pagantes no início</th><th class="num">Cancelaram</th><th class="num">Churn</th><th class="num">Receita perdida</th></tr></thead>
								<tbody>
									{#each [...mt.months].reverse().slice(0, 6) as m (m.month)}
										<tr style="cursor:default"><td>{mes(m.month)}</td><td class="num">{m.paying_start}</td><td class="num">{m.churned}</td><td class="num"><b>{bp(m.churn_bp)}</b></td><td class="num">{brl(m.churned_cents)}</td></tr>
									{/each}
								</tbody>
							</table>
						</section>
						<section class="card mt-card">
							<h2>NPS dos donos</h2>
							{#if mt.nps.answers === 0}<p class="sec">Nenhuma resposta nos últimos 90 dias. A pesquisa aparece para o dono depois de 14 dias de uso.</p>{:else}
								<div class="nps-bar" role="img" aria-label="{mt.nps.promoters} promotores, {mt.nps.passives} neutros, {mt.nps.detractors} detratores">
									<span class="p" style="flex:{mt.nps.promoters}"></span><span class="n" style="flex:{mt.nps.passives}"></span><span class="d" style="flex:{mt.nps.detractors}"></span>
								</div>
								<div class="nps-leg"><span><i class="p"></i>Promotores (9–10) {mt.nps.promoters}</span><span><i class="n"></i>Neutros (7–8) {mt.nps.passives}</span><span><i class="d"></i>Detratores (0–6) {mt.nps.detractors}</span></div>
								<ul class="nps-list">
									{#each mt.nps_comments as c (c.tenant_id + c.created_at)}
										<li><span class="nps-s" class:p={c.score >= 9} class:d={c.score <= 6}>{c.score}</span><div><p>{c.comment}</p><span class="cap">{c.tenant_name} · {dateBR(c.created_at)}</span></div></li>
									{/each}
								</ul>
							{/if}
						</section>
					</div>
				{/if}
			{:else if tab === 'suporte'}
				<div class="row-flex toolbar">
					<Seg label="Situação" bind:value={supStatus} options={[['', 'Em aberto'], ['waiting', 'Esperando'], ['staff', 'Em atendimento'], ['closed', 'Encerradas']]} />
					<button class="btn" onclick={loadSup}><Icon name="refresh" />Atualizar</button>
					<p class="sec" style="margin:0;flex:1">Conversas que a pessoa passou do assistente para a equipe. Você vê a tela e o resumo da conta daquele momento; dados das clientes não vêm junto.</p>
				</div>
				{#if !sup}<div class="card skeleton" style="height:160px"></div>
				{:else if sup.items.length === 0}
					<Empty text={supStatus === 'closed' ? 'Nenhuma conversa encerrada.' : 'Nenhuma conversa esperando a equipe.'} />
				{:else}
					<div class="list card">
						{#each sup.items as r (r.id)}
							{@const st = SUPST[r.status] ?? ['', '']}
							<button class="li sup-li" onclick={() => openSup(r)}>
								<span class="tag"><i style="background:{st[1]}"></i>{st[0]}</span>
								<div class="grow" style="text-align:left;min-width:0"><b>{r.tenant_name}</b> · {r.user_name}<small class="sup-last">{r.last_author === 'staff' ? 'Equipe: ' : ''}{r.last_body ?? ''}</small></div>
								<span class="sec" style="white-space:nowrap">{dateTimeBR(r.last_message_at)}</span>
								<Icon name="r" />
							</button>
						{/each}
					</div>
				{/if}
			{:else if tab === 'saloes'}
				<div class="row-flex toolbar">
					<input class="inp" type="search" placeholder="Nome, endereço ou e-mail do dono" aria-label="Buscar salão" bind:value={tq} onkeydown={(e) => e.key === 'Enter' && loadTenants()} />
					<select class="inp" style="max-width:180px" bind:value={tstatus} onchange={loadTenants} aria-label="Situação">
						<option value="">Todas as situações</option>
						{#each Object.entries(STATUS) as [k, [l]] (k)}<option value={k}>{l}</option>{/each}
					</select>
					<button class="btn" onclick={loadTenants}>Buscar</button>
				</div>
				{#if tenants.length === 0}
					<Empty text="Nenhum salão encontrado." />
				{:else}
					<div class="card" style="overflow:auto">
						<table class="tbl">
							<thead><tr><th>Salão</th><th>Situação</th><th>Plano</th><th class="num">Profissionais</th><th class="num">Agend. 30 d</th><th class="num">Comandas 30 d</th><th>Ativação</th><th>Última atividade</th></tr></thead>
							<tbody>
								{#each tenants as t (t.id)}
									{@const st = STATUS[t.status] ?? ['', '']}
									<tr onclick={() => openTenant(t.id)}>
										<td><b>{t.name}</b><div class="cap">{t.slug} · {t.owner_email ?? '—'}</div></td>
										<td><span class="tag"><i style="background:{st[1]}"></i>{st[0]}</span>{#if t.status === 'trial' && t.trial_ends_at}<div class="cap">até {dateBR(t.trial_ends_at)}</div>{/if}</td>
										<td>{PLAN[t.plan ?? ''] ?? '—'}{#if t.price_cents}<div class="cap">{brl(t.price_cents)}</div>{/if}</td>
										<td class="num">{t.professionals}</td>
										<td class="num">{t.appointments_30d}</td>
										<td class="num">{t.orders_30d}</td>
										<td><span class="cap">{t.first_appointment ? '✓' : '○'} 1º agendamento<br />{t.first_order ? '✓' : '○'} 1ª comanda</span></td>
										<td>{t.last_activity_at ? dateTimeBR(t.last_activity_at) : '—'}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
				{/if}
			{:else if tab === 'faturas'}
				<div class="row-flex toolbar">
					<Seg label="Situação" bind:value={istatus} options={[['open', 'Em aberto'], ['paid', 'Pagas'], ['refunded', 'Reembolsadas'], ['', 'Todas']]} />
					<button class="btn" onclick={loadTab}>Atualizar</button>
				</div>
				{@render invTable(invoices, true)}
			{:else if tab === 'mensagens'}
				{#if msgs}
					<h2>Últimas 24 h</h2>{@render msgTable(msgs.last_24h)}
					<h2>Últimos 7 dias</h2>{@render msgTable(msgs.last_7d)}
					<h2>Salões com mais falhas (7 dias)</h2>
					{#if msgs.failing.length}{@render failTable(msgs.failing)}{:else}<Empty text="Nenhuma falha de envio nos últimos 7 dias." />{/if}
				{/if}
			{:else if tab === 'flags'}
				<div class="row-flex toolbar"><p class="sec" style="margin:0;flex:1">Liberação de recursos: para todos, por plano, por porcentagem de salões ou ajuste em um salão. O ajuste do salão vence.</p>{#if me.role === 'admin'}<button class="btn pri" onclick={() => openFlag(null)}><Icon name="plus" />Nova flag</button>{/if}</div>
				{#if flags.length === 0}
					<Empty text="Nenhuma flag criada." />
				{:else}
					<div class="list card">
						{#each flags as f (f.key)}
							<button class="li" onclick={() => me?.role === 'admin' && openFlag(f)}>
								<div class="grow" style="text-align:left"><code>{f.key}</code>{#if f.description}<small>{f.description}</small>{/if}</div>
								<span class="sec">{f.enabled ? 'Todos' : [f.plans.length ? f.plans.map((p) => PLAN[p] ?? p).join(', ') : '', f.rollout_pct ? `${f.rollout_pct}% dos salões` : ''].filter(Boolean).join(' + ') || 'Desligada'}{f.overrides_on + f.overrides_off ? ` · ${f.overrides_on + f.overrides_off} ajuste(s)` : ''}</span>
							</button>
						{/each}
					</div>
				{/if}
			{:else if tab === 'status'}
				<div class="row-flex toolbar"><p class="sec" style="margin:0;flex:1">O que for publicado aqui aparece em <a href="/status" target="_blank" rel="noopener">/status</a> e como faixa no app de todos os salões.</p><button class="btn pri" onclick={() => openIncident(null)}><Icon name="plus" />Publicar incidente</button></div>
				{#if incidents.length === 0}
					<Empty text="Nenhum incidente nos últimos 90 dias." />
				{:else}
					<div class="list card">
						{#each incidents as i (i.id)}
							<button class="li" onclick={() => openIncident(i)}>
								<span class="tag"><i style="background:{i.resolved_at ? 'var(--st-conf)' : i.impact === 'major' ? 'var(--st-canc)' : i.impact === 'maintenance' ? 'var(--st-nc)' : 'var(--st-agu)'}"></i>{i.resolved_at ? 'Resolvido' : STEP[i.status]}</span>
								<div class="grow" style="text-align:left">{i.title}<small>{IMPACT[i.impact]} · {i.components.map((c) => COMPONENTS.find(([k]) => k === c)?.[1] ?? c).join(', ')} · {dateTimeBR(i.started_at)}</small></div>
								<Icon name="r" />
							</button>
						{/each}
					</div>
				{/if}
			{:else if tab === 'equipe'}
				<div class="row-flex toolbar"><p class="sec" style="margin:0;flex:1">Quem da Mayas entra no backoffice. Suporte vê os salões e entra com autorização do dono; administração também mexe em flags e na equipe.</p><button class="btn pri" onclick={() => (sOpen = true)}><Icon name="plus" />Adicionar pessoa</button></div>
				<div class="list card">
					{#each team as s (s.id)}
						<div class="li" class:off={!s.active}>
							<div class="grow">{s.full_name}<small>{s.email} · {s.role === 'admin' ? 'Administração' : 'Suporte'} · {s.last_login_at ? `último acesso ${dateTimeBR(s.last_login_at)}` : 'nunca entrou'}</small></div>
							{#if s.id !== me.id}<button class="btn {s.active ? 'danger' : ''}" onclick={() => toggleStaff(s)} disabled={form.busy}>{s.active ? 'Desativar' : 'Reativar'}</button>{/if}
						</div>
					{/each}
				</div>
			{:else if tab === 'registro'}
				{@render evTable(log, true)}
			{/if}
		</main>
	</div>
{/if}

{#snippet msgTable(rows: MsgH[])}
	{#if rows.length === 0}
		<Empty text="Nenhuma mensagem no período." />
	{:else}
		<div class="card" style="overflow:auto">
			<table class="tbl"><thead><tr><th>Canal</th><th class="num">Total</th><th class="num">Enviadas</th><th class="num">Entregues</th><th class="num">Na fila</th><th class="num">Falharam</th><th class="num">Taxa de falha</th><th class="num">Simuladas</th></tr></thead>
				<tbody>{#each rows as m (m.channel)}<tr style="cursor:default"><td>{CH[m.channel] ?? m.channel}</td><td class="num">{m.total}</td><td class="num">{m.sent}</td><td class="num">{m.delivered}</td><td class="num">{m.queued}</td><td class="num">{m.failed}</td><td class="num">{pct(m.failed, m.total)}</td><td class="num">{m.simulated}</td></tr>{/each}</tbody>
			</table>
		</div>
	{/if}
{/snippet}

{#snippet failTable(rows: Failing[])}
	<div class="card" style="overflow:auto">
		<table class="tbl"><thead><tr><th>Salão</th><th class="num">Falhas</th><th class="num">Total</th><th>Último erro</th></tr></thead>
			<tbody>{#each rows as f (f.tenant_id)}<tr onclick={() => openTenant(f.tenant_id)}><td>{f.tenant_name}</td><td class="num">{f.failed}</td><td class="num">{f.total}</td><td class="cap">{f.last_error ?? '—'}</td></tr>{/each}</tbody>
		</table>
	</div>
{/snippet}

{#snippet invTable(rows: InvoiceRow[], withTenant: boolean)}
	{#if rows.length === 0}
		<Empty text="Nenhuma fatura com esse filtro." />
	{:else}
		<div class="card" style="overflow:auto">
			<table class="tbl"><thead><tr><th>Vencimento</th>{#if withTenant}<th>Salão</th>{/if}<th>Tipo</th><th>Situação</th><th class="num">Valor</th></tr></thead>
				<tbody>{#each rows as i (i.id)}<tr onclick={() => withTenant && openTenant(i.tenant_id)}><td>{dateBR(i.due_on)}</td>{#if withTenant}<td>{i.tenant_name}</td>{/if}<td>{i.kind === 'upgrade' ? 'Troca de plano' : i.kind === 'reactivation' ? 'Reativação' : 'Mensalidade'} {PLAN[i.plan] ?? i.plan}</td><td>{INV[i.status] ?? i.status}{#if i.paid_at}<div class="cap">{dateBR(i.paid_at)}{i.method ? ` · ${i.method}` : ''}</div>{/if}</td><td class="num">{brl(i.amount_cents)}{#if i.refunded_cents}<div class="cap">−{brl(i.refunded_cents)}</div>{/if}</td></tr>{/each}</tbody>
			</table>
		</div>
	{/if}
{/snippet}

{#snippet evTable(rows: Ev[], withTenant: boolean)}
	{#if rows.length === 0}
		<Empty text="Nada registrado ainda." />
	{:else}
		<div class="card" style="overflow:auto">
			<table class="tbl"><thead><tr><th>Quando</th><th>Quem</th><th>O quê</th>{#if withTenant}<th>Salão</th>{/if}</tr></thead>
				<tbody>{#each rows as e (e.id)}<tr style="cursor:default"><td>{dateTimeBR(e.occurred_at)}</td><td>{e.staff_name ?? '—'}</td><td>{ACTION[e.action] ?? e.action}{#if fmtDetail(e.detail)}<div class="cap">{fmtDetail(e.detail)}</div>{/if}</td>{#if withTenant}<td>{e.tenant_name ?? '—'}</td>{/if}</tr>{/each}</tbody>
			</table>
		</div>
	{/if}
{/snippet}

<Inspector bind:open={sdOpen} title={sd ? sd.tenant.name : 'Conversa'} subtitle={sd ? `${(SUPST[sd.conversation.status] ?? [''])[0]} · ${sd.tenant.owner_email ?? ''}` : ''}>
	{#if sd}
		<div class="kv sup-kv">
			{#each FACTS as [k, l] (k)}<div><span class="cap">{l}</span><b>{fact(k, sd.conversation.context[k])}</b></div>{/each}
		</div>
		{#if Array.isArray(sd.conversation.context.onboarding_pending) && sd.conversation.context.onboarding_pending.length}
			<p class="sec" style="margin:0;font-size:13px">Primeiros passos pendentes: {(sd.conversation.context.onboarding_pending as string[]).join(', ')}.</p>
		{/if}
		<div class="sup-thread">
			{#each sd.messages as m (m.id)}
				{#if m.author === 'system'}<p class="sup-sys">{m.body}</p>
				{:else}
					<div class="sup-b" class:u={m.author === 'user'} class:s={m.author === 'staff'}>
						<span class="cap">{m.author === 'user' ? 'Salão' : m.author === 'assistant' ? 'Assistente' : m.staff_name} · {dateTimeBR(m.created_at)}</span>
						<p>{m.body}</p>
					</div>
				{/if}
			{/each}
		</div>
	{/if}
	{#snippet footer()}
		{#if sd && sd.conversation.status !== 'closed'}
			<div style="display:grid;gap:8px;width:100%">
				<textarea class="inp" rows="3" maxlength="2000" placeholder="Responder ao salão…" aria-label="Resposta" bind:value={reply} style="margin:0"></textarea>
				<div class="row-flex" style="gap:8px">
					<button class="btn" onclick={closeSup}>Encerrar</button>
					<span class="sp"></span>
					<button class="btn pri" disabled={!reply.trim()} onclick={sendReply}><Icon name="send" />Responder</button>
				</div>
			</div>
		{/if}
	{/snippet}
</Inspector>

<Inspector bind:open={detailOpen} title={detail?.tenant.name ?? 'Salão'} subtitle={detail ? `${detail.tenant.slug} · ${detail.tenant.owner_email ?? ''}` : ''}>
	{#if detail}
		{@const st = STATUS[detail.tenant.status] ?? ['', '']}
		<div style="display:grid;gap:16px">
			<div class="row-flex" style="gap:8px;flex-wrap:wrap"><span class="tag"><i style="background:{st[1]}"></i>{st[0]}</span><span class="tag">{PLAN[detail.tenant.plan ?? ''] ?? '—'}{detail.tenant.price_cents ? ` · ${brl(detail.tenant.price_cents)}` : ''}</span><span class="tag">Desde {dateBR(detail.tenant.created_at)}</span></div>
			<div class="kv">
				<div><span class="cap">Clientes</span><b>{detail.usage.clients}</b></div>
				<div><span class="cap">Usuários</span><b>{detail.usage.users}</b></div>
				<div><span class="cap">Agend. 30 d</span><b>{detail.usage.appointments_30d}</b></div>
				<div><span class="cap">Reservas online</span><b>{detail.usage.online_bookings_30d}</b></div>
				<div><span class="cap">Comandas 30 d</span><b>{detail.usage.orders_30d}</b></div>
				<div><span class="cap">Vendas 30 d</span><b>{brl(detail.usage.sales_30d_cents)}</b></div>
				<div><span class="cap">Mensagens</span><b>{detail.usage.messages_30d}</b></div>
				<div><span class="cap">Falhas de envio</span><b>{detail.usage.messages_failed_30d}</b></div>
				<div><span class="cap">Webhooks/chaves</span><b>{detail.usage.webhooks} / {detail.usage.api_keys}</b></div>
			</div>
			<section style="display:grid;gap:8px">
				<div class="hl" style="font-size:15px">Acesso de suporte</div>
				{#if detail.support_until}
					<p class="sec">O dono autorizou até {dateTimeBR(detail.support_until)}.</p>
					<div><button class="btn pri" onclick={supportSession} disabled={form.busy}><Icon name="shield" />Entrar em modo suporte</button></div>
				{:else}
					<p class="sec">Sem autorização. Peça ao dono para autorizar em Configurações › Senha e aparelhos.</p>
				{/if}
			</section>
			{#if detail.flags.length}
				<section style="display:grid;gap:8px">
					<div class="hl" style="font-size:15px">Flags</div>
					{#each detail.flags as f (f.key)}
						<div class="row-flex flag-row">
							<div class="grow"><code>{f.key}</code> <span class="tag"><i style="background:{f.on ? 'var(--st-conf)' : 'var(--st-fat)'}"></i>{f.on ? 'Ligada' : 'Desligada'}</span></div>
							{#if me?.role === 'admin'}
								<select class="inp" style="max-width:150px" value={f.tenant_override === null ? '' : String(f.tenant_override)} onchange={(e) => { const v = (e.currentTarget as HTMLSelectElement).value; setOverride(f, v === '' ? null : v === 'true'); }} aria-label="Ajuste de {f.key}">
									<option value="">Regra geral</option><option value="true">Forçar ligada</option><option value="false">Forçar desligada</option>
								</select>
							{/if}
						</div>
					{/each}
				</section>
			{/if}
			<section style="display:grid;gap:8px"><div class="hl" style="font-size:15px">Faturas</div>{@render invTable(detail.invoices, false)}</section>
			<section style="display:grid;gap:8px"><div class="hl" style="font-size:15px">Registro da equipe neste salão</div>{@render evTable(detail.log, false)}</section>
		</div>
	{/if}
</Inspector>

<Inspector bind:open={flagOpen} title={fEditing ? 'Flag' : 'Nova flag'}>
	<form id="flag-f" style="display:grid;gap:14px" onsubmit={saveFlag}>
		<Field label="Chave" id="f_key" error={form.errors.key} help="Ex.: agenda.nova. Não muda depois de criada."><input class="inp" id="f_key" required disabled={fEditing} bind:value={fKey} /></Field>
		<Field label="Descrição" id="f_desc"><input class="inp" id="f_desc" bind:value={fDesc} /></Field>
		<label class="sw-row"><span>Ligada para todos</span><input type="checkbox" class="sw" bind:checked={fOn} /></label>
		<fieldset class="plain"><legend class="cap">Ligada nos planos</legend>
			{#each Object.entries(PLAN) as [k, l] (k)}<label class="check"><input type="checkbox" checked={fPlans.includes(k)} onchange={() => (fPlans = fPlans.includes(k) ? fPlans.filter((x) => x !== k) : [...fPlans, k])} /> {l}</label>{/each}
		</fieldset>
		<Field label="Liberação gradual (% dos salões)" id="f_pct" error={form.errors.rollout_pct} help="Os mesmos salões continuam com o recurso quando a porcentagem sobe."><input class="inp" id="f_pct" type="number" min="0" max="100" bind:value={fPct} /></Field>
	</form>
	{#snippet footer()}
		{#if fEditing}<button class="btn danger" onclick={removeFlag} disabled={form.busy}>Excluir</button>{/if}
		<button class="btn pri" form="flag-f" disabled={form.busy}>Salvar</button>
	{/snippet}
</Inspector>

<Inspector bind:open={incOpen} title={incEditing ? incEditing.title : 'Publicar incidente'} subtitle={incEditing ? `${IMPACT[incEditing.impact]} · desde ${dateTimeBR(incEditing.started_at)}` : ''}>
	<div style="display:grid;gap:14px">
		{#if incEditing}
			<ol class="tl">{#each incEditing.updates as u (u.id)}<li><b>{STEP[u.status] ?? u.status}</b> · <span class="cap">{dateTimeBR(u.created_at)}</span><p>{u.message}</p></li>{/each}</ol>
		{/if}
		{#if !incEditing?.resolved_at}
			<form id="inc-f" style="display:grid;gap:14px" onsubmit={saveIncident}>
				{#if !incEditing}
					<Field label="Título" id="i_title" error={form.errors.title}><input class="inp" id="i_title" maxlength="120" required bind:value={iTitle} placeholder="Ex.: Lentidão no envio de WhatsApp" /></Field>
					<Field label="Impacto" id="i_imp" error={form.errors.impact}><Seg label="Impacto" bind:value={iImpact} options={[['minor', 'Instabilidade'], ['major', 'Fora do ar'], ['maintenance', 'Manutenção']]} /></Field>
					<fieldset class="plain"><legend class="cap">Partes afetadas {#if form.errors.components}<span style="color:var(--danger)">· {form.errors.components}</span>{/if}</legend>
						{#each COMPONENTS as [k, l] (k)}<label class="check"><input type="checkbox" checked={iComps.includes(k)} onchange={() => (iComps = iComps.includes(k) ? iComps.filter((x) => x !== k) : [...iComps, k])} /> {l}</label>{/each}
					</fieldset>
				{/if}
				<Field label="Situação" id="i_st"><select class="inp" id="i_st" bind:value={iStatus}>{#each Object.entries(STEP) as [k, l] (k)}<option value={k}>{l}</option>{/each}</select></Field>
				<Field label="Mensagem para os salões" id="i_msg" error={form.errors.message}><textarea class="inp" id="i_msg" rows="3" required bind:value={iMsg}></textarea></Field>
			</form>
		{/if}
	</div>
	{#snippet footer()}
		{#if !incEditing?.resolved_at}<button class="btn pri" form="inc-f" disabled={form.busy}>{incEditing ? 'Publicar atualização' : 'Publicar'}</button>{/if}
	{/snippet}
</Inspector>

<Inspector bind:open={sOpen} title="Adicionar pessoa da equipe">
	<form id="st-f" style="display:grid;gap:14px" onsubmit={addStaff}>
		<Field label="Nome" id="s_name" error={form.errors.full_name}><input class="inp" id="s_name" required bind:value={sName} /></Field>
		<Field label="E-mail" id="s_email" error={form.errors.email}><input class="inp" id="s_email" type="email" required bind:value={sEmail} /></Field>
		<Field label="Papel" id="s_role"><Seg label="Papel" bind:value={sRole} options={[['support', 'Suporte'], ['admin', 'Administração']]} /></Field>
		<Field label="Senha inicial" id="s_pw" error={form.errors.password} help="Pelo menos 12 caracteres. Passe por um canal seguro."><input class="inp" id="s_pw" type="password" autocomplete="new-password" required bind:value={sPw} /></Field>
	</form>
	{#snippet footer()}<button class="btn pri" form="st-f" disabled={form.busy}>Adicionar</button>{/snippet}
</Inspector>

<style>
	.bo { min-height: 100vh; background: var(--bg); }
	.bo-h { position: sticky; top: 0; z-index: 5; display: flex; align-items: center; gap: 16px; padding: 10px 20px; background: var(--surface); border-bottom: 1px solid var(--sep); flex-wrap: wrap; }
	.bo-h .brand { padding: 0; }
	.brand div { display: grid; }
	.brand div span { font-size: 12px; color: var(--text2); }
	.tabs-wrap { flex: 1; overflow-x: auto; }
	.bo-b { padding: 24px; max-width: 1280px; margin: 0 auto; display: grid; gap: 14px; }
	h2 { font-size: 16px; margin: 10px 0 0; }
	.toolbar { gap: 8px; align-items: center; flex-wrap: wrap; }
	.toolbar .inp[type='search'] { max-width: 340px; }
	button.li { width: 100%; border: 0; background: none; font: inherit; color: inherit; cursor: pointer; }
	.li.off { opacity: 0.55; }
	.flag-row { gap: 8px; align-items: center; }
	.kv { grid-template-columns: repeat(3, minmax(0, 1fr)); }
	.plain { border: 0; padding: 0; margin: 0; display: grid; gap: 6px; }
	.tl { margin: 0; padding-left: 18px; display: grid; gap: 10px; }
	.tl p { margin: 2px 0 0; font-size: 14px; }
	.sup-li { align-items: center; gap: 12px; }
	.sup-li .tag { flex: none; min-width: 148px; }
	.sup-last { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.sup-kv { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px 12px; }
	.sup-kv div { display: grid; gap: 1px; font-size: 14px; }
	.sup-thread { display: flex; flex-direction: column; gap: 8px; margin-top: 4px; }
	.sup-b { display: grid; gap: 2px; padding: 8px 10px; border-radius: 10px; background: var(--fill2); max-width: 92%; align-self: flex-start; }
	.sup-b.u { align-self: flex-end; background: color-mix(in srgb, var(--accent) 14%, var(--surface)); }
	.sup-b.s { box-shadow: 0 0 0 1px var(--accent); background: var(--surface); }
	.sup-b p { margin: 0; white-space: pre-wrap; font-size: 14px; line-height: 1.4; }
	.sup-sys { align-self: center; font-size: 12px; color: var(--text2); margin: 2px 0; text-align: center; }
	.mt-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(420px, 1fr)); gap: 14px; align-items: start; }
	.mt-card { padding: 16px; display: grid; gap: 10px; align-content: start; }
	.mt-card h2 { margin: 0; }
	.mt-sub { margin: 0; font-size: 13px; }
	.nps-bar { display: flex; gap: 2px; height: 10px; border-radius: 5px; overflow: hidden; }
	.nps-bar span { min-width: 0; }
	.p { background: var(--st-conf); }
	.n { background: var(--fill2); }
	.d { background: var(--st-canc); }
	.nps-leg { display: flex; flex-wrap: wrap; gap: 14px; font-size: 13px; color: var(--text2); }
	.nps-leg i { display: inline-block; width: 8px; height: 8px; border-radius: 50%; margin-right: 6px; }
	.nps-list { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; max-height: 360px; overflow: auto; }
	.nps-list li { display: flex; gap: 10px; align-items: flex-start; }
	.nps-list p { margin: 0 0 2px; font-size: 14px; line-height: 1.4; }
	.nps-s { flex: none; width: 28px; height: 28px; border-radius: 50%; display: grid; place-items: center; font-size: 13px; font-weight: 600; background: var(--fill2); color: var(--text); }
	.nps-s.p { box-shadow: inset 0 0 0 2px var(--st-conf); }
	.nps-s.d { box-shadow: inset 0 0 0 2px var(--st-canc); }
</style>
