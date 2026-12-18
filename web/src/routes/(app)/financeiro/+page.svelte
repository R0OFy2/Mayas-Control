<script lang="ts">
	// Financeiro (seção 5.6): contas a receber e a pagar, extrato, saldos,
	// lançamentos com recorrência, vales, transferências, baixa e conferência.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { ApiError, del, get, post, qs } from '#lib/api/client.ts';
	import type { Account, Entry, FinCategory, FinOverview, PaymentMethod, Professional } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateBR, downloadCsv } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import EntryForm, { blankEntry, type EntryDraft } from '#lib/finance/EntryForm.svelte';
	import ReconcileView from '#lib/finance/ReconcileView.svelte';
	import DreView from '#lib/finance/DreView.svelte';
	import FlowView from '#lib/finance/FlowView.svelte';
	import InvoicesView from '#lib/finance/InvoicesView.svelte';

	type View = 'receber' | 'pagar' | 'extrato' | 'conciliacao' | 'resultado' | 'fluxo' | 'notas';
	const EXTRA = new Set<View>(['conciliacao', 'resultado', 'fluxo', 'notas']);
	type St = 'open' | 'overdue' | 'settled' | 'all';
	const sp = page.url.searchParams;
	let view = $state<View>((sp.get('visao') as View) || 'receber');
	let st = $state<St>((sp.get('situacao') as St) || 'open');
	let month = $state(sp.get('mes') || '');
	let cat = $state('');
	let q = $state('');

	let ov = $state<FinOverview | null>(null);
	let list = $state<Entry[] | null>(null);
	let failed = $state(false);
	let categories = $state<FinCategory[]>([]);
	let methods = $state<PaymentMethod[]>([]);
	let pros = $state<Professional[]>([]);

	let insp = $state<'new' | 'edit' | 'view' | 'settle' | 'transfer' | null>(null);
	let draft = $state<EntryDraft>(blankEntry('out', ''));
	let cur = $state<Entry | null>(null);
	let busy = $state(false);

	const MONTHS = ['janeiro', 'fevereiro', 'março', 'abril', 'maio', 'junho', 'julho', 'agosto', 'setembro', 'outubro', 'novembro', 'dezembro'];
	const today = $derived(ov?.today ?? '');
	const range = $derived.by(() => {
		if (!month) return null;
		const [y, m] = month.split('-').map(Number) as [number, number];
		const last = new Date(Date.UTC(y, m, 0)).getUTCDate();
		return { from: `${month}-01`, to: `${month}-${String(last).padStart(2, '0')}`, label: `${MONTHS[m - 1]} de ${y}` };
	});
	function shift(n: number) {
		const [y, m] = month.split('-').map(Number) as [number, number];
		const d = new Date(Date.UTC(y, m - 1 + n, 1));
		month = `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, '0')}`;
	}

	let seq = 0;
	async function load() {
		const my = ++seq;
		try {
			const o = await get<FinOverview>(`/finance/summary${qs({ from: range?.from, to: range?.to })}`);
			if (my !== seq) return;
			ov = o;
			if (!month) {
				month = o.today.slice(0, 7);
				return; // o efeito recarrega com o mês
			}
			if (EXTRA.has(view)) return; // as visões novas carregam os próprios dados
			const f =
				view === 'extrato'
					? { status: 'settled', date_field: 'settled', from: range?.from, to: range?.to }
					: {
							direction: view === 'receber' ? 'in' : 'out',
							status: st === 'all' ? null : st,
							// Vencidos ignoram o mês: mostram tudo o que passou.
							from: st === 'overdue' ? null : range?.from,
							to: st === 'overdue' ? null : range?.to
						};
			const l = await get<Entry[]>(`/finance/entries${qs({ ...f, category_id: cat || null, q: q.trim() || null })}`);
			if (my !== seq) return;
			list = l;
			failed = false;
		} catch {
			if (my === seq) failed = true;
		}
	}
	$effect(() => {
		void view;
		void st;
		void month;
		void cat;
		const t = setTimeout(load, q ? 250 : 0);
		void q;
		return () => clearTimeout(t);
	});
	$effect(() => {
		const u = new URL(page.url.href);
		u.searchParams.set('visao', view);
		u.searchParams.set('situacao', st);
		if (month) u.searchParams.set('mes', month);
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
	$effect(() => {
		get<FinCategory[]>('/finance/categories').then((c) => (categories = c)).catch(() => {});
		get<PaymentMethod[]>('/finance/payment-methods').then((m) => (methods = m)).catch(() => {});
		get<Professional[]>('/team/professionals').then((p) => (pros = p)).catch(() => {});
	});

	const isExtra = $derived(EXTRA.has(view));
	// Conciliação, resultado, fluxo e notas mostram o salão inteiro: só para quem vê tudo do financeiro.
	const views = $derived<[View, string][]>([
		['receber', 'A receber'], ['pagar', 'A pagar'], ['extrato', 'Extrato'],
		...(session.can('finance', 'view_all') ? ([['conciliacao', 'Conciliação'], ['resultado', 'Resultado'], ['fluxo', 'Fluxo de caixa'], ['notas', 'Notas fiscais']] as [View, string][]) : [])
	]);
	const accounts = $derived<Account[]>(ov?.accounts ?? []);
	const balance = $derived(accounts.filter((a) => a.active).reduce((s, a) => s + a.balance_cents, 0));
	const total = $derived(list?.reduce((s, e) => s + (view === 'extrato' && e.direction === 'out' ? -e.net_cents : e.net_cents), 0) ?? 0);
	const overdue = (e: Entry) => e.status === 'open' && e.due_on < today;

	function openNew() {
		draft = blankEntry(view === 'receber' ? 'in' : 'out', today);
		cur = null;
		insp = 'new';
	}
	function openEntry(e: Entry) {
		cur = e;
		if (e.order_id || e.transfer_id || e.kind === 'supply' || e.kind === 'bleed' || e.status === 'cancelled') {
			insp = 'view';
			return;
		}
		draft = {
			id: e.id, version: e.version, kind: e.kind === 'advance' ? 'advance' : e.kind === 'adjust' ? 'adjust' : 'entry', direction: e.direction,
			description: e.description, category_id: e.category_id ?? '', account_id: e.account_id ?? '', method_id: e.method_id ?? '',
			gross_cents: e.gross_cents, fee_cents: e.fee_cents, due_on: e.due_on, competence_on: e.competence_on, paid: e.status === 'settled',
			settled_on: e.settled_on ?? today, counterparty: e.counterparty, notes: e.notes, document: e.document,
			professional_id: e.professional_id ?? '', repeat: false, frequency: 'monthly', count: 12, recurrence_id: e.recurrence_id
		};
		insp = 'edit';
	}
	function saved(es: Entry[]) {
		insp = null;
		load();
		if (es[0] && !es[0].due_on.startsWith(month) && view !== 'extrato') {
			toasts.show(`Vencimento em ${dateBR(es[0].due_on)}: está em outro mês`, () => {
				month = es[0]!.due_on.slice(0, 7);
			});
		}
	}

	// ---- baixa ----
	let settle = $state({ on: '', account: '', fee: 0 });
	let settleErr = $state('');
	function openSettle(e: Entry) {
		cur = e;
		settle = { on: today, account: e.account_id ?? accounts.find((a) => a.kind === 'bank')?.id ?? '', fee: e.fee_cents };
		settleErr = '';
		insp = 'settle';
	}
	async function doSettle() {
		if (!cur) return;
		const e = cur;
		busy = true;
		settleErr = '';
		try {
			await post<Entry>(`/finance/entries/${e.id}/settle`, { settled_on: settle.on, account_id: settle.account || null, fee_cents: settle.fee });
			toasts.show(`${e.description} ${e.direction === 'in' ? 'recebido' : 'pago'}`, async () => {
				await post(`/finance/entries/${e.id}/unsettle`, {}).catch((x) => toasts.error(x));
				load();
			});
			insp = null;
			load();
		} catch (x) {
			settleErr = x instanceof ApiError ? x.message : 'Não foi possível dar baixa.';
		} finally {
			busy = false;
		}
	}
	async function act(fn: () => Promise<unknown>, ok: string) {
		busy = true;
		try {
			await fn();
			toasts.show(ok);
			insp = null;
			load();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = false;
		}
	}
	async function cancelEntry(e: Entry) {
		let scope = '';
		if (e.recurrence_id) {
			const all = await dialog.confirm('Cancelar também os próximos?', 'Este lançamento faz parte de uma série.', 'Este e os próximos', true);
			scope = all ? '?scope=following' : '';
		} else if (!(await dialog.confirm(`Cancelar "${e.description}"?`, 'O lançamento fica no histórico como cancelado.', 'Cancelar lançamento'))) return;
		act(() => del(`/finance/entries/${e.id}${scope}`), 'Lançamento cancelado');
	}

	// ---- transferência ----
	let tr = $state({ from: '', to: '', amount: 0, on: '', description: '' });
	let trErr = $state('');
	function openTransfer() {
		tr = { from: accounts.find((a) => a.kind === 'bank')?.id ?? '', to: accounts.find((a) => a.kind === 'cash')?.id ?? '', amount: 0, on: today, description: '' };
		trErr = '';
		insp = 'transfer';
	}
	async function doTransfer() {
		busy = true;
		trErr = '';
		try {
			await post('/finance/transfers', { from_account_id: tr.from, to_account_id: tr.to, amount_cents: tr.amount, on: tr.on, description: tr.description });
			toasts.show(`Transferência de ${brl(tr.amount)} registrada`);
			insp = null;
			load();
		} catch (x) {
			trErr = x instanceof ApiError ? x.message : 'Não foi possível transferir.';
		} finally {
			busy = false;
		}
	}

	function exportCsv() {
		if (!list) return;
		downloadCsv(`financeiro-${view}-${month}.csv`, [
			['Vencimento', 'Competência', 'Pagamento', 'Tipo', 'Descrição', 'Favorecido', 'Categoria', 'Conta', 'Forma', 'Bruto', 'Taxa', 'Líquido', 'Situação', 'Documento'],
			...list.map((e) => [
				e.due_on, e.competence_on, e.settled_on, e.direction === 'in' ? 'Receita' : 'Despesa', e.description, e.counterparty || e.client_name || e.professional_name,
				e.category_name, e.account_name, e.method_name, (e.gross_cents / 100).toFixed(2), (e.fee_cents / 100).toFixed(2), (e.net_cents / 100).toFixed(2),
				e.status, e.document
			])
		]);
	}
	const KIND: Record<string, string> = { sale: 'Comanda', advance: 'Vale', transfer: 'Transferência', supply: 'Suprimento', bleed: 'Sangria', adjust: 'Organizacional', entry: '' };
</script>

<Page title="Financeiro" subtitle={range ? `Período: ${range.label}` : ''}>
	{#snippet actions()}
		<span class="sp"></span>
		<Seg label="Visão" bind:value={view} options={views} />
		{#if session.can('finance', 'create') && !isExtra}
			<button class="btn" onclick={openTransfer}><Icon name="repeat" />Transferir</button>
			<button class="btn pri" onclick={openNew}><Icon name="plus" />Novo lançamento</button>
		{/if}
	{/snippet}
	{#snippet hero()}
		{#if range && view !== 'fluxo'}
			<div class="row-flex" style="gap:4px">
				<button class="btn icon" onclick={() => shift(-1)} aria-label="Mês anterior"><Icon name="l" /></button>
				<span style="min-width:150px;text-align:center;font-weight:600">{range.label}</span>
				<button class="btn icon" onclick={() => shift(1)} aria-label="Próximo mês"><Icon name="r" /></button>
			</div>
		{/if}
	{/snippet}

	{#if isExtra}
		{#if !range}
			<div class="skeleton" style="height:300px"></div>
		{:else if view === 'conciliacao'}
			<ReconcileView from={range.from} to={range.to} />
		{:else if view === 'resultado'}
			<DreView from={range.from} to={range.to} label={range.label} />
		{:else if view === 'fluxo'}
			<FlowView />
		{:else}
			<InvoicesView from={range.from} to={range.to} label={range.label} />
		{/if}
	{:else if failed}
		<Empty text="Não foi possível carregar o financeiro. Verifique a conexão.">
			<button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button>
		</Empty>
	{:else if !ov}
		<div class="kpis"><div class="skeleton" style="height:80px"></div><div class="skeleton" style="height:80px"></div><div class="skeleton" style="height:80px"></div></div>
	{:else}
		{@const s = ov.summary}
		<div class="kpis">
			<div class="kpi"><span class="cap">Saldo nas contas</span><span class="v" class:neg={balance < 0}>{brl(balance)}</span><small>{accounts.filter((a) => a.active).map((a) => `${a.name} ${brl(a.balance_cents)}`).join(' · ')}</small></div>
			<button class="kpi" onclick={() => { view = 'receber'; st = 'open'; month = today.slice(0, 7); }}><span class="cap">A receber hoje</span><span class="v">{brl(s.receivable_today_cents)}</span><small>Recebido no mês {brl(s.period_in_cents)}</small></button>
			<button class="kpi" onclick={() => { view = 'pagar'; st = 'open'; month = today.slice(0, 7); }}><span class="cap">A pagar hoje</span><span class="v">{brl(s.payable_today_cents)}</span><small>Pago no mês {brl(s.period_out_cents)}</small></button>
			<button class="kpi" class:alert={s.overdue_count > 0} aria-pressed={st === 'overdue'} onclick={() => { if (view === 'extrato') view = 'pagar'; st = 'overdue'; }}>
				<span class="cap">Vencidos</span><span class="v">{s.overdue_count}</span>
				<small>A receber {brl(s.overdue_receivable_cents)} · a pagar {brl(s.overdue_payable_cents)}</small>
			</button>
		</div>

		<div class="fin-bar">
			{#if view !== 'extrato'}
				<Seg label="Situação" bind:value={st} options={[['open', 'Em aberto'], ['overdue', 'Vencidos'], ['settled', view === 'receber' ? 'Recebidos' : 'Pagos'], ['all', 'Todos']]} />
			{/if}
			<select class="inp" bind:value={cat} aria-label="Categoria">
				<option value="">Todas as categorias</option>
				{#each categories.filter((c) => view === 'extrato' || c.direction === (view === 'receber' ? 'in' : 'out')) as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
			</select>
			<input class="inp grow" type="search" placeholder="Buscar descrição, favorecido, cliente ou documento" bind:value={q} aria-label="Buscar" />
			<button class="btn" onclick={exportCsv} disabled={!list?.length}><Icon name="down" />Exportar</button>
		</div>

		{#if !list}
			<div class="skeleton" style="height:300px"></div>
		{:else if !list.length}
			<Empty text={view === 'extrato' ? 'Nada pago ou recebido neste mês.' : st === 'overdue' ? 'Nenhum lançamento vencido. Tudo em dia.' : `Nada ${view === 'receber' ? 'a receber' : 'a pagar'} com esses filtros.`}>
				{#if session.can('finance', 'create') && view !== 'extrato'}<button class="btn pri" onclick={openNew}><Icon name="plus" />Novo lançamento</button>{/if}
			</Empty>
		{:else}
			<table class="tbl">
				<thead>
					<tr>
						<th>{view === 'extrato' ? 'Data' : 'Vencimento'}</th>
						<th>Descrição</th>
						<th class="opt">Categoria</th>
						<th class="opt">Conta</th>
						<th class="num">Valor</th>
						<th>Situação</th>
						<th></th>
					</tr>
				</thead>
				<tbody>
					{#each list as e (e.id)}
						<tr onclick={() => openEntry(e)} class:off={e.status === 'cancelled'}>
							<td class="num" style="text-align:left">{dateBR(view === 'extrato' ? e.settled_on : e.due_on)}</td>
							<td>
								{e.description}
								<div class="sec" style="font-size:12px">
									{[KIND[e.kind], e.counterparty || e.client_name || e.professional_name, e.installments > 1 && !e.order_id ? `${e.installment}/${e.installments}` : '', e.document].filter(Boolean).join(' · ')}
								</div>
							</td>
							<td class="opt">{e.category_name ?? '—'}</td>
							<td class="opt">{e.account_name ?? '—'}{#if e.method_name}<div class="sec" style="font-size:12px">{e.method_name}</div>{/if}</td>
							<td class="num money" class:neg={view === 'extrato' && e.direction === 'out'}>
								{view === 'extrato' && e.direction === 'out' ? '− ' : ''}{brl(e.net_cents)}
								{#if e.fee_cents}<div class="sec" style="font-size:12px">bruto {brl(e.gross_cents)}</div>{/if}
							</td>
							<td>
								{#if e.status === 'settled'}
									<span class="tag"><i style="background:var(--st-fat)"></i>{e.direction === 'in' ? 'Recebido' : 'Pago'} {dateBR(e.settled_on).slice(0, 5)}</span>
									{#if e.checked_at}<span class="tag" title="Conferido"><Icon name="check" /></span>{/if}
								{:else if e.status === 'cancelled'}
									<span class="tag"><i style="background:var(--st-canc)"></i>Cancelado</span>
								{:else if overdue(e)}
									<span class="tag"><i style="background:var(--danger)"></i>Vencido</span>
								{:else}
									<span class="tag"><i style="background:var(--st-agu)"></i>Em aberto</span>
								{/if}
							</td>
							<td class="num" onclick={(ev) => ev.stopPropagation()}>
								{#if e.status === 'open' && session.can('finance', 'edit')}
									<button class="btn" onclick={() => openSettle(e)}>{e.direction === 'in' ? 'Receber' : 'Pagar'}</button>
								{/if}
							</td>
						</tr>
					{/each}
				</tbody>
				<tfoot>
					<tr>
						<td colspan="4" class="sec" style="padding:10px var(--pad)">{list.length} {list.length === 1 ? 'lançamento' : 'lançamentos'}</td>
						<td class="num money" style="padding:10px var(--pad);font-weight:600" class:neg={total < 0}>{brl(total)}</td>
						<td colspan="2"></td>
					</tr>
				</tfoot>
			</table>
		{/if}
	{/if}
</Page>

<Inspector open={insp === 'new' || insp === 'edit'} title={insp === 'edit' ? 'Lançamento' : 'Novo lançamento'} onclose={() => (insp = null)}>
	{#if insp === 'new' || insp === 'edit'}
		<EntryForm bind:draft {accounts} {categories} {methods} {pros} onsaved={saved} />
		{#if insp === 'edit' && cur}
			{@const e = cur}
			<div class="row-flex" style="margin-top:16px;flex-wrap:wrap">
				{#if e.status === 'open' && session.can('finance', 'edit')}<button class="btn" onclick={() => openSettle(e)}><Icon name="check" />{e.direction === 'in' ? 'Receber' : 'Pagar'}</button>{/if}
				{#if e.status === 'settled' && e.kind !== 'adjust' && session.can('finance', 'edit')}
					<button class="btn" disabled={busy} onclick={() => act(() => post(`/finance/entries/${e.id}/unsettle`, {}), 'Baixa estornada')}><Icon name="undo" />Estornar baixa</button>
				{/if}
				{#if e.status === 'settled' && session.can('finance', 'special')}
					<button class="btn" disabled={busy} onclick={() => act(() => post(`/finance/entries/${e.id}/check`, { checked: !e.checked_at }), e.checked_at ? 'Conferência desfeita' : 'Lançamento conferido')}>
						<Icon name="shield" />{e.checked_at ? 'Desfazer conferência' : 'Conferir'}
					</button>
				{/if}
				{#if session.can('finance', 'delete')}<button class="btn danger" disabled={busy} onclick={() => cancelEntry(e)}><Icon name="trash" />Cancelar</button>{/if}
			</div>
			<p class="help" style="margin-top:12px">Lançado por {e.created_by_name ?? 'sistema'} em {dateBR(e.created_at)}{e.checked_at ? ` · conferido em ${dateBR(e.checked_at)}` : ''}.</p>
		{/if}
	{/if}
</Inspector>

<Inspector open={insp === 'view'} title={cur?.description ?? ''} subtitle={cur ? KIND[cur.kind] : ''} onclose={() => (insp = null)}>
	{#if insp === 'view' && cur}
		{@const e = cur}
		<div class="list card">
			<div class="li"><div class="grow">Valor bruto</div><span class="v money">{brl(e.gross_cents)}</span></div>
			{#if e.fee_cents}<div class="li"><div class="grow">Taxa</div><span class="v money">− {brl(e.fee_cents)}</span></div>{/if}
			<div class="li"><div class="grow">Líquido</div><span class="v money">{brl(e.net_cents)}</span></div>
			<div class="li"><div class="grow">Vencimento</div><span class="v">{dateBR(e.due_on)}</span></div>
			{#if e.settled_on}<div class="li"><div class="grow">Baixa</div><span class="v">{dateBR(e.settled_on)}</span></div>{/if}
			<div class="li"><div class="grow">Conta</div><span class="v">{e.account_name ?? '—'}{e.method_name ? ` · ${e.method_name}` : ''}</span></div>
			{#if e.client_name}<div class="li"><div class="grow">Cliente</div><span class="v">{e.client_name}</span></div>{/if}
		</div>
		{#if e.order_id}
			<p class="help">Lançamento gerado pela comanda nº {e.order_number}. Para corrigir valor ou forma, reabra a comanda.</p>
			<a class="btn" href="/comandas?id={e.order_id}&aba=billed"><Icon name="rec" />Ver comanda</a>
		{:else if e.transfer_id || e.kind === 'supply' || e.kind === 'bleed'}
			<p class="help">Movimento entre contas. Para corrigir, cancele e lance de novo.</p>
		{/if}
		<div class="row-flex" style="margin-top:12px;flex-wrap:wrap">
			{#if e.status === 'open' && session.can('finance', 'edit')}<button class="btn pri" onclick={() => openSettle(e)}><Icon name="check" />Dar baixa</button>{/if}
			{#if e.status === 'settled' && e.order_id && session.can('finance', 'edit')}
				<button class="btn" disabled={busy} onclick={() => act(() => post(`/finance/entries/${e.id}/unsettle`, {}), 'Baixa estornada')}><Icon name="undo" />Estornar baixa</button>
			{/if}
			{#if !e.order_id && e.status !== 'cancelled' && session.can('finance', 'delete')}
				<button class="btn danger" disabled={busy} onclick={() => cancelEntry(e)}><Icon name="trash" />Cancelar</button>
			{/if}
		</div>
	{/if}
</Inspector>

<Inspector open={insp === 'settle'} title={cur ? `${cur.direction === 'in' ? 'Receber' : 'Pagar'}: ${cur.description}` : ''} onclose={() => (insp = null)}>
	{#if insp === 'settle' && cur}
		<form class="stack" onsubmit={(ev) => { ev.preventDefault(); doSettle(); }}>
			<div class="total" style="font-size:36px">{brl(cur.gross_cents - settle.fee)}</div>
			<Field label="Data" id="st-on"><input id="st-on" type="date" class="inp" bind:value={settle.on} max={today} /></Field>
			<Field label="Conta" id="st-a">
				<select id="st-a" class="inp" bind:value={settle.account}>
					<option value="">Escolha</option>
					{#each accounts.filter((a) => a.active) as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
				</select>
			</Field>
			<Field label="Taxa cobrada (R$)" id="st-f" help={cur.order_id ? 'Confira com o extrato da maquininha' : ''}><Money id="st-f" bind:value={settle.fee} /></Field>
			{#if settleErr}<div class="banner err" role="alert">{settleErr}</div>{/if}
			<div><button class="btn pri" disabled={busy}><Icon name="check" />Confirmar baixa</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'transfer'} title="Transferir entre contas" onclose={() => (insp = null)}>
	{#if insp === 'transfer'}
		<form class="stack" onsubmit={(ev) => { ev.preventDefault(); doTransfer(); }}>
			<Field label="De" id="tr-f">
				<select id="tr-f" class="inp" bind:value={tr.from}>{#each accounts.filter((a) => a.active) as a (a.id)}<option value={a.id}>{a.name} · {brl(a.balance_cents)}</option>{/each}</select>
			</Field>
			<Field label="Para" id="tr-t">
				<select id="tr-t" class="inp" bind:value={tr.to}>{#each accounts.filter((a) => a.active) as a (a.id)}<option value={a.id}>{a.name} · {brl(a.balance_cents)}</option>{/each}</select>
			</Field>
			<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
				<Field label="Valor (R$)" id="tr-v"><Money id="tr-v" bind:value={tr.amount} /></Field>
				<Field label="Data" id="tr-d"><input id="tr-d" type="date" class="inp" bind:value={tr.on} max={today} /></Field>
			</div>
			<Field label="Descrição" id="tr-desc" help="Opcional"><input id="tr-desc" class="inp" bind:value={tr.description} placeholder="Ex.: Depósito do caixa" /></Field>
			<p class="help">Transferência não conta como receita nem despesa. Com caixa aberto, sair da gaveta vira sangria e entrar vira suprimento.</p>
			{#if trErr}<div class="banner err" role="alert">{trErr}</div>{/if}
			<div><button class="btn pri" disabled={busy || !tr.amount}>Transferir</button></div>
		</form>
	{/if}
</Inspector>
