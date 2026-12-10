<script lang="ts">
	// Estoque e compras (seção 5.8): posição por unidade, movimentos, ajustes,
	// perdas, transferências, compras com rateio e contas a pagar, fornecedores.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { ApiError, del, get, post, put, qs } from '#lib/api/client.ts';
	import type { Account, Purchase, PurchaseDetail, StockMovement, StockPosition, Supplier } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateBR, dateTimeBR, downloadCsv, measureQty, parseQty, qty } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import LotsView from '#lib/stock/LotsView.svelte';
	import RequestsView from '#lib/stock/RequestsView.svelte';
	import InventoryView from '#lib/stock/InventoryView.svelte';
	import NfeImport from '#lib/stock/NfeImport.svelte';
	import RestockView from '#lib/stock/RestockView.svelte';
	import type { StockLot } from '#lib/api/types.ts';

	type View = 'posicao' | 'sugestao' | 'validades' | 'pedidos' | 'inventario' | 'compras' | 'fornecedores';
	type Only = '' | 'low' | 'out' | 'use' | 'sale';
	const sp = page.url.searchParams;
	const visao = sp.get('visao');
	let view = $state<View>(visao === 'consumo' ? 'sugestao' : (visao as View) || 'posicao');
	let rtab = $state<'compra' | 'consumo'>(visao === 'consumo' ? 'consumo' : 'compra');
	let only = $state<Only>((sp.get('filtro') as Only) || '');
	let pst = $state<'' | 'draft' | 'received' | 'cancelled'>('');
	let q = $state('');
	const units = $derived(session.me?.units ?? []);
	let unit = $state('');

	const canCost = $derived(session.can('stock', 'view_all'));
	const canCreate = $derived(session.can('stock', 'create'));
	const canEdit = $derived(session.can('stock', 'edit'));
	const canSpecial = $derived(session.can('stock', 'special'));
	const canDelete = $derived(session.can('stock', 'delete'));
	const canFin = $derived(session.can('finance', 'create'));

	let positions = $state<StockPosition[] | null>(null);
	let purchases = $state<Purchase[] | null>(null);
	let suppliers = $state<Supplier[] | null>(null);
	let failed = $state(false);
	let accounts = $state<Account[]>([]);
	let today = $state(new Date().toISOString().slice(0, 10));

	let seq = 0;
	async function load() {
		const my = ++seq;
		try {
			if (view === 'posicao') {
				const v = await get<StockPosition[]>(`/stock/positions${qs({ unit_id: unit || null, only: only || null, q: q.trim() || null })}`);
				if (my === seq) positions = v;
			} else if (view === 'compras') {
				const v = await get<Purchase[]>(`/stock/purchases${qs({ status: pst || null, q: q.trim() || null })}`);
				if (my === seq) purchases = v;
			} else if (view === 'fornecedores') {
				const v = await get<Supplier[]>('/stock/suppliers');
				if (my === seq) suppliers = v;
			}
			if (my === seq) failed = false;
		} catch {
			if (my === seq) failed = true;
		}
	}
	$effect(() => {
		void view;
		void only;
		void pst;
		void unit;
		const t = setTimeout(load, q ? 250 : 0);
		void q;
		return () => clearTimeout(t);
	});
	$effect(() => {
		const u = new URL(page.url.href);
		u.searchParams.set('visao', view);
		if (only) u.searchParams.set('filtro', only);
		else u.searchParams.delete('filtro');
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
	$effect(() => {
		if (canFin) get<Account[]>('/finance/accounts').then((a) => (accounts = a.filter((x) => x.active))).catch(() => {});
		get<{ today: string }>('/finance/summary').then((o) => (today = o.today)).catch(() => {});
		if (!suppliers) get<Supplier[]>('/stock/suppliers').then((s) => (suppliers = s)).catch(() => {});
	});
	// Lista completa para escolher produtos na compra.
	let allProducts = $state<StockPosition[]>([]);
	async function loadAll() {
		allProducts = await get<StockPosition[]>('/stock/positions').catch(() => []);
	}

	const low = $derived((positions ?? []).filter((p) => p.qty_milli < p.min_stock_milli).length);
	const stockValue = $derived((positions ?? []).reduce((s, p) => s + p.value_cents, 0));
	const status = (p: StockPosition) => (p.qty_milli <= 0 ? 'out' : p.qty_milli < p.min_stock_milli ? 'low' : 'ok');
	const pkgs = (p: { qty_milli: number; content_milli: number; measure: string }) =>
		p.measure === 'un' ? '' : `${qty(Math.round((p.qty_milli * 1000) / p.content_milli))} emb.`;

	// ---- inspetores ----
	let insp = $state<'product' | 'adjust' | 'transfer' | 'purchase' | 'pview' | 'receive' | 'supplier' | null>(null);
	let busy = $state(false);
	let err = $state('');
	let cur = $state<StockPosition | null>(null);
	let moves = $state<StockMovement[] | null>(null);

	async function openProduct(p: StockPosition) {
		cur = p;
		moves = null;
		insp = 'product';
		moves = await get<StockMovement[]>(`/stock/movements${qs({ product_id: p.product_id, unit_id: unit || null, limit: 60 })}`).catch(() => []);
	}

	// ajuste
	let adj = $state({ mode: 'loss' as 'loss' | 'count' | 'in', qty: '', notes: '', lot: '' });
	let curLots = $state<StockLot[]>([]);
	function openAdjust(mode: 'loss' | 'count' | 'in') {
		adj = { mode, qty: mode === 'count' && cur ? qty(cur.qty_milli) : '', notes: '', lot: '' };
		err = '';
		insp = 'adjust';
		curLots = [];
		if (mode === 'loss' && cur) {
			const pid = cur.product_id;
			get<StockLot[]>(`/stock/lots${qs({ unit_id: unit || null })}`).then((l) => (curLots = l.filter((x) => x.product_id === pid && (x.lot || x.expires_on)))).catch(() => {});
		}
	}
	const lotKey = (l: StockLot) => `${l.lot}|${l.expires_on ?? ''}`;
	function pickLot() {
		const l = curLots.find((x) => lotKey(x) === adj.lot);
		if (l) {
			adj.qty = qty(l.qty_milli);
			if (!adj.notes && l.state === 'expired') adj.notes = 'Vencido';
		}
	}
	async function saveAdjust() {
		if (!cur) return;
		const n = parseQty(adj.qty);
		if (n === null) {
			err = 'Informe a quantidade.';
			return;
		}
		busy = true;
		err = '';
		try {
			const l = adj.mode === 'loss' ? curLots.find((x) => lotKey(x) === adj.lot) : undefined;
			const m = await post<StockMovement>('/stock/adjustments', {
				unit_id: l?.unit_id ?? (unit || null), product_id: cur.product_id, mode: adj.mode, qty_milli: n, notes: adj.notes, lot: l ? l.lot : null, expires_on: l?.expires_on ?? null
			});
			toasts.show(`${cur.name}: ${m.qty_milli > 0 ? '+' : ''}${measureQty(m.qty_milli, cur.measure)}`);
			await load();
			const fresh = positions?.find((p) => p.product_id === cur!.product_id);
			if (fresh) openProduct(fresh);
			else insp = null;
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível ajustar.';
		} finally {
			busy = false;
		}
	}

	// transferência
	let tr = $state({ from: '', to: '', qty: '', notes: '' });
	function openTransfer() {
		tr = { from: unit || units[0]?.id || '', to: units.find((u) => u.id !== (unit || units[0]?.id))?.id ?? '', qty: '', notes: '' };
		err = '';
		insp = 'transfer';
	}
	async function saveTransfer() {
		if (!cur) return;
		busy = true;
		err = '';
		try {
			await post('/stock/transfers', { from_unit_id: tr.from, to_unit_id: tr.to, product_id: cur.product_id, qty_milli: parseQty(tr.qty) ?? 0, notes: tr.notes });
			toasts.show('Transferência registrada');
			insp = null;
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível transferir.';
		} finally {
			busy = false;
		}
	}

	// ---- compra ----
	type Line = { product_id: string; name: string; measure: string; content_milli: number; qty: string; cost: number; lot: string; expires_on: string };
	type Draft = { id: string; version: number; supplier_id: string; document: string; issued_on: string; freight: number; other: number; discount: number; update_cost: boolean; notes: string; items: Line[] };
	let pd = $state<Draft>(blank());
	let det = $state<PurchaseDetail | null>(null);
	let pick = $state('');
	function blank(): Draft {
		return { id: '', version: 0, supplier_id: '', document: '', issued_on: today, freight: 0, other: 0, discount: 0, update_cost: true, notes: '', items: [] };
	}
	async function openNewPurchase(withProduct?: StockPosition) {
		pd = blank();
		err = '';
		pick = '';
		await loadAll();
		if (withProduct) addLine(withProduct);
		insp = 'purchase';
	}
	function addLine(p: StockPosition) {
		const pkgCost = p.cost_cents;
		pd.items = [...pd.items, { product_id: p.product_id, name: p.name, measure: p.measure, content_milli: p.content_milli, qty: '1', cost: pkgCost, lot: '', expires_on: '' }];
		pick = '';
	}
	const matches = $derived.by(() => {
		const t = pick.trim().toLowerCase();
		if (!t) return [];
		return allProducts.filter((p) => p.name.toLowerCase().includes(t) || p.barcode === t || (p.brand_name ?? '').toLowerCase().includes(t)).slice(0, 6);
	});
	const lineTotal = (l: Line) => Math.round(((parseQty(l.qty) ?? 0) * l.cost) / 1000);
	const itemsSum = $derived(pd.items.reduce((s, l) => s + lineTotal(l), 0));
	const grand = $derived(itemsSum + pd.freight + pd.other - pd.discount);

	async function openPurchase(p: Purchase) {
		det = null;
		err = '';
		insp = 'pview';
		try {
			det = await get<PurchaseDetail>(`/stock/purchases/${p.id}`);
		} catch (x) {
			toasts.error(x);
			insp = null;
		}
	}
	async function editDraft() {
		if (!det) return;
		await loadAll();
		pd = {
			id: det.id, version: det.version, supplier_id: det.supplier_id ?? '', document: det.document, issued_on: det.issued_on,
			freight: det.freight_cents, other: det.other_cents, discount: det.discount_cents, update_cost: det.update_cost, notes: det.notes,
			items: det.items.map((i) => ({ product_id: i.product_id, name: i.product_name, measure: i.measure, content_milli: i.content_milli, qty: qty(i.qty_milli), cost: i.unit_cost_cents, lot: i.lot, expires_on: i.expires_on ?? '' }))
		};
		insp = 'purchase';
	}
	async function savePurchase(thenReceive: boolean) {
		busy = true;
		err = '';
		try {
			const body = {
				supplier_id: pd.supplier_id || null, document: pd.document, issued_on: pd.issued_on || null, freight_cents: pd.freight,
				other_cents: pd.other, discount_cents: pd.discount, update_cost: pd.update_cost, notes: pd.notes, version: pd.id ? pd.version : null,
				items: pd.items.map((l) => ({ product_id: l.product_id, qty_milli: parseQty(l.qty) ?? 0, unit_cost_cents: l.cost, lot: l.lot, expires_on: l.expires_on || null }))
			};
			det = pd.id ? await put<PurchaseDetail>(`/stock/purchases/${pd.id}`, body) : await post<PurchaseDetail>('/stock/purchases', body);
			toasts.show(`Compra nº ${det.number} salva`);
			load();
			if (thenReceive && canEdit) openReceive();
			else insp = 'pview';
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		} finally {
			busy = false;
		}
	}

	// recebimento
	let rc = $state({ payment: 'later' as 'later' | 'paid' | 'none', n: 1, first: 30, dues: [] as { due_on: string; amount_cents: number }[], account: '', paid_on: '' });
	async function openReceive() {
		if (!det) return;
		rc = { payment: canFin ? 'later' : 'none', n: 1, first: 30, dues: [], account: accounts.find((a) => a.kind === 'bank')?.id ?? '', paid_on: today };
		err = '';
		insp = 'receive';
		if (!canFin) return;
		const nd = (det.nfe_dues ?? []).filter((d) => d.due_on);
		if (nd.length && nd.reduce((s, d) => s + d.amount_cents, 0) === det.total_cents) {
			rc.n = nd.length;
			rc.dues = nd.map((d) => ({ due_on: d.due_on!, amount_cents: d.amount_cents }));
		} else await resplit();
	}
	let nfeOpen = $state(false);
	let reqView = $state<{ start: () => void } | null>(null);
	function imported(d: PurchaseDetail) {
		det = d;
		view = 'compras';
		pst = '';
		load();
		insp = 'pview';
	}
	async function resplit() {
		if (!det) return;
		rc.dues = await get<{ due_on: string; amount_cents: number }[]>(`/stock/purchases/split${qs({ total_cents: det.total_cents, n: rc.n, first_in: rc.first })}`).catch(() => []);
	}
	const duesSum = $derived(rc.dues.reduce((s, d) => s + d.amount_cents, 0));
	async function doReceive() {
		if (!det) return;
		busy = true;
		err = '';
		try {
			const body = rc.payment === 'later' ? { payment: 'later', dues: rc.dues } : rc.payment === 'paid' ? { payment: 'paid', account_id: rc.account || null, paid_on: rc.paid_on || null } : { payment: 'none' };
			det = await post<PurchaseDetail>(`/stock/purchases/${det.id}/receive`, body);
			toasts.show(`Compra nº ${det.number} recebida: ${det.item_count} ${det.item_count === 1 ? 'item entrou' : 'itens entraram'} no estoque`);
			insp = 'pview';
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível receber.';
		} finally {
			busy = false;
		}
	}
	async function cancelPurchase() {
		if (!det) return;
		const reason = await dialog.reason(
			`Cancelar a compra nº ${det.number}?`,
			det.status === 'received' ? 'Os itens saem do estoque e as contas em aberto são canceladas. O custo dos produtos não volta.' : 'O rascunho fica no histórico como cancelado.',
			'Cancelar compra'
		);
		if (reason === null) return;
		busy = true;
		try {
			det = await post<PurchaseDetail>(`/stock/purchases/${det.id}/cancel`, { reason });
			toasts.show('Compra cancelada');
			load();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = false;
		}
	}

	// ---- fornecedor ----
	let sup = $state({ id: '', version: 0, name: '', document: '', phone: '', email: '', contact: '', notes: '', active: true });
	function openSupplier(s?: Supplier) {
		sup = s
			? { id: s.id, version: s.version, name: s.name, document: s.document ?? '', phone: s.phone ?? '', email: s.email ?? '', contact: s.contact, notes: s.notes, active: s.active }
			: { id: '', version: 0, name: '', document: '', phone: '', email: '', contact: '', notes: '', active: true };
		err = '';
		insp = 'supplier';
	}
	async function saveSupplier() {
		busy = true;
		err = '';
		try {
			const body = { name: sup.name, document: sup.document || null, phone: sup.phone || null, email: sup.email || null, contact: sup.contact, notes: sup.notes, active: sup.active };
			const s = sup.id ? await put<Supplier>(`/stock/suppliers/${sup.id}`, { ...body, version: sup.version }) : await post<Supplier>('/stock/suppliers', body);
			toasts.show(`${s.name} salvo`);
			if (insp === 'supplier') insp = pd.items.length || pd.id ? 'purchase' : null;
			if (!sup.id) pd.supplier_id = s.id;
			suppliers = await get<Supplier[]>('/stock/suppliers');
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		} finally {
			busy = false;
		}
	}
	async function deleteSupplier() {
		if (!(await dialog.confirm(`Excluir ${sup.name}?`, 'As compras antigas continuam com o nome.', 'Excluir'))) return;
		try {
			await del(`/stock/suppliers/${sup.id}`);
			toasts.show('Fornecedor excluído');
			insp = null;
			suppliers = await get<Supplier[]>('/stock/suppliers');
		} catch (x) {
			toasts.error(x);
		}
	}

	function exportCsv() {
		if (view === 'posicao' && positions) {
			downloadCsv('estoque.csv', [
				['Produto', 'Marca', 'Saldo', 'Unidade', 'Mínimo', 'Custo da embalagem', 'Valor em estoque', 'Saída em 30 dias'],
				...positions.map((p) => [p.name, p.brand_name, (p.qty_milli / 1000).toFixed(3), p.measure, (p.min_stock_milli / 1000).toFixed(3),
					(p.cost_cents / 100).toFixed(2), (p.value_cents / 100).toFixed(2), (p.out_30d_milli / 1000).toFixed(3)])
			]);
		} else if (view === 'compras' && purchases) {
			downloadCsv('compras.csv', [
				['Nº', 'Data', 'Fornecedor', 'Documento', 'Itens', 'Frete', 'Despesas', 'Desconto', 'Total', 'Situação'],
				...purchases.map((p) => [p.number, p.issued_on, p.supplier_name, p.document, (p.items_cents / 100).toFixed(2), (p.freight_cents / 100).toFixed(2),
					(p.other_cents / 100).toFixed(2), (p.discount_cents / 100).toFixed(2), (p.total_cents / 100).toFixed(2), PST[p.status]])
			]);
		}
	}

	const REASON: Record<string, string> = {
		sale: 'Venda', consumption: 'Consumo em serviço', purchase: 'Compra', adjust: 'Ajuste', reversal: 'Estorno', transfer: 'Transferência', loss: 'Perda', internal_sale: 'Venda interna'
	};
	const PST: Record<string, string> = { draft: 'Rascunho', received: 'Recebida', cancelled: 'Cancelada' };
	const PCOLOR: Record<string, string> = { draft: 'var(--st-agu)', received: 'var(--st-fat)', cancelled: 'var(--st-canc)' };
</script>

<Page title="Estoque e compras" subtitle={view === 'posicao' && positions ? `${positions.length} produtos${canCost ? ` · ${brl(stockValue)} em estoque` : ''}` : ''}>
	{#snippet actions()}
		<span class="sp"></span>
		<Seg label="Visão" bind:value={view} options={[['posicao', 'Estoque'], ['sugestao', 'Sugestão'], ['validades', 'Validades'], ['pedidos', 'Pedidos'], ['inventario', 'Inventário'], ['compras', 'Compras'], ['fornecedores', 'Fornecedores']]} />
		{#if view === 'pedidos'}
			{#if canEdit || session.me?.professional_id}<button class="btn pri" onclick={() => reqView?.start()}><Icon name="plus" />Pedir produto</button>{/if}
		{:else if view === 'validades' || view === 'inventario' || view === 'sugestao'}
			<!-- ações ficam dentro da visão -->
		{:else if view === 'fornecedores' && canCreate}
			<button class="btn pri" onclick={() => openSupplier()}><Icon name="plus" />Novo fornecedor</button>
		{:else if canCreate}
			{#if view === 'compras'}<button class="btn" onclick={() => (nfeOpen = true)}><Icon name="file" />Importar XML da NF-e</button>{/if}
			<button class="btn pri" onclick={() => openNewPurchase()}><Icon name="plus" />Nova compra</button>
		{/if}
	{/snippet}

	{#if failed}
		<Empty text="Não foi possível carregar o estoque. Verifique a conexão.">
			<button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button>
		</Empty>
	{:else if view === 'posicao'}
		<div class="fin-bar">
			<Seg label="Filtro" bind:value={only} options={[['', 'Todos'], ['low', `Abaixo do mínimo${low ? ` (${low})` : ''}`], ['out', 'Zerados'], ['use', 'Uso interno'], ['sale', 'Venda']]} />
			{#if units.length > 1}
				<select class="inp" bind:value={unit} aria-label="Unidade"><option value="">Todas as unidades</option>{#each units as u (u.id)}<option value={u.id}>{u.name}</option>{/each}</select>
			{/if}
			<input class="inp grow" type="search" placeholder="Buscar produto, marca ou código de barras" bind:value={q} aria-label="Buscar" />
			<button class="btn" onclick={exportCsv} disabled={!positions?.length}><Icon name="down" />Exportar</button>
		</div>
		{#if !positions}
			<div class="skeleton" style="height:300px"></div>
		{:else if !positions.length}
			<Empty text={only || q ? 'Nenhum produto com esses filtros.' : 'Nenhum produto cadastrado. Cadastre em Serviços e produtos.'}>
				{#if !only && !q}<a class="btn" href="/catalogo?aba=produtos"><Icon name="tag2" />Cadastrar produtos</a>{/if}
			</Empty>
		{:else}
			<table class="tbl">
				<thead>
					<tr>
						<th>Produto</th>
						<th class="num">Saldo</th>
						<th class="num opt">Mínimo</th>
						<th class="num opt">Saída 30 dias</th>
						{#if canCost}<th class="num opt">Custo</th><th class="num">Valor</th>{/if}
						<th>Situação</th>
					</tr>
				</thead>
				<tbody>
					{#each positions as p (p.product_id)}
						{@const s = status(p)}
						<tr onclick={() => openProduct(p)}>
							<td>{p.name}<div class="sec" style="font-size:12px">{[p.brand_name, p.for_use && !p.sellable ? 'Uso interno' : p.sellable && !p.for_use ? 'Venda' : 'Venda e uso'].filter(Boolean).join(' · ')}</div></td>
							<td class="num" class:neg={p.qty_milli < 0}>{measureQty(p.qty_milli, p.measure)}{#if pkgs(p)}<div class="sec" style="font-size:12px">{pkgs(p)}</div>{/if}</td>
							<td class="num opt">{p.min_stock_milli ? measureQty(p.min_stock_milli, p.measure) : '—'}</td>
							<td class="num opt">{p.out_30d_milli ? measureQty(p.out_30d_milli, p.measure) : '—'}</td>
							{#if canCost}<td class="num money opt">{brl(p.cost_cents)}</td><td class="num money">{brl(p.value_cents)}</td>{/if}
							<td>
								{#if s === 'out'}<span class="tag"><i style="background:var(--danger)"></i>Zerado</span>
								{:else if s === 'low'}<span class="tag"><i style="background:var(--st-agu)"></i>Abaixo do mínimo</span>
								{:else}<span class="tag"><i style="background:var(--st-fat)"></i>Ok</span>{/if}
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
			<p class="help" style="margin-top:12px">Vendas e serviços faturados dão baixa sozinhos (pelos produtos consumidos de cada serviço). Clique num produto para ver os movimentos ou ajustar.</p>
		{/if}
	{:else if view === 'sugestao'}
		<RestockView bind:tab={rtab} />
	{:else if view === 'validades' || view === 'pedidos' || view === 'inventario'}
		{#if units.length > 1 && view !== 'pedidos'}
			<div class="fin-bar"><select class="inp" bind:value={unit} aria-label="Unidade"><option value="">Todas as unidades</option>{#each units as u (u.id)}<option value={u.id}>{u.name}</option>{/each}</select></div>
		{/if}
		{#if view === 'validades'}
			<div class="fin-bar"><input class="inp grow" type="search" placeholder="Buscar produto ou lote" bind:value={q} aria-label="Buscar" /></div>
			<LotsView {unit} {q} />
		{:else if view === 'pedidos'}
			<div class="fin-bar"><input class="inp grow" type="search" placeholder="Buscar produto, profissional ou nº" bind:value={q} aria-label="Buscar" /></div>
			<RequestsView {q} bind:this={reqView} />
		{:else}
			<InventoryView {unit} />
		{/if}
	{:else if view === 'compras'}
		<div class="fin-bar">
			<Seg label="Situação" bind:value={pst} options={[['', 'Todas'], ['draft', 'Rascunhos'], ['received', 'Recebidas'], ['cancelled', 'Canceladas']]} />
			<input class="inp grow" type="search" placeholder="Buscar fornecedor, nota ou produto" bind:value={q} aria-label="Buscar" />
			<button class="btn" onclick={exportCsv} disabled={!purchases?.length}><Icon name="down" />Exportar</button>
		</div>
		{#if !purchases}
			<div class="skeleton" style="height:300px"></div>
		{:else if !purchases.length}
			<Empty text={pst || q ? 'Nenhuma compra com esses filtros.' : 'Nenhuma compra lançada. Lance a primeira para dar entrada no estoque e gerar as contas a pagar.'}>
				{#if canCreate && !pst && !q}<button class="btn pri" onclick={() => openNewPurchase()}><Icon name="plus" />Nova compra</button>{/if}
			</Empty>
		{:else}
			<table class="tbl">
				<thead><tr><th>Nº</th><th>Data</th><th>Fornecedor</th><th class="opt">Itens</th><th class="num">Total</th><th>Situação</th><th class="opt">Pagamento</th></tr></thead>
				<tbody>
					{#each purchases as p (p.id)}
						<tr onclick={() => openPurchase(p)}>
							<td class="num" style="text-align:left">{p.number}</td>
							<td>{dateBR(p.issued_on)}</td>
							<td>{p.supplier_name ?? '—'}{#if p.document}<div class="sec" style="font-size:12px">{p.document}</div>{/if}</td>
							<td class="opt">{p.item_count}</td>
							<td class="num money" style="font-weight:600">{brl(p.total_cents)}</td>
							<td><span class="tag"><i style="background:{PCOLOR[p.status]}"></i>{PST[p.status]}</span></td>
							<td class="opt sec">{p.status !== 'received' ? '' : p.open_cents ? `${brl(p.open_cents)} a pagar` : p.paid_cents ? 'Pago' : 'Sem financeiro'}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		{/if}
	{:else if !suppliers}
		<div class="skeleton" style="height:300px"></div>
	{:else if !suppliers.length}
		<Empty text="Nenhum fornecedor cadastrado.">{#if canCreate}<button class="btn pri" onclick={() => openSupplier()}><Icon name="plus" />Novo fornecedor</button>{/if}</Empty>
	{:else}
		<table class="tbl">
			<thead><tr><th>Fornecedor</th><th class="opt">Documento</th><th>Contato</th><th class="num">Compras</th></tr></thead>
			<tbody>
				{#each suppliers as s (s.id)}
					<tr onclick={() => openSupplier(s)} class:off={!s.active}>
						<td>{s.name}{#if !s.active}<div class="sec" style="font-size:12px">Inativo</div>{/if}</td>
						<td class="opt">{s.document ?? '—'}</td>
						<td>{[s.contact, s.phone, s.email].filter(Boolean).join(' · ') || '—'}</td>
						<td class="num">{s.purchases}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
</Page>

<Inspector open={insp === 'product'} title={cur?.name ?? ''} subtitle={cur ? `Saldo ${measureQty(cur.qty_milli, cur.measure)}` : ''} onclose={() => (insp = null)}>
	{#if insp === 'product' && cur}
		{@const p = cur}
		<div class="list card">
			<div class="li"><div class="grow">Saldo</div><span class="v">{measureQty(p.qty_milli, p.measure)}{pkgs(p) ? ` · ${pkgs(p)}` : ''}</span></div>
			<div class="li"><div class="grow">Estoque mínimo</div><span class="v">{p.min_stock_milli ? measureQty(p.min_stock_milli, p.measure) : 'não definido'}</span></div>
			<div class="li"><div class="grow">Embalagem</div><span class="v">{measureQty(p.content_milli, p.measure)}</span></div>
			{#if canCost}<div class="li"><div class="grow">Custo médio da embalagem</div><span class="v money">{brl(p.cost_cents)}</span></div>{/if}
			{#if p.last_purchase_at}<div class="li"><div class="grow">Última compra</div><span class="v">{dateBR(p.last_purchase_at)}</span></div>{/if}
		</div>
		<div class="row-flex" style="flex-wrap:wrap">
			{#if canCreate}<button class="btn pri" onclick={() => openNewPurchase(p)}><Icon name="truck" />Comprar</button>{/if}
			{#if canEdit}<button class="btn" onclick={() => openAdjust('loss')}><Icon name="ban" />Registrar perda</button>{/if}
			{#if canSpecial}<button class="btn" onclick={() => openAdjust('count')}><Icon name="list" />Ajustar pela contagem</button>{/if}
			{#if canSpecial}<button class="btn" onclick={() => openAdjust('in')}><Icon name="plus" />Entrada sem compra</button>{/if}
			{#if canEdit && units.length > 1}<button class="btn" onclick={openTransfer}><Icon name="repeat" />Transferir</button>{/if}
		</div>
		<h3 class="cap" style="margin:0">Movimentos</h3>
		{#if !moves}
			<div class="skeleton" style="height:160px"></div>
		{:else if !moves.length}
			<p class="sec">Nenhum movimento ainda.</p>
		{:else}
			<div class="list card">
				{#each moves as m (m.id)}
					<div class="li">
						<div class="grow">
							{REASON[m.reason]}{m.order_number ? ` · comanda nº ${m.order_number}` : ''}{m.purchase_number ? ` · compra nº ${m.purchase_number}` : ''}
							<small>{dateTimeBR(m.created_at)}{m.professional_name ? ` · ${m.professional_name}` : ''}{m.created_by_name && !m.order_number ? ` · ${m.created_by_name}` : ''}{m.lot ? ` · lote ${m.lot}` : ''}{m.expires_on ? ` · vence ${dateBR(m.expires_on)}` : ''}{m.notes && !m.order_number && !m.purchase_number ? ` · ${m.notes}` : ''}</small>
						</div>
						<span class="v" class:neg={m.qty_milli < 0} class:pos={m.qty_milli > 0}>{m.qty_milli > 0 ? '+' : '−'}{measureQty(Math.abs(m.qty_milli), m.measure)}</span>
					</div>
				{/each}
			</div>
		{/if}
	{/if}
</Inspector>

<Inspector open={insp === 'adjust'} title={adj.mode === 'loss' ? 'Registrar perda' : adj.mode === 'count' ? 'Ajustar pela contagem' : 'Entrada sem compra'} subtitle={cur?.name ?? ''} onclose={() => (insp = 'product')}>
	{#if insp === 'adjust' && cur}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); saveAdjust(); }}>
			{#if adj.mode === 'loss' && curLots.length}
				<Field label="Lote" id="aj-l" help="Escolha o lote para dar baixa num lote específico, como o vencido">
					<select id="aj-l" class="inp" bind:value={adj.lot} onchange={pickLot}>
						<option value="">O que vence primeiro</option>
						{#each curLots as l (lotKey(l))}<option value={lotKey(l)}>{l.lot || 'Sem lote'}{l.expires_on ? ` · vence ${dateBR(l.expires_on)}` : ''} · {measureQty(l.qty_milli, l.measure)}{l.state === 'expired' ? ' · vencido' : ''}</option>{/each}
					</select>
				</Field>
			{/if}
			<Field label={adj.mode === 'count' ? `Quanto você contou (${cur.measure})` : `Quantidade (${cur.measure})`} id="aj-q"
				help={adj.mode === 'count' ? `O sistema tem ${measureQty(cur.qty_milli, cur.measure)}. Lançamos a diferença.` : cur.measure !== 'un' ? `Uma embalagem tem ${measureQty(cur.content_milli, cur.measure)}.` : ''}>
				<input id="aj-q" class="inp" inputmode="decimal" bind:value={adj.qty} />
			</Field>
			<Field label="Motivo" id="aj-n"><input id="aj-n" class="inp" bind:value={adj.notes} maxlength="200" placeholder={adj.mode === 'loss' ? 'Ex.: Frasco quebrou, venceu' : adj.mode === 'count' ? 'Ex.: Inventário de dezembro' : 'Ex.: Saldo inicial, brinde'} /></Field>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !adj.qty || !adj.notes.trim()}>Salvar</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'transfer'} title="Transferir entre unidades" subtitle={cur?.name ?? ''} onclose={() => (insp = 'product')}>
	{#if insp === 'transfer' && cur}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); saveTransfer(); }}>
			<Field label="De" id="tr-f"><select id="tr-f" class="inp" bind:value={tr.from}>{#each units as u (u.id)}<option value={u.id}>{u.name}</option>{/each}</select></Field>
			<Field label="Para" id="tr-t"><select id="tr-t" class="inp" bind:value={tr.to}>{#each units as u (u.id)}<option value={u.id}>{u.name}</option>{/each}</select></Field>
			<Field label="Quantidade ({cur.measure})" id="tr-q"><input id="tr-q" class="inp" inputmode="decimal" bind:value={tr.qty} /></Field>
			<Field label="Observação" id="tr-n" help="Opcional"><input id="tr-n" class="inp" bind:value={tr.notes} /></Field>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !tr.qty}>Transferir</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'purchase'} title={pd.id ? 'Editar compra' : 'Nova compra'} onclose={() => (insp = pd.id ? 'pview' : null)}>
	{#if insp === 'purchase'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); savePurchase(false); }}>
			<Field label="Fornecedor" id="pu-s">
				<div class="row-flex">
					<select id="pu-s" class="inp grow" bind:value={pd.supplier_id}>
						<option value="">Sem fornecedor</option>
						{#each (suppliers ?? []).filter((s) => s.active || s.id === pd.supplier_id) as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
					</select>
					{#if canCreate}<button type="button" class="btn icon" aria-label="Novo fornecedor" onclick={() => openSupplier()}><Icon name="plus" /></button>{/if}
				</div>
			</Field>
			<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
				<Field label="Nota ou pedido" id="pu-d"><input id="pu-d" class="inp" bind:value={pd.document} placeholder="Ex.: NF 4521" /></Field>
				<Field label="Data" id="pu-i"><input id="pu-i" type="date" class="inp" bind:value={pd.issued_on} max={today} /></Field>
			</div>

			<div class="lh" style="margin:0">Itens</div>
			<div style="position:relative">
				<input class="inp" style="width:100%" type="search" placeholder="Adicionar produto: nome, marca ou código de barras" bind:value={pick} aria-label="Adicionar produto"
					onkeydown={(e) => { if (e.key === 'Enter' && matches[0]) { e.preventDefault(); addLine(matches[0]); } }} />
				{#if matches.length}
					<div class="list card" style="position:absolute;left:0;right:0;top:calc(100% + 4px);z-index:5">
						{#each matches as m (m.product_id)}
							<button type="button" class="li" style="width:100%;text-align:left" onclick={() => addLine(m)}>
								<div class="grow">{m.name}<small>{m.brand_name ?? ''} · saldo {measureQty(m.qty_milli, m.measure)}</small></div>
							</button>
						{/each}
					</div>
				{/if}
			</div>
			{#if !pd.items.length}
				<p class="sec">Nenhum item ainda.</p>
			{:else}
				{#each pd.items as l, ix (ix)}
					<div class="card" style="padding:10px 12px;display:grid;gap:8px">
						<div class="row-flex"><b class="grow">{l.name}</b><button type="button" class="btn icon ghost" aria-label="Remover {l.name}" onclick={() => (pd.items = pd.items.filter((_, i) => i !== ix))}><Icon name="x" /></button></div>
						<div style="display:grid;grid-template-columns:1fr 1fr 1fr;gap:8px">
							<Field label="Embalagens" id="pi-q{ix}"><input id="pi-q{ix}" class="inp" inputmode="decimal" bind:value={l.qty} /></Field>
							<Field label="Custo cada" id="pi-c{ix}"><Money id="pi-c{ix}" bind:value={l.cost} /></Field>
							<Field label="Total" id="pi-t{ix}"><input id="pi-t{ix}" class="inp money" readonly value={brl(lineTotal(l))} tabindex="-1" /></Field>
						</div>
						<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
							<Field label="Lote" id="pi-l{ix}" help="Opcional"><input id="pi-l{ix}" class="inp" bind:value={l.lot} maxlength="40" /></Field>
							<Field label="Validade" id="pi-v{ix}" help="Opcional"><input id="pi-v{ix}" type="date" class="inp" bind:value={l.expires_on} /></Field>
						</div>
						{#if l.measure !== 'un'}<small class="sec">Cada embalagem tem {measureQty(l.content_milli, l.measure)}: entram {measureQty(Math.round(((parseQty(l.qty) ?? 0) * l.content_milli) / 1000), l.measure)}.</small>{/if}
					</div>
				{/each}
			{/if}

			<div style="display:grid;grid-template-columns:1fr 1fr 1fr;gap:8px">
				<Field label="Frete" id="pu-f"><Money id="pu-f" bind:value={pd.freight} /></Field>
				<Field label="Outras despesas" id="pu-o"><Money id="pu-o" bind:value={pd.other} /></Field>
				<Field label="Desconto" id="pu-x"><Money id="pu-x" bind:value={pd.discount} /></Field>
			</div>
			<div class="list card sum">
				<div class="li"><div class="grow">Itens</div><span class="v money">{brl(itemsSum)}</span></div>
				<div class="li tot"><div class="grow">Total da compra</div><span class="v money">{brl(grand)}</span></div>
			</div>
			<label class="sw-row"><span>Atualizar o custo pelo custo médio<small class="help" style="display:block">Frete, despesas e desconto entram no custo de cada item, proporcional ao valor</small></span><input type="checkbox" class="sw" bind:checked={pd.update_cost} /></label>
			<Field label="Observação" id="pu-n" help="Opcional"><input id="pu-n" class="inp" bind:value={pd.notes} /></Field>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div class="row-flex" style="flex-wrap:wrap">
				{#if canEdit}<button type="button" class="btn pri" disabled={busy || !pd.items.length} onclick={() => savePurchase(true)}><Icon name="check" />Salvar e receber</button>{/if}
				<button class="btn" disabled={busy || !pd.items.length}>Salvar rascunho</button>
			</div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'pview'} title={det ? `Compra nº ${det.number}` : 'Compra'} subtitle={det ? `${det.supplier_name ?? 'Sem fornecedor'} · ${dateBR(det.issued_on)}` : ''} onclose={() => (insp = null)}>
	{#if insp === 'pview'}
		{#if !det}
			<div class="skeleton" style="height:240px"></div>
		{:else}
			{@const d = det}
			<div class="row-flex" style="gap:6px;flex-wrap:wrap">
				<span class="tag"><i style="background:{PCOLOR[d.status]}"></i>{PST[d.status]}</span>
				{#if d.received_at}<span class="sec">Recebida em {dateTimeBR(d.received_at)}{d.received_by_name ? ` por ${d.received_by_name}` : ''}</span>{/if}
				{#if d.cancel_reason}<span class="sec">Motivo: {d.cancel_reason}</span>{/if}
			</div>
			<div class="list card">
				{#each d.items as it (it.id)}
					<div class="li">
						<div class="grow">{it.product_name}<small>{qty(it.qty_milli)} × {brl(it.unit_cost_cents)}{it.extras_cents ? ` · rateio ${it.extras_cents > 0 ? '+' : '−'}${brl(Math.abs(it.extras_cents))}` : ''}{it.lot ? ` · lote ${it.lot}` : ''}{it.expires_on ? ` · vence ${dateBR(it.expires_on)}` : ''}</small></div>
						<span class="v money">{brl(it.total_cents)}</span>
					</div>
				{/each}
			</div>
			<div class="list card sum">
				<div class="li"><div class="grow">Itens</div><span class="v money">{brl(d.items_cents)}</span></div>
				{#if d.freight_cents}<div class="li"><div class="grow">Frete</div><span class="v money">{brl(d.freight_cents)}</span></div>{/if}
				{#if d.other_cents}<div class="li"><div class="grow">Outras despesas</div><span class="v money">{brl(d.other_cents)}</span></div>{/if}
				{#if d.discount_cents}<div class="li"><div class="grow">Desconto</div><span class="v money">− {brl(d.discount_cents)}</span></div>{/if}
				<div class="li tot"><div class="grow">Total</div><span class="v money">{brl(d.total_cents)}</span></div>
			</div>
			{#if d.payables.length}
				<h3 class="cap" style="margin:0">Contas a pagar</h3>
				<div class="list card">
					{#each d.payables as t (t.id)}
						<a class="li" href="/financeiro?visao=pagar&mes={t.due_on.slice(0, 7)}">
							<div class="grow">{t.installments > 1 ? `Parcela ${t.installment}/${t.installments}` : 'Pagamento'}<small>Vence {dateBR(t.due_on)}{t.account_name ? ` · ${t.account_name}` : ''}</small></div>
							<span class="v money">{brl(t.gross_cents)}</span>
							<span class="tag"><i style="background:{t.status === 'settled' ? 'var(--st-fat)' : t.status === 'cancelled' ? 'var(--st-canc)' : 'var(--st-agu)'}"></i>{t.status === 'settled' ? 'Pago' : t.status === 'cancelled' ? 'Cancelado' : 'Em aberto'}</span>
						</a>
					{/each}
				</div>
			{/if}
			{#if d.notes}<p class="help">{d.notes}</p>{/if}
			<div class="row-flex" style="flex-wrap:wrap">
				{#if d.status === 'draft' && canEdit}<button class="btn pri" onclick={openReceive}><Icon name="check" />Receber</button>{/if}
				{#if d.status === 'draft' && canEdit}<button class="btn" onclick={editDraft}><Icon name="edit" />Editar</button>{/if}
				{#if d.status !== 'cancelled' && canDelete}<button class="btn danger" disabled={busy} onclick={cancelPurchase}><Icon name="trash" />Cancelar</button>{/if}
			</div>
		{/if}
	{/if}
</Inspector>

<Inspector open={insp === 'receive'} title={det ? `Receber compra nº ${det.number}` : ''} onclose={() => (insp = 'pview')}>
	{#if insp === 'receive' && det}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); doReceive(); }}>
			<div class="total" style="font-size:36px">{brl(det.total_cents)}</div>
			<p class="sec" style="margin:0">{det.item_count} {det.item_count === 1 ? 'item entra' : 'itens entram'} no estoque agora.</p>
			{#if canFin}
				<Seg label="Pagamento" bind:value={rc.payment} options={[['later', 'A pagar'], ['paid', 'Já paguei'], ['none', 'Sem financeiro']]} />
			{/if}
			{#if rc.payment === 'later'}
				<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
					<Field label="Parcelas" id="rc-n">
						<select id="rc-n" class="inp" bind:value={rc.n} onchange={resplit}>{#each Array.from({ length: 12 }, (_, i) => i + 1) as n (n)}<option value={n}>{n}×</option>{/each}</select>
					</Field>
					<Field label="1ª em (dias)" id="rc-f"><input id="rc-f" type="number" min="0" max="365" class="inp" bind:value={rc.first} onchange={resplit} /></Field>
				</div>
				{#each rc.dues as d, ix (ix)}
					<div style="display:grid;grid-template-columns:auto 1fr 1fr;gap:8px;align-items:end">
						<span class="sec" style="padding-bottom:10px">{ix + 1}ª</span>
						<Field label="Vencimento" id="rc-d{ix}"><input id="rc-d{ix}" type="date" class="inp" bind:value={d.due_on} /></Field>
						<Field label="Valor" id="rc-v{ix}"><Money id="rc-v{ix}" bind:value={d.amount_cents} /></Field>
					</div>
				{/each}
				{#if duesSum !== det.total_cents}<div class="banner err" role="alert">As parcelas somam {brl(duesSum)}; faltam {brl(det.total_cents - duesSum)}.</div>{/if}
				<p class="help">As parcelas entram em Financeiro &gt; A pagar, na categoria Compras de estoque.</p>
			{:else if rc.payment === 'paid'}
				<Field label="Saiu da conta" id="rc-a"><select id="rc-a" class="inp" bind:value={rc.account}><option value="">Escolha</option>{#each accounts as a (a.id)}<option value={a.id}>{a.name}</option>{/each}</select></Field>
				<Field label="Data do pagamento" id="rc-p"><input id="rc-p" type="date" class="inp" bind:value={rc.paid_on} max={today} /></Field>
			{:else}
				<p class="help">Nada vai para o financeiro. Use para brinde ou bonificação do fornecedor{canFin ? '' : ', ou peça a quem cuida do financeiro para lançar a conta'}.</p>
			{/if}
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || (rc.payment === 'later' && duesSum !== det.total_cents) || (rc.payment === 'paid' && !rc.account)}><Icon name="check" />Confirmar recebimento</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'supplier'} title={sup.id ? sup.name : 'Novo fornecedor'} onclose={() => (insp = pd.items.length ? 'purchase' : null)}>
	{#if insp === 'supplier'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); saveSupplier(); }}>
			<Field label="Nome" id="su-n"><input id="su-n" class="inp" bind:value={sup.name} disabled={!!sup.id && !canEdit} /></Field>
			<Field label="CNPJ ou CPF" id="su-d" help="Opcional"><input id="su-d" class="inp" inputmode="numeric" bind:value={sup.document} disabled={!!sup.id && !canEdit} /></Field>
			<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
				<Field label="Telefone" id="su-p"><input id="su-p" class="inp" inputmode="tel" bind:value={sup.phone} disabled={!!sup.id && !canEdit} /></Field>
				<Field label="E-mail" id="su-e"><input id="su-e" class="inp" type="email" bind:value={sup.email} disabled={!!sup.id && !canEdit} /></Field>
			</div>
			<Field label="Contato" id="su-c" help="Quem atende, vendedor"><input id="su-c" class="inp" bind:value={sup.contact} disabled={!!sup.id && !canEdit} /></Field>
			<Field label="Observações" id="su-o"><input id="su-o" class="inp" bind:value={sup.notes} disabled={!!sup.id && !canEdit} /></Field>
			{#if sup.id}<label class="sw-row"><span>Ativo</span><input type="checkbox" class="sw" bind:checked={sup.active} disabled={!canEdit} /></label>{/if}
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div class="row-flex">
				{#if !sup.id || canEdit}<button class="btn pri" disabled={busy || !sup.name.trim()}>Salvar</button>{/if}
				{#if sup.id && canDelete}<button type="button" class="btn danger" onclick={deleteSupplier}><Icon name="trash" />Excluir</button>{/if}
			</div>
		</form>
	{/if}
</Inspector>

<NfeImport bind:open={nfeOpen} {unit} onimported={imported} />
