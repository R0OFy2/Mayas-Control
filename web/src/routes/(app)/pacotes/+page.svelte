<script lang="ts">
	// Pacotes (seção 5.5): pacotes vendidos com saldo por serviço e extrato,
	// modelos de pacote, venda pela comanda, validade e cancelamento.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { ApiError, get, post, put, qs } from '#lib/api/client.ts';
	import type { Client, ClientPackage, PackageDetail, PackageTemplate, Professional, Service } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateBR, dateTimeBR, downloadCsv, pct } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import MembershipsView from '#lib/packages/MembershipsView.svelte';

	type View = 'vendidos' | 'modelos' | 'assinaturas';
	type St = '' | 'active' | 'expiring' | 'expired' | 'exhausted' | 'cancelled';
	const sp = page.url.searchParams;
	let view = $state<View>((sp.get('visao') as View) || 'vendidos');
	let st = $state<St>((sp.get('filtro') as St) || 'active');
	let q = $state('');

	const canCreate = $derived(session.can('packages', 'create') && session.can('sales', 'create'));
	const canEdit = $derived(session.can('packages', 'edit'));
	const canSpecial = $derived(session.can('packages', 'special'));

	let rows = $state<ClientPackage[] | null>(null);
	let templates = $state<PackageTemplate[] | null>(null);
	let failed = $state(false);
	let services = $state<Service[]>([]);
	let pros = $state<Professional[]>([]);
	let warnDays = $state(7);

	let seq = 0;
	async function load() {
		const my = ++seq;
		try {
			if (view === 'assinaturas') return;
			if (view === 'vendidos') {
				const v = await get<ClientPackage[]>(`/packages${qs({ status: st || null, q: q.trim() || null })}`);
				if (my === seq) rows = v;
			} else {
				const v = await get<PackageTemplate[]>('/packages/templates?all=true');
				if (my === seq) templates = v;
			}
			if (my === seq) failed = false;
		} catch {
			if (my === seq) failed = true;
		}
	}
	$effect(() => {
		void view;
		void st;
		const t = setTimeout(load, q ? 250 : 0);
		void q;
		return () => clearTimeout(t);
	});
	$effect(() => {
		const u = new URL(page.url.href);
		u.searchParams.set('visao', view);
		if (st) u.searchParams.set('filtro', st);
		else u.searchParams.delete('filtro');
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
	$effect(() => {
		get<Service[]>('/catalog/services').then((s) => (services = s.filter((x) => x.active))).catch(() => {});
		get<Professional[]>('/team/professionals').then((p) => (pros = p.filter((x) => x.active))).catch(() => {});
		get<{ warn_days: number }>('/packages/settings').then((s) => (warnDays = s.warn_days)).catch(() => {});
		if (!templates) get<PackageTemplate[]>('/packages/templates').then((t) => (templates ??= t)).catch(() => {});
	});

	const STATUS: Record<string, string> = { active: 'Ativo', exhausted: 'Concluído', expired: 'Vencido', cancelled: 'Cancelado' };
	const SCOLOR: Record<string, string> = { active: 'var(--st-conf)', exhausted: 'var(--st-fat)', expired: 'var(--st-agu)', cancelled: 'var(--st-canc)' };
	const MOVE: Record<string, string> = { sale: 'Venda', use: 'Sessão usada', reversal: 'Estorno de sessão', adjust: 'Ajuste', cancel: 'Cancelamento' };
	const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

	// ---- inspetores ----
	let insp = $state<'detail' | 'template' | 'sell' | 'extend' | 'adjust' | 'cancel' | null>(null);
	let busy = $state(false);
	let err = $state('');
	let det = $state<PackageDetail | null>(null);

	async function openDetail(p: ClientPackage) {
		det = null;
		err = '';
		insp = 'detail';
		try {
			det = await get<PackageDetail>(`/packages/${p.id}`);
		} catch (x) {
			toasts.error(x);
			insp = null;
		}
	}

	// Modelo
	type TItem = { service_id: string; sessions: number };
	let tf = $state({ id: '', version: 0, name: '', description: '', price: 0, validity: 90, commission: '', active: true, items: [] as TItem[] });
	let addSvc = $state('');
	function openTemplate(t?: PackageTemplate) {
		tf = t
			? { id: t.id, version: t.version, name: t.name, description: t.description, price: t.price_cents, validity: t.validity_days,
				commission: t.seller_commission_bp ? String(t.seller_commission_bp / 100).replace('.', ',') : '', active: t.active,
				items: t.items.map((i) => ({ service_id: i.service_id, sessions: i.sessions })) }
			: { id: '', version: 0, name: '', description: '', price: 0, validity: 90, commission: '', active: true, items: [] };
		addSvc = '';
		err = '';
		insp = 'template';
	}
	const svc = (id: string) => services.find((s) => s.id === id);
	const listCents = $derived(tf.items.reduce((s, i) => s + (svc(i.service_id)?.price_cents ?? 0) * (i.sessions || 0), 0));
	const saving = $derived(listCents > 0 ? Math.round(((listCents - tf.price) * 10000) / listCents) : 0);
	function pushSvc() {
		if (!addSvc || tf.items.some((i) => i.service_id === addSvc)) return;
		tf.items = [...tf.items, { service_id: addSvc, sessions: 5 }];
		addSvc = '';
	}
	async function saveTemplate() {
		const bp = tf.commission.trim() ? Math.round(Number(tf.commission.replace(',', '.')) * 100) : 0;
		if (Number.isNaN(bp)) {
			err = 'Comissão inválida. Use, por exemplo, 5 ou 7,5.';
			return;
		}
		busy = true;
		err = '';
		try {
			const body = { name: tf.name, description: tf.description, price_cents: tf.price, validity_days: Number(tf.validity), seller_commission_bp: bp,
				active: tf.active, items: tf.items.map((i) => ({ service_id: i.service_id, sessions: Number(i.sessions) })) };
			const t = tf.id
				? await put<PackageTemplate>(`/packages/templates/${tf.id}`, { ...body, version: tf.version })
				: await post<PackageTemplate>('/packages/templates', body);
			toasts.show(`${t.name} salvo`);
			insp = null;
			templates = null;
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		} finally {
			busy = false;
		}
	}
	async function saveWarn() {
		try {
			await put('/packages/settings', { warn_days: Number(warnDays) });
			toasts.show(Number(warnDays) ? `Aviso ${plural(Number(warnDays), 'dia', 'dias')} antes do vencimento` : 'Aviso de vencimento desligado');
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		}
	}

	// Vender
	let sf = $state({ client: null as Client | null, term: '', found: [] as Client[], template: '', seller: '' });
	function openSell(t?: PackageTemplate) {
		sf = { client: null, term: '', found: [], template: t?.id ?? templates?.find((x) => x.active)?.id ?? '', seller: session.me?.professional_id ?? '' };
		err = '';
		insp = 'sell';
	}
	$effect(() => {
		const term = sf.term.trim();
		if (insp !== 'sell' || term.length < 2 || sf.client) return;
		const t = setTimeout(async () => (sf.found = await get<Client[]>(`/clients${qs({ q: term, limit: 6 })}`).catch(() => [])), 180);
		return () => clearTimeout(t);
	});
	async function doSell() {
		if (!sf.client) return;
		busy = true;
		err = '';
		try {
			const r = await post<{ order_id: string; order_number: number }>('/packages/sell', { client_id: sf.client.id, template_id: sf.template, seller_id: sf.seller || null });
			toasts.show(`Comanda nº ${r.order_number} aberta: receba o pagamento para liberar o saldo`);
			goto(`/comandas?id=${r.order_id}`);
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível abrir a comanda.';
		} finally {
			busy = false;
		}
	}

	// Validade, ajuste e cancelamento
	let ex = $state({ date: '', reason: '' });
	let ad = $state({ item: '', mode: 'return' as 'return' | 'consume', n: 1, reason: '' });
	let cn = $state({ reason: '', refund: true });
	async function act<T>(fn: () => Promise<T>, ok: string) {
		busy = true;
		err = '';
		try {
			det = (await fn()) as PackageDetail;
			toasts.show(ok);
			insp = 'detail';
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		} finally {
			busy = false;
		}
	}
	// Link direto (painel do cliente): abre o pacote.
	const linked = sp.get('id');
	if (linked) openDetail({ id: linked } as ClientPackage);

	function exportCsv() {
		if (!rows) return;
		downloadCsv('pacotes.csv', [
			['Cliente', 'Pacote', 'Venda', 'Vencimento', 'Sessões', 'Usadas', 'Valor', 'Vendedor', 'Situação'],
			...rows.map((p) => [p.client_name, p.name, p.sold_on, p.expires_on, p.sessions, p.used, (p.price_cents / 100).toFixed(2), p.seller_name, STATUS[p.status]])
		]);
	}
</script>

<Page title={view === 'assinaturas' ? 'Assinaturas' : 'Pacotes'} subtitle={view === 'vendidos' && rows ? plural(rows.length, 'pacote', 'pacotes') : view === 'assinaturas' ? 'Planos mensais com cobrança automática' : ''}>
	{#snippet actions()}
		<span class="sp"></span>
		<Seg label="Visão" bind:value={view} options={[['vendidos', 'Vendidos'], ['modelos', 'Modelos'], ['assinaturas', 'Assinaturas']]} />
		{#if view === 'modelos' && canEdit}
			<button class="btn pri" onclick={() => openTemplate()}><Icon name="plus" />Novo modelo</button>
		{:else if view === 'vendidos' && canCreate}
			<button class="btn pri" onclick={() => openSell()} disabled={!templates?.some((t) => t.active)}><Icon name="plus" />Vender pacote</button>
		{/if}
	{/snippet}

	{#if view === 'assinaturas'}
		<MembershipsView {services} {pros} />
	{:else if failed}
		<Empty text="Não foi possível carregar os pacotes. Verifique a conexão.">
			<button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button>
		</Empty>
	{:else if view === 'vendidos'}
		<div class="fin-bar">
			<Seg label="Situação" bind:value={st} options={[['active', 'Ativos'], ['expiring', 'Vencendo'], ['expired', 'Vencidos'], ['exhausted', 'Concluídos'], ['cancelled', 'Cancelados'], ['', 'Todos']]} />
			<input class="inp grow" type="search" placeholder="Buscar cliente ou pacote" bind:value={q} aria-label="Buscar" />
			<button class="btn" onclick={exportCsv} disabled={!rows?.length}><Icon name="down" />Exportar</button>
		</div>
		{#if !rows}
			<div class="skeleton" style="height:300px"></div>
		{:else if !rows.length}
			<Empty text={q || st !== 'active' ? 'Nenhum pacote com esses filtros.' : templates?.length ? 'Nenhum pacote ativo. Venda o primeiro pela comanda ou aqui.' : 'Monte um modelo de pacote (serviços, sessões, preço e validade) para começar a vender.'}>
				{#if !q && st === 'active'}
					{#if !templates?.length && canEdit}<button class="btn pri" onclick={() => { view = 'modelos'; openTemplate(); }}><Icon name="plus" />Novo modelo</button>
					{:else if canCreate && templates?.length}<button class="btn pri" onclick={() => openSell()}><Icon name="plus" />Vender pacote</button>{/if}
				{/if}
			</Empty>
		{:else}
			<table class="tbl">
				<thead><tr><th>Cliente</th><th class="opt">Pacote</th><th>Sessões</th><th class="opt">Venda</th><th class="opt">Vencimento</th><th class="num opt">Valor</th><th>Situação</th></tr></thead>
				<tbody>
					{#each rows as p (p.id)}
						<tr onclick={() => openDetail(p)}>
							<td>{p.client_name}<div class="sec mob-only" style="font-size:12px">{p.name}</div></td>
							<td class="opt">{p.name}{#if p.seller_name}<div class="sec" style="font-size:12px">Vendido por {p.seller_name}</div>{/if}</td>
							<td>
								<div class="pk-bar" role="img" aria-label="{p.used} de {p.sessions} sessões usadas"><i style="width:{p.sessions ? (p.used * 100) / p.sessions : 0}%"></i></div>
								<span class="sec" style="font-size:12px">{p.used} de {p.sessions} usadas<span class="mob-only">&nbsp;· vence {dateBR(p.expires_on)}</span></span>
							</td>
							<td class="opt">{dateBR(p.sold_on)}</td>
							<td class="opt">{dateBR(p.expires_on)}{#if p.expiring}<div style="font-size:12px" class="sec">Vence em breve</div>{/if}</td>
							<td class="num money opt">{brl(p.price_cents)}</td>
							<td><span class="tag"><i style="background:{SCOLOR[p.status]}"></i>{STATUS[p.status]}</span></td>
						</tr>
					{/each}
				</tbody>
			</table>
			<p class="help" style="margin-top:12px">As sessões são abatidas na comanda: ao lançar o serviço de um cliente com pacote, use "Usar sessão". Abrir a comanda pela agenda já usa a sessão sozinho.</p>
		{/if}
	{:else if !templates}
		<div class="skeleton" style="height:300px"></div>
	{:else}
		{#if !templates.length}
			<Empty text="Nenhum modelo ainda. Um modelo define os serviços, as sessões de cada um, o preço e a validade do pacote.">
				{#if canEdit}<button class="btn pri" onclick={() => openTemplate()}><Icon name="plus" />Novo modelo</button>{/if}
			</Empty>
		{:else}
			<table class="tbl">
				<thead><tr><th>Modelo</th><th class="opt">Serviços</th><th class="num">Preço</th><th class="num opt">Tabela</th><th class="opt">Validade</th><th class="num">Vendidos</th></tr></thead>
				<tbody>
					{#each templates as t (t.id)}
						<tr onclick={() => (canEdit ? openTemplate(t) : canCreate && t.active ? openSell(t) : null)} class:off={!t.active}>
							<td>{t.name}{#if !t.active}<div class="sec" style="font-size:12px">Inativo</div>{:else if t.seller_commission_bp}<div class="sec" style="font-size:12px">Vendedor ganha {pct(t.seller_commission_bp)}</div>{/if}</td>
							<td class="opt">{t.items.map((i) => `${i.sessions}× ${i.service_name}`).join(' · ')}</td>
							<td class="num money" style="font-weight:600">{brl(t.price_cents)}</td>
							<td class="num money opt sec">{t.list_cents > t.price_cents ? brl(t.list_cents) : '—'}</td>
							<td class="opt">{plural(t.validity_days, 'dia', 'dias')}</td>
							<td class="num">{t.sold}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		{/if}
		{#if canEdit}
			<div class="card" style="padding:14px 16px;margin-top:16px;display:flex;gap:12px;align-items:center;flex-wrap:wrap">
				<div class="grow" style="min-width:220px">
					<b>Aviso de vencimento</b>
					<div class="sec" style="font-size:13px">O cliente recebe um WhatsApp quando o pacote está para vencer e ainda tem sessões. Use 0 para desligar.</div>
				</div>
				<label class="row-flex" style="gap:6px">
					<input class="inp" type="number" min="0" max="60" style="width:76px" bind:value={warnDays} aria-label="Dias antes do vencimento" />
					<span class="sec">dias antes</span>
				</label>
				<button class="btn" onclick={saveWarn}>Salvar</button>
			</div>
		{/if}
	{/if}
</Page>

<Inspector open={insp === 'detail'} title={det?.name ?? 'Pacote'} subtitle={det ? det.client_name : ''} onclose={() => (insp = null)}>
	{#if insp === 'detail'}
		{#if !det}
			<div class="skeleton" style="height:240px"></div>
		{:else}
			{@const d = det}
			<div class="row-flex" style="flex-wrap:wrap;gap:8px">
				<span class="tag"><i style="background:{SCOLOR[d.status]}"></i>{STATUS[d.status]}</span>
				<span class="sec">Vendido em {dateBR(d.sold_on)}{d.order_number ? ` na comanda nº ${d.order_number}` : ''}{d.seller_name ? ` por ${d.seller_name}` : ''}</span>
			</div>
			<div class="list card">
				<div class="li"><div class="grow">Valor pago</div><span class="v money">{brl(d.price_cents)}</span></div>
				<div class="li"><div class="grow">Vencimento</div><span class="v">{dateBR(d.expires_on)}</span></div>
				{#if d.status !== 'cancelled'}<div class="li"><div class="grow">Valor das sessões que sobram</div><span class="v money">{brl(d.remaining_value_cents)}</span></div>{/if}
				{#if d.warned_at}<div class="li"><div class="grow">Aviso de vencimento</div><span class="v">{dateTimeBR(d.warned_at)}</span></div>{/if}
				{#if d.cancelled_at}
					<div class="li"><div class="grow">Cancelado<small>{d.cancel_reason}</small></div><span class="v">{dateTimeBR(d.cancelled_at)}</span></div>
					{#if d.refund_cents}<div class="li"><div class="grow">Devolvido em crédito</div><span class="v money">{brl(d.refund_cents)}</span></div>{/if}
				{/if}
			</div>
			<h3 class="cap" style="margin:0">Saldo por serviço</h3>
			<div class="list card">
				{#each d.items as i (i.id)}
					<div class="li">
						<div class="grow">
							{i.service_name}
							<div class="pk-bar" style="margin-top:6px"><i style="width:{(i.used * 100) / i.sessions}%"></i></div>
						</div>
						<span class="v">{i.sessions - i.used} de {i.sessions}</span>
					</div>
				{/each}
			</div>
			{#if canSpecial && d.status !== 'cancelled'}
				<div class="row-flex" style="flex-wrap:wrap">
					<button class="btn" onclick={() => { ex = { date: d.expires_on, reason: '' }; err = ''; insp = 'extend'; }}><Icon name="cal" />Mudar validade</button>
					<button class="btn" onclick={() => { ad = { item: d.items[0]?.id ?? '', mode: 'return', n: 1, reason: '' }; err = ''; insp = 'adjust'; }}><Icon name="repeat" />Ajustar sessões</button>
					<button class="btn" onclick={() => { cn = { reason: '', refund: true }; err = ''; insp = 'cancel'; }}><Icon name="ban" />Cancelar pacote</button>
				</div>
			{/if}
			<h3 class="cap" style="margin:0">Extrato</h3>
			<div class="list card">
				{#each [...d.movements].reverse() as m (m.id)}
					<div class="li">
						<div class="grow">
							{MOVE[m.kind]} · {m.service_name}{m.order_number ? ` · comanda nº ${m.order_number}` : ''}
							<small>{dateTimeBR(m.created_at)}{m.professional_name ? ` · ${m.professional_name}` : ''}{m.created_by_name && !m.order_number ? ` · ${m.created_by_name}` : ''}{m.notes && !m.order_number ? ` · ${m.notes}` : ''}</small>
						</div>
						<span class="v" class:neg={m.kind !== 'sale' && m.sessions < 0} class:pos={m.kind !== 'sale' && m.sessions > 0}>
							{m.kind === 'sale' ? plural(m.sessions, 'sessão', 'sessões') : `${m.sessions > 0 ? '+' : '−'}${Math.abs(m.sessions)}`}
						</span>
					</div>
				{/each}
			</div>
		{/if}
	{/if}
</Inspector>

<Inspector open={insp === 'template'} title={tf.id ? 'Editar modelo' : 'Novo modelo de pacote'} onclose={() => (insp = null)}>
	{#if insp === 'template'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); saveTemplate(); }}>
			<Field label="Nome" id="pt-n"><input id="pt-n" class="inp" bind:value={tf.name} maxlength="80" placeholder="Ex.: Cabelo em dia" /></Field>
			<Field label="Descrição" id="pt-d" help="Opcional. Aparece para a equipe na venda."><input id="pt-d" class="inp" bind:value={tf.description} maxlength="200" /></Field>
			<div class="lh" style="margin:0">Serviços e sessões</div>
			{#each tf.items as it, ix (it.service_id)}
				{@const s = svc(it.service_id)}
				<div class="row-flex">
					<span class="grow">{s?.name ?? 'Serviço'}<small class="sec" style="display:block">{s ? `${brl(s.price_cents)} cada na tabela` : ''}</small></span>
					<input class="inp" type="number" min="1" max="500" style="width:76px" bind:value={it.sessions} aria-label="Sessões de {s?.name}" />
					<span class="sec">sessões</span>
					<button type="button" class="btn icon ghost" aria-label="Remover {s?.name}" onclick={() => (tf.items = tf.items.filter((_, i) => i !== ix))}><Icon name="x" /></button>
				</div>
			{/each}
			<div class="row-flex">
				<select class="inp grow" bind:value={addSvc} aria-label="Adicionar serviço">
					<option value="">Adicionar serviço…</option>
					{#each services.filter((s) => !tf.items.some((i) => i.service_id === s.id)) as s (s.id)}<option value={s.id}>{s.name} · {brl(s.price_cents)}</option>{/each}
				</select>
				<button type="button" class="btn" disabled={!addSvc} onclick={pushSvc}><Icon name="plus" />Adicionar</button>
			</div>
			<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
				<Field label="Preço do pacote" id="pt-p" help={listCents ? `Tabela: ${brl(listCents)}${saving > 0 ? ` · ${pct(saving)} de economia` : ''}` : ''}><Money id="pt-p" bind:value={tf.price} /></Field>
				<Field label="Validade (dias)" id="pt-v" help="Conta a partir do dia da venda"><input id="pt-v" class="inp" type="number" min="1" max="3650" bind:value={tf.validity} /></Field>
			</div>
			<Field label="Comissão de quem vende (%)" id="pt-c" help="Sobre o valor pago. Quem faz cada sessão recebe a comissão do serviço sobre o valor da sessão no pacote.">
				<input id="pt-c" class="inp" inputmode="decimal" bind:value={tf.commission} placeholder="0" />
			</Field>
			{#if tf.id}<label class="sw-row"><span>Ativo<small class="help" style="display:block">Aparece para vender na comanda</small></span><input type="checkbox" class="sw" bind:checked={tf.active} /></label>{/if}
			<p class="help">Mudanças no modelo valem para as próximas vendas. Pacotes já vendidos mantêm o que foi vendido.</p>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !tf.name.trim() || !tf.items.length}>Salvar</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'sell'} title="Vender pacote" onclose={() => (insp = null)}>
	{#if insp === 'sell'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); doSell(); }}>
			<Field label="Cliente" id="ps-c">
				{#if sf.client}
					<div class="row-flex"><b class="grow">{sf.client.full_name}</b><button type="button" class="btn ghost" onclick={() => { sf.client = null; sf.term = ''; }}>Trocar</button></div>
				{:else}
					<div style="position:relative">
						<input id="ps-c" class="inp" style="width:100%" type="search" placeholder="Nome ou telefone" bind:value={sf.term} autocomplete="off" />
						{#if sf.found.length && sf.term.trim().length >= 2}
							<div class="list card" style="position:absolute;left:0;right:0;top:calc(100% + 4px);z-index:5">
								{#each sf.found as c (c.id)}
									<button type="button" class="li" style="width:100%;text-align:left" onclick={() => { sf.client = c; sf.found = []; }}>
										<div class="grow">{c.full_name}<small>{c.phone ?? ''}</small></div>
									</button>
								{/each}
							</div>
						{/if}
					</div>
				{/if}
			</Field>
			<Field label="Pacote" id="ps-t">
				<select id="ps-t" class="inp" bind:value={sf.template}>
					{#each (templates ?? []).filter((t) => t.active) as t (t.id)}<option value={t.id}>{t.name} · {brl(t.price_cents)}</option>{/each}
				</select>
			</Field>
			<Field label="Quem vendeu" id="ps-s">
				<select id="ps-s" class="inp" bind:value={sf.seller}>
					<option value="">Ninguém (balcão)</option>
					{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
				</select>
			</Field>
			<p class="help">Abrimos uma comanda com o pacote para você receber. O saldo de sessões fica com o cliente quando a comanda é faturada.</p>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !sf.client || !sf.template}>Abrir comanda</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'extend'} title="Mudar validade" subtitle={det?.name ?? ''} onclose={() => (insp = 'detail')}>
	{#if insp === 'extend' && det}
		{@const d = det}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); act(() => post(`/packages/${d.id}/extend`, { expires_on: ex.date, reason: ex.reason, version: d.version }), 'Validade alterada'); }}>
			<Field label="Vence em" id="px-d" help={`Hoje vence em ${dateBR(d.expires_on)}. Mudar a data rearma o aviso de vencimento.`}><input id="px-d" type="date" class="inp" bind:value={ex.date} min={d.sold_on} /></Field>
			<Field label="Motivo" id="px-r"><input id="px-r" class="inp" bind:value={ex.reason} maxlength="200" placeholder="Ex.: Cliente ficou doente" /></Field>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !ex.date || !ex.reason.trim()}>Salvar</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'adjust'} title="Ajustar sessões" subtitle={det?.name ?? ''} onclose={() => (insp = 'detail')}>
	{#if insp === 'adjust' && det}
		{@const d = det}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); act(() => post(`/packages/${d.id}/adjust`, { package_item_id: ad.item, sessions: ad.mode === 'return' ? Number(ad.n) : -Number(ad.n), reason: ad.reason, version: d.version }), 'Sessões ajustadas'); }}>
			<Field label="Serviço" id="pa-i"><select id="pa-i" class="inp" bind:value={ad.item}>{#each d.items as i (i.id)}<option value={i.id}>{i.service_name} · {i.sessions - i.used} de {i.sessions}</option>{/each}</select></Field>
			<Seg label="Ajuste" bind:value={ad.mode} options={[['return', 'Devolver sessões'], ['consume', 'Consumir sessões']]} />
			<Field label="Quantas" id="pa-n" help={ad.mode === 'return' ? 'Para sessão usada por engano numa comanda que não dá para reabrir.' : 'Para sessão feita antes de o pacote estar no sistema.'}>
				<input id="pa-n" class="inp" type="number" min="1" max="500" bind:value={ad.n} />
			</Field>
			<Field label="Motivo" id="pa-r"><input id="pa-r" class="inp" bind:value={ad.reason} maxlength="200" /></Field>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !ad.item || !ad.n || !ad.reason.trim()}>Salvar</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'cancel'} title="Cancelar pacote" subtitle={det?.name ?? ''} onclose={() => (insp = 'detail')}>
	{#if insp === 'cancel' && det}
		{@const d = det}
		<form class="stack" onsubmit={async (e) => {
			e.preventDefault();
			if (!(await dialog.confirm(`Cancelar o pacote de ${d.client_name}?`, 'As sessões que sobram deixam de valer. Isso não pode ser desfeito.', 'Cancelar pacote'))) return;
			act(() => post(`/packages/${d.id}/cancel`, { reason: cn.reason, refund_credit: cn.refund, version: d.version }), 'Pacote cancelado');
		}}>
			<div class="list card">
				<div class="li"><div class="grow">Sessões que sobram</div><span class="v">{d.sessions - d.used}</span></div>
				<div class="li"><div class="grow">Valor dessas sessões</div><span class="v money">{brl(d.remaining_value_cents)}</span></div>
			</div>
			<label class="sw-row"><span>Devolver {brl(d.remaining_value_cents)} como crédito do cliente</span><input type="checkbox" class="sw" bind:checked={cn.refund} /></label>
			<p class="help">Para devolver em dinheiro, lance a saída no Financeiro depois. O crédito pode ser usado em qualquer comanda.</p>
			<Field label="Motivo" id="pc-r"><input id="pc-r" class="inp" bind:value={cn.reason} maxlength="200" placeholder="Ex.: Cliente mudou de cidade" /></Field>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn danger" disabled={busy || !cn.reason.trim()}>Cancelar pacote</button></div>
		</form>
	{/if}
</Inspector>
