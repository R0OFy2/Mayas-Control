<script lang="ts">
	// Comandas (seção 5.5): lista de abertas/faturadas/canceladas, a comanda em
	// si com itens, desconto, saldo do cliente, comissões e a folha de cobrança.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { ApiError, del, get, post, put, qs } from '#lib/api/client.ts';
	import type { Client, Order, OrderDetail, OrderItem, PaymentMethod, Product, Professional, Service } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateBR, isoDate, moneyInput, parseMoney, pct, phoneBR, qty, timeBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import AddItem from '#lib/orders/AddItem.svelte';
	import PaySheet from '#lib/orders/PaySheet.svelte';
	import { devices } from '#lib/stores/devices.svelte.ts';
	import OrderInvoices from '#lib/orders/OrderInvoices.svelte';

	type Tab = 'open' | 'billed' | 'cancelled';
	const sp = page.url.searchParams;
	let tab = $state<Tab>((sp.get('aba') as Tab) || 'open');
	let day = $state(sp.get('data') || isoDate(new Date()));
	let list = $state<Order[] | null>(null);
	let openCount = $state(0);
	let failed = $state(false);
	let selId = $state<string | null>(sp.get('id'));
	let cur = $state<OrderDetail | null>(null);
	let curFailed = $state(false);

	let services = $state<Service[]>([]);
	let products = $state<Product[]>([]);
	let pros = $state<Professional[]>([]);
	let methods = $state<PaymentMethod[]>([]);

	let insp = $state<'add' | 'item' | null>(null);
	let editing = $state<OrderItem | null>(null);
	let payOpen = $state(false);
	let busy = $state(false);

	const canEdit = $derived(session.can('sales', 'edit'));
	const isOpen = $derived(cur?.status === 'open');

	let seq = 0;
	async function load() {
		const my = ++seq;
		try {
			const p = tab === 'open' ? qs({ status: 'open' }) : qs({ status: tab, from: day, to: day });
			const [l, o] = await Promise.all([get<Order[]>(`/orders${p}`), tab === 'open' ? null : get<Order[]>(`/orders${qs({ status: 'open' })}`)]);
			if (my !== seq) return;
			list = l;
			openCount = (o ?? l).length;
			failed = false;
			if (selId && !cur) await select(selId, false);
			else if (!selId && l[0] && matchMedia('(min-width: 901px)').matches) await select(l[0].id, false);
		} catch {
			if (my === seq) failed = true;
		}
	}
	$effect(() => {
		void tab;
		void day;
		load();
	});
	$effect(() => {
		get<Service[]>('/catalog/services').then((s) => (services = s)).catch(() => {});
		get<Product[]>('/catalog/products').then((s) => (products = s)).catch(() => {});
		get<Professional[]>('/team/professionals').then((s) => (pros = s)).catch(() => {});
		get<PaymentMethod[]>('/finance/payment-methods').then((s) => (methods = s)).catch(() => {});
	});

	async function select(id: string, push = true) {
		selId = id;
		curFailed = false;
		try {
			cur = await get<OrderDetail>(`/orders/${id}`);
			if (cur.status !== tab && push) tab = cur.status;
		} catch {
			curFailed = true;
			cur = null;
		}
		syncUrl();
	}
	function syncUrl() {
		const u = new URL(page.url.href);
		u.searchParams.set('aba', tab);
		if (tab !== 'open') u.searchParams.set('data', day);
		else u.searchParams.delete('data');
		if (selId) u.searchParams.set('id', selId);
		else u.searchParams.delete('id');
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	}
	function setTab(t: Tab) {
		tab = t;
		cur = null;
		selId = null;
		insp = null;
		syncUrl();
	}

	// Atualiza a comanda aberta e o cartão dela na lista.
	function apply(d: OrderDetail) {
		cur = d;
		if (list) {
			const ix = list.findIndex((o) => o.id === d.id);
			const card: Order = { ...d, items_cents: d.totals?.total_cents ?? d.total_cents, items_count: d.items.length, professional_names: [...new Set(d.items.map((i) => i.professional_name).filter(Boolean) as string[])] };
			if (d.status !== tab) {
				if (ix >= 0) list.splice(ix, 1);
			} else if (ix >= 0) list[ix] = card;
			else list.unshift(card);
		}
		openCount = list && tab === 'open' ? list.length : openCount;
	}

	async function run<T>(fn: () => Promise<T>): Promise<T | undefined> {
		busy = true;
		try {
			return await fn();
		} catch (e) {
			toasts.error(e instanceof ApiError ? e.message : e);
			if (cur) get<OrderDetail>(`/orders/${cur.id}`).then(apply).catch(() => {});
		} finally {
			busy = false;
		}
	}

	async function newOrder() {
		const d = await run(() => post<OrderDetail>('/orders', {}));
		if (!d) return;
		if (tab !== 'open') setTab('open');
		apply(d);
		selId = d.id;
		syncUrl();
		insp = 'add';
		toasts.show(`Comanda nº ${d.number} aberta`);
	}

	// ---- cabeçalho: cliente e desconto ----
	let q = $state('');
	let found = $state<Client[]>([]);
	let searching = 0;
	$effect(() => {
		const term = q.trim();
		if (term.length < 2) {
			found = [];
			return;
		}
		const my = ++searching;
		const t = setTimeout(async () => {
			const r = await get<Client[]>(`/clients${qs({ q: term, limit: 6 })}`).catch(() => []);
			if (my === searching) found = r;
		}, 180);
		return () => clearTimeout(t);
	});
	let couponCode = $state('');
	async function applyCoupon() {
		if (!cur || !couponCode.trim()) return;
		const c = cur;
		const d = await run(() => post<OrderDetail>(`/orders/${c.id}/coupon`, { code: couponCode }));
		if (d) {
			apply(d);
			couponCode = '';
			toasts.show(`Cupom ${d.coupon_code}: − ${brl(d.coupon_cents)}`);
		}
	}
	async function removeCoupon() {
		if (!cur) return;
		const c = cur;
		const d = await run(() => del<OrderDetail>(`/orders/${c.id}/coupon`));
		if (d) apply(d);
	}
	async function header(patch: { client_id?: string | null; discount_cents?: number }) {
		if (!cur) return;
		const c = cur;
		const d = await run(() =>
			put<OrderDetail>(`/orders/${c.id}`, {
				client_id: 'client_id' in patch ? patch.client_id : c.client_id,
				notes: c.notes,
				discount_cents: patch.discount_cents ?? c.discount_cents,
				version: c.version
			})
		);
		if (d) apply(d);
		q = '';
	}

	// ---- itens ----
	async function setQty(it: OrderItem, delta: number) {
		const n = Math.max(1000, it.qty_milli + delta * 1000);
		if (n === it.qty_milli || !cur) return;
		const id = cur.id;
		const d = await run(() => put<OrderDetail>(`/orders/${id}/items/${it.id}`, { ...itemBody(it), qty_milli: n }));
		if (d) apply(d);
	}
	function itemBody(it: OrderItem) {
		return {
			kind: it.kind, professional_id: it.professional_id, assistant_id: it.assistant_id, qty_milli: it.qty_milli,
			unit_price_cents: it.unit_price_cents, discount_cents: it.discount_cents, courtesy: it.courtesy, description: it.description,
			package_item_id: it.package_item_id, package_template_id: it.package_template_id, membership_id: it.membership_id
		};
	}
	async function removeItem(it: OrderItem) {
		if (!cur) return;
		const c = cur;
		const d = await run(() => del<OrderDetail>(`/orders/${c.id}/items/${it.id}`));
		if (!d) return;
		apply(d);
		if (editing?.id === it.id) insp = null;
		toasts.show(`${it.description} removido`, async () => {
			const r = await post<OrderDetail>(`/orders/${c.id}/items`, { ...itemBody(it), service_id: it.service_id, product_id: it.product_id }).catch(() => null);
			if (r) apply(r);
		});
	}
	let ed = $state({ price: '', discount: '', qty: 1, courtesy: false, pro: '', assistant: '' });
	function editItem(it: OrderItem) {
		editing = it;
		ed = {
			price: moneyInput(it.unit_price_cents), discount: it.discount_cents ? moneyInput(it.discount_cents) : '', qty: it.qty_milli / 1000,
			courtesy: it.courtesy, pro: it.professional_id ?? '', assistant: it.assistant_id ?? ''
		};
		insp = 'item';
	}
	let edErr = $state('');
	async function saveItem() {
		if (!cur || !editing) return;
		const price = parseMoney(ed.price);
		const discount = ed.discount.trim() ? parseMoney(ed.discount) : 0;
		if (price === null || price < 0) return (edErr = 'Informe o preço, como 120,00.');
		if (discount === null || discount < 0) return (edErr = 'Desconto inválido.');
		edErr = '';
		const c = cur;
		const it = editing;
		const d = await run(() =>
			put<OrderDetail>(`/orders/${c.id}/items/${it.id}`, {
				...itemBody(it), unit_price_cents: price, discount_cents: discount, qty_milli: Math.round(ed.qty * 1000),
				courtesy: ed.courtesy, professional_id: ed.pro || null, assistant_id: ed.assistant || null
			})
		);
		if (d) {
			apply(d);
			insp = null;
		}
	}

	// ---- ações da comanda ----
	async function cancelOrder() {
		if (!cur) return;
		const c = cur;
		const reason = await dialog.reason(`Cancelar a comanda nº ${c.number}?`, 'Os agendamentos ligados voltam para a agenda. A comanda fica no histórico como cancelada.', 'Cancelar comanda');
		if (!reason) return;
		const d = await run(() => post<OrderDetail>(`/orders/${c.id}/cancel`, { reason }));
		if (d) {
			apply(d);
			toasts.show(`Comanda nº ${d.number} cancelada`);
			cur = null;
			selId = null;
			syncUrl();
		}
	}
	async function reopen() {
		if (!cur) return;
		const c = cur;
		const reason = await dialog.reason(
			`Reabrir a comanda nº ${c.number}?`,
			'Os lançamentos no financeiro, as comissões, a baixa de estoque e os pagamentos serão estornados. Você fatura de novo depois de ajustar.',
			'Reabrir'
		);
		if (!reason) return;
		const d = await run(() => post<OrderDetail>(`/orders/${c.id}/reopen`, { reason }));
		if (d) {
			setTab('open');
			await load();
			await select(d.id, false);
			toasts.show(`Comanda nº ${d.number} reaberta`);
		}
	}
	async function sendReceipt() {
		if (!cur) return;
		const c = cur;
		const r = await run(() => post<{ url: string; queued: boolean }>(`/orders/${c.id}/receipt`, {}));
		if (!r) return;
		await navigator.clipboard?.writeText(r.url).catch(() => {});
		toasts.show(r.queued ? 'Recibo enviado pelo WhatsApp e link copiado' : 'Link do recibo copiado (cliente sem WhatsApp)');
	}
	// App Recepção: imprime o recibo (e abre a gaveta se pago em dinheiro).
	$effect(() => { if (!devices.checked) devices.probe(); });
	let printing = $state(false);
	async function printReceipt(id: string, auto = false) {
		printing = true;
		try {
			await devices.printOrder(id);
			if (!auto) toasts.show('Recibo enviado para a impressora');
		} catch (e) {
			toasts.error(e instanceof Error ? e.message : 'Não foi possível imprimir.');
		} finally {
			printing = false;
		}
	}

	function billed(d: OrderDetail) {
		if (devices.printer && devices.status?.config.print_on_bill) printReceipt(d.id, true);
		apply(d);
		toasts.show(`Comanda nº ${d.number} faturada · ${brl(d.total_cents + d.tip_cents)}`);
		tab = 'billed';
		day = isoDate(new Date());
		cur = d;
		selId = d.id;
		syncUrl();
	}

	const services_ = $derived(cur?.items.map((it, k) => ({ it, k })).filter((x) => x.it.kind === 'service') ?? []);
	const products_ = $derived(cur?.items.map((it, k) => ({ it, k })).filter((x) => x.it.kind === 'product') ?? []);
	const packages_ = $derived(cur?.items.map((it, k) => ({ it, k })).filter((x) => x.it.kind === 'package') ?? []);
	const comTotal = $derived(cur?.commissions.reduce((s, c) => s + c.amount_cents, 0) ?? 0);
	const KIND: Record<string, string> = { service: 'Serviço', product: 'Produto', package: 'Venda de pacote', assistant: 'Auxiliar', tip: 'Gorjeta' };
	const PAY: Record<string, string> = { credit: 'Crédito do cliente', cashback: 'Cashback', debt: 'Fica em débito', package: 'Pacote', coupon: 'Cupom' };
	const lastPro = $derived(cur?.items.findLast((i) => i.professional_id)?.professional_id ?? '');
	const money = (c: { amount_cents: number }) => brl(c.amount_cents);
</script>

<Page title="Comandas" subtitle={openCount ? `${openCount} em aberto` : 'Nenhuma comanda em aberto'}>
	{#snippet actions()}
		<span class="sp"></span>
		<Seg
			label="Filtro"
			bind:value={() => tab, (v) => setTab(v)}
			options={[['open', `Abertas ${openCount}`], ['billed', 'Faturadas'], ['cancelled', 'Canceladas']]}
		/>
		{#if session.can('sales', 'create') && !session.readOnly}
			<button class="btn pri" disabled={busy} onclick={newOrder}><Icon name="plus" />Nova comanda</button>
		{/if}
	{/snippet}
	{#snippet hero()}
		{#if tab !== 'open'}
			<input type="date" class="inp" style="width:auto" bind:value={day} aria-label="Dia" />
		{/if}
	{/snippet}

	{#if failed}
		<Empty text="Não foi possível carregar as comandas. Verifique a conexão.">
			<button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button>
		</Empty>
	{:else if !list}
		<div class="cm"><div class="skeleton" style="height:240px"></div><div class="skeleton" style="height:420px"></div></div>
	{:else}
		<div class="cm">
			<div class="cm-list" aria-label="Comandas">
				{#each list as o (o.id)}
					<button class="cmc" aria-current={o.id === selId} onclick={() => select(o.id)}>
						<span><span class="cap">Nº {o.number}</span><br /><b>{o.client_name ?? 'Sem cliente'}</b></span>
						<span class="v money">{brl(o.status === 'billed' ? o.total_cents + o.tip_cents : o.items_cents)}</span>
						<small>
							{o.professional_names.join(', ') || `${o.items_count} ${o.items_count === 1 ? 'item' : 'itens'}`} ·
							{o.status === 'open' ? `aberta às ${timeBR(o.created_at)}` : o.status === 'billed' ? `faturada às ${timeBR(o.billed_at!)}` : 'cancelada'}
						</small>
					</button>
				{:else}
					<div class="empty card">
						{tab === 'open' ? 'Nenhuma comanda aberta. Abra pela agenda ou em Nova comanda.' : `Nenhuma comanda ${tab === 'billed' ? 'faturada' : 'cancelada'} em ${dateBR(day)}.`}
					</div>
				{/each}
			</div>

			{#if curFailed}
				<Empty text="Não foi possível abrir esta comanda.">
					<button class="btn" onclick={() => selId && select(selId)}><Icon name="refresh" />Tentar de novo</button>
				</Empty>
			{:else if !cur}
				{#if list.length}<div class="empty card">Escolha uma comanda na lista.</div>{/if}
			{:else}
				{@const c = cur}
				<div class="cm-main">
					<div class="card pass">
						<div class="pass-top">
							<span class="cap">Comanda nº {c.number}</span>
							<span class="tag">
								<i style="background:{c.status === 'open' ? 'var(--st-agu)' : c.status === 'billed' ? 'var(--st-fat)' : 'var(--st-canc)'}"></i>
								{c.status === 'open' ? `Aberta desde ${timeBR(c.created_at)}` : c.status === 'billed' ? `Faturada em ${dateBR(c.billed_at)} às ${timeBR(c.billed_at!)}` : 'Cancelada'}
							</span>
						</div>
						<div style="display:flex;align-items:flex-end;justify-content:space-between;gap:16px;flex-wrap:wrap">
							<div style="min-width:0;flex:1">
								{#if c.client_id}
									<div class="t2">{c.client_name}</div>
									<div class="row-flex" style="gap:12px">
										<a class="lnk" href="/clientes/{c.client_id}">Ver ficha</a>
										{#if isOpen && canEdit}<button class="lnk" onclick={() => header({ client_id: null })}>Trocar cliente</button>{/if}
									</div>
								{:else if isOpen && canEdit}
									<label class="cap" for="cm-cli">Cliente</label>
									<input id="cm-cli" class="inp" placeholder="Buscar por nome, telefone ou CPF" bind:value={q} autocomplete="off" />
									{#if found.length}
										<div class="list" role="listbox" aria-label="Clientes encontrados" style="margin-top:6px">
											{#each found as cl (cl.id)}
												<button class="li" role="option" aria-selected="false" onclick={() => header({ client_id: cl.id })}>
													<div class="grow">{cl.full_name}<small>{phoneBR(cl.phone)}</small></div>
												</button>
											{/each}
										</div>
									{/if}
								{:else}
									<div class="t2">Sem cliente</div>
								{/if}
							</div>
							<div style="text-align:right">
								<div class="cap">{c.status === 'billed' ? 'Total pago' : c.status === 'open' ? 'Total a cobrar' : 'Total'}</div>
								<div class="total">{brl((c.status === 'billed' ? c.total_cents : (c.totals?.total_cents ?? 0)) + c.tip_cents)}</div>
							</div>
						</div>
						{#if c.status === 'billed'}
							<div class="sec">
								{c.payments.filter((p) => !p.voided_at).map((p) => `${p.method_name ?? PAY[p.kind] ?? p.kind} ${brl(p.amount_cents)}${p.installments > 1 ? ` em ${p.installments}×` : ''}`).join(' + ')}
								{#each c.tips as t (t.professional_id)} · gorjeta {brl(t.amount_cents)} para {t.professional_name}{/each}
								{#if c.change_cents} · troco {brl(c.change_cents)}{/if}
								{#if c.billed_by_name} · por {c.billed_by_name}{/if}
							</div>
							{#if c.cashback.earned_cents}
								<div class="sec"><Icon name="gift" /> {c.client_name ? c.client_name.split(' ')[0] : 'A cliente'} ganhou {brl(c.cashback.earned_cents)} de cashback.</div>
							{/if}
						{:else if c.status === 'cancelled'}
							<div class="sec">Motivo: {c.cancel_reason}</div>
						{/if}
					</div>

					{#if !c.items.length}
						<div class="empty card">
							Comanda vazia. Adicione os serviços feitos e os produtos vendidos.
							{#if isOpen && canEdit}<div style="margin-top:12px"><button class="btn pri" onclick={() => (insp = 'add')}><Icon name="plus" />Adicionar serviço ou produto</button></div>{/if}
						</div>
					{/if}
					{#each [['Serviços', services_], ['Produtos', products_], ['Pacotes vendidos', packages_]] as const as [label, rows] (label)}
						{#if rows.length}
							<div>
								<div class="lh">{label}</div>
								<div class="list">
									{#each rows as { it, k } (it.id)}
										{@const net = c.totals?.lines[k]}
										<div class="li">
											<div class="grow">
												{#if isOpen && canEdit}
													<button class="lnk" style="text-align:left;color:inherit" onclick={() => editItem(it)}>{it.description}</button>
												{:else}{it.description}{/if}
												<small>
													{it.professional_name ?? 'Balcão'}{it.assistant_name ? ` com ${it.assistant_name}` : ''}
													{#if it.package_item_id} · sessão de pacote{/if}
													{#if it.promotion_name} · promoção {it.promotion_name}{/if}
													{#if it.kind === 'package'} · o saldo nasce ao faturar{/if}
													{#if it.courtesy} · cortesia{/if}
													{#if it.discount_cents} · desconto {brl(it.discount_cents)}{/if}
												</small>
											</div>
											{#if it.kind === 'product' && isOpen && canEdit}
												<span class="stp">
													<button onclick={() => setQty(it, -1)} disabled={busy || it.qty_milli <= 1000} aria-label="Menos">−</button>
													<span>{qty(it.qty_milli)}</span>
													<button onclick={() => setQty(it, 1)} disabled={busy} aria-label="Mais">+</button>
												</span>
											{:else if it.qty_milli !== 1000}<span class="sec">{qty(it.qty_milli)}×</span>{/if}
											<span class="v money">
												{#if net && net.net_cents !== net.gross_cents}<s class="sec" style="font-weight:400;margin-right:6px">{brl(net.gross_cents)}</s>{/if}
												{brl(net?.net_cents ?? it.net_cents)}
											</span>
											{#if isOpen && canEdit}
												<button class="btn icon ghost" disabled={busy} onclick={() => removeItem(it)} aria-label="Remover {it.description}"><Icon name="trash" /></button>
											{/if}
										</div>
									{/each}
								</div>
							</div>
						{/if}
					{/each}
					{#if isOpen && canEdit && c.items.length}
						<button class="btn" style="justify-self:start" onclick={() => (insp = 'add')}><Icon name="plus" />Adicionar serviço ou produto</button>
					{/if}

					{#if c.items.length}
						<div>
							<div class="lh">Resumo</div>
							<div class="list sum">
								{#if c.totals}
									<div class="li"><div class="grow">Subtotal</div><span class="v money">{brl(c.totals.subtotal_cents)}</span></div>
									{#if c.totals.item_discount_cents}<div class="li"><div class="grow">Descontos nos itens</div><span class="v money">− {brl(c.totals.item_discount_cents)}</span></div>{/if}
									{#if c.totals.courtesy_cents}<div class="li"><div class="grow">Cortesias</div><span class="v money">− {brl(c.totals.courtesy_cents)}</span></div>{/if}
								{/if}
								{#if isOpen && canEdit}
									<div class="li">
										<div class="grow"><label for="cm-desc">Desconto geral (R$)</label><small>Rateado entre os itens; reduz a base da comissão</small></div>
										<input
											class="inp"
											id="cm-desc"
											inputmode="decimal"
											style="width:110px;text-align:right"
											placeholder="0,00"
											value={c.discount_cents ? moneyInput(c.discount_cents) : ''}
											onchange={(e) => {
												const v = e.currentTarget.value.trim() ? parseMoney(e.currentTarget.value) : 0;
												if (v === null || v < 0) return toasts.error('Desconto inválido. Use o formato 10,00.');
												header({ discount_cents: v });
											}}
										/>
									</div>
								{:else if c.totals?.general_discount_cents}
									<div class="li"><div class="grow">Desconto geral</div><span class="v money">− {brl(c.totals.general_discount_cents)}</span></div>
								{/if}
								{#if c.coupon_id}
									<div class="li">
										<div class="grow">Cupom {c.coupon_code}<small>{c.coupon_name}{#if c.coupon_error} · <span class="neg">{c.coupon_error}</span>{/if}</small></div>
										<span class="v money">− {brl(c.coupon_cents)}</span>
										{#if isOpen && canEdit}<button class="btn icon ghost" disabled={busy} onclick={removeCoupon} aria-label="Tirar cupom"><Icon name="x" /></button>{/if}
									</div>
								{:else if isOpen && canEdit}
									<div class="li">
										<div class="grow"><label for="cm-cupom">Cupom</label></div>
										<form class="row-flex" onsubmit={(e) => { e.preventDefault(); applyCoupon(); }}>
											<input class="inp" id="cm-cupom" style="width:130px;text-transform:uppercase" placeholder="Código" bind:value={couponCode} maxlength="20" />
											<button class="btn" disabled={busy || !couponCode.trim()}>Aplicar</button>
										</form>
									</div>
								{/if}
								{#if c.tip_cents}<div class="li"><div class="grow">Gorjeta</div><span class="v money">{brl(c.tip_cents)}</span></div>{/if}
								<div class="li tot"><div class="grow">Total</div><span class="v money">{brl((c.totals?.total_cents ?? c.total_cents) + c.tip_cents)}</span></div>
								{#if c.debt_cents}<div class="li"><div class="grow">Ficou em débito</div><span class="v money">{brl(c.debt_cents)}</span></div>{/if}
							</div>
						</div>
					{/if}

					{#if isOpen && c.wallet && (c.wallet.credit_cents || c.wallet.cashback_cents || c.wallet.debt_cents)}
						<div class="banner">
							{c.client_name?.split(' ')[0]} tem
							{[c.wallet.credit_cents ? `${brl(c.wallet.credit_cents)} de crédito` : '', c.wallet.cashback_cents ? `${brl(c.wallet.cashback_cents)} de cashback` : '', c.wallet.debt_cents ? `${brl(c.wallet.debt_cents)} em débito` : ''].filter(Boolean).join(', ')}.
							{c.wallet.credit_cents || c.wallet.cashback_cents ? 'Use na hora de cobrar.' : ''}
						</div>
					{/if}

					{#if c.status === 'billed' && c.commissions.length}
						<details class="why">
							<summary><Icon name="r" class="chev" />Comissões geradas<span class="sec" style="margin-left:auto">{brl(comTotal)}</span></summary>
							<div class="why-b">
								<table>
									<tbody>
										{#each c.commissions as e (e.id)}
											{@const it = c.items.find((i) => i.id === e.order_item_id)}
											<tr>
												<td>
													{it?.description ?? KIND[e.kind]}<br />
													<span class="sec">{e.professional_name} · {KIND[e.kind]}{e.rate_bp ? ` · ${pct(e.rate_bp)} sobre ${brl(e.base_cents)}` : ''}</span>
												</td>
												<td>{money(e)}</td>
											</tr>
										{/each}
									</tbody>
								</table>
								<p class="sec" style="margin:10px 0 0">
									A base é o valor líquido do item, depois dos descontos. Crédito, cashback e taxas da maquininha não reduzem a base. Gorjeta vai inteira para a profissional.
								</p>
							</div>
						</details>
					{:else if isOpen && c.items.length}
						<p class="help">As comissões são calculadas ao faturar, sobre o valor líquido de cada item.</p>
					{/if}

					{#if c.status === 'billed'}<OrderInvoices orderId={c.id} items={c.items} />{/if}

					{#if c.status === 'billed' && c.transactions.length}
						<details class="why">
							<summary><Icon name="r" class="chev" />Lançamentos no financeiro<span class="sec" style="margin-left:auto">{c.transactions.length}</span></summary>
							<div class="why-b">
								<table>
									<tbody>
										{#each c.transactions as t (t.id)}
											<tr>
												<td>{t.description}<br /><span class="sec">{t.method_name ?? t.category_name} · {t.status === 'settled' ? `recebido ${dateBR(t.settled_on)}` : `previsto ${dateBR(t.due_on)}`}{t.fee_cents ? ` · taxa ${brl(t.fee_cents)}` : ''}</span></td>
												<td>{brl(t.net_cents)}</td>
											</tr>
										{/each}
									</tbody>
								</table>
							</div>
						</details>
					{/if}

					{#if isOpen}
						<div class="cta">
							{#if session.can('sales', 'delete')}
								<button class="btn danger" disabled={busy} onclick={cancelOrder}><Icon name="ban" />Cancelar</button>
							{/if}
							{#if canEdit && session.can('cash', 'create')}
								<button class="btn pri lg" disabled={busy || !c.items.length} onclick={() => (payOpen = true)}>Cobrar {brl(c.totals?.total_cents ?? 0)}</button>
							{:else}
								<p class="help" style="flex:1">Quem tem acesso ao caixa cobra esta comanda.</p>
							{/if}
						</div>
					{:else if c.status === 'billed'}
						<div class="cta">
							{#if devices.printer}<button class="btn" disabled={printing} onclick={() => printReceipt(c.id)}><Icon name="print" />{printing ? 'Imprimindo…' : 'Imprimir recibo'}</button>{/if}
							<button class="btn" disabled={busy} onclick={sendReceipt}><Icon name="msg" />{c.client_phone ? 'Reenviar recibo' : 'Copiar link do recibo'}</button>
							{#if session.can('sales', 'special')}
								<button class="btn" disabled={busy} onclick={reopen}><Icon name="undo" />Reabrir</button>
							{/if}
						</div>
					{/if}
				</div>
			{/if}
		</div>
	{/if}
</Page>

{#if cur}
	<Inspector open={insp === 'add'} title="Adicionar à comanda nº {cur.number}" onclose={() => (insp = null)}>
		{#if insp === 'add'}
			<AddItem order={cur} {services} {products} {pros} {lastPro} onadded={apply} />
		{/if}
	</Inspector>
	<Inspector open={insp === 'item'} title={editing?.description ?? 'Item'} subtitle="Comanda nº {cur.number}" onclose={() => (insp = null)}>
		{#if insp === 'item' && editing}
			<form
				class="stack"
				onsubmit={(e) => {
					e.preventDefault();
					saveItem();
				}}
			>
				<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
					<div class="field"><label for="it-p">Preço unitário (R$)</label><input id="it-p" class="inp" inputmode="decimal" bind:value={ed.price} /></div>
					<div class="field"><label for="it-d">Desconto no item (R$)</label><input id="it-d" class="inp" inputmode="decimal" placeholder="0,00" bind:value={ed.discount} /></div>
				</div>
				{#if editing.kind === 'product'}
					<div class="field"><label for="it-q">Quantidade</label><input id="it-q" class="inp" type="number" min="1" step="1" bind:value={ed.qty} /></div>
				{/if}
				<div class="field">
					<label for="it-pro">{editing.kind === 'service' ? 'Profissional' : 'Quem vendeu'}</label>
					<select id="it-pro" class="inp" bind:value={ed.pro} disabled={!session.can('sales', 'view_all')}>
						{#if editing.kind === 'product'}<option value="">Ninguém (balcão)</option>{/if}
						{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
					</select>
				</div>
				{#if editing.kind === 'service'}
					<div class="field">
						<label for="it-as">Auxiliar</label>
						<select id="it-as" class="inp" bind:value={ed.assistant}>
							<option value="">Sem auxiliar</option>
							{#each pros.filter((p) => p.id !== ed.pro) as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
						</select>
					</div>
				{/if}
				<label class="sw-row"><span>Cortesia ou permuta<small class="help" style="display:block">Registra o valor, mas não cobra nem gera comissão</small></span><input type="checkbox" class="sw" bind:checked={ed.courtesy} /></label>
				{#if edErr}<div class="banner err" role="alert">{edErr}</div>{/if}
				<div class="row-flex">
					<button class="btn pri" disabled={busy}>Salvar</button>
					<button type="button" class="btn danger" disabled={busy} onclick={() => editing && removeItem(editing)}><Icon name="trash" />Remover</button>
				</div>
			</form>
		{/if}
	</Inspector>
	<PaySheet order={cur} {methods} bind:open={payOpen} onbilled={billed} />
{/if}
