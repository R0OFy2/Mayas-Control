<script lang="ts">
	// Venda rápida de balcão (CM-06): lê o código de barras ou busca o
	// produto, monta o carrinho, recebe e fatura numa só etapa, sem comanda.
	import { ApiError, get, qs, uuid7 } from '#lib/api/client.ts';
	import { isQueued, postQueued } from '#lib/offline/queue.svelte.ts';
	import type { Client, OrderDetail, PaymentMethod, Professional, StockPosition } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, measureQty, phoneBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Money from '#lib/ui/Money.svelte';

	const canSell = $derived(session.can('sales', 'create') && session.can('cash', 'create'));
	let products = $state<StockPosition[] | null>(null);
	let methods = $state<PaymentMethod[]>([]);
	let pros = $state<Professional[]>([]);
	let failed = $state(false);
	async function load() {
		try {
			const [p, m] = await Promise.all([get<StockPosition[]>(`/stock/positions${qs({ only: 'sale' })}`), get<PaymentMethod[]>('/finance/payment-methods')]);
			products = p;
			methods = m.filter((x) => x.active && x.kind !== 'exchange');
			failed = false;
		} catch {
			failed = true;
		}
		get<Professional[]>('/team/professionals').then((x) => (pros = x.filter((y) => y.active))).catch(() => {});
	}
	$effect(() => {
		load();
	});

	type Line = { p: StockPosition; n: number; discount: number };
	let cart = $state<Line[]>([]);
	let find = $state('');
	let scanEl = $state<HTMLInputElement | null>(null);
	const matches = $derived.by(() => {
		const t = find.trim().toLowerCase();
		if (!t || !products) return [];
		return products.filter((p) => p.name.toLowerCase().includes(t) || (p.brand_name ?? '').toLowerCase().includes(t) || p.barcode === t).slice(0, 8);
	});
	function add(p: StockPosition) {
		const l = cart.find((x) => x.p.product_id === p.product_id);
		if (l) l.n += 1;
		else cart.push({ p, n: 1, discount: 0 });
		find = '';
		scanEl?.focus();
	}
	function onScan(e: KeyboardEvent) {
		if (e.key !== 'Enter') return;
		e.preventDefault();
		const t = find.trim();
		if (!t || !products) return;
		const hit = products.find((p) => p.barcode === t) ?? (matches.length === 1 ? matches[0] : null);
		if (hit) add(hit);
		else toasts.error(`Nenhum produto com o código ${t}`);
	}
	const lineTotal = (l: Line) => l.p.sale_price_cents * l.n - l.discount;
	const total = $derived(cart.reduce((s, l) => s + lineTotal(l), 0));
	const units = $derived(cart.reduce((s, l) => s + l.n, 0));

	// cliente (opcional)
	let client = $state<Client | null>(null);
	let cq = $state('');
	let found = $state<Client[]>([]);
	$effect(() => {
		const t = cq.trim();
		if (t.length < 2) {
			found = [];
			return;
		}
		const h = setTimeout(async () => (found = await get<Client[]>(`/clients${qs({ q: t, limit: 6 })}`).catch(() => [])), 180);
		return () => clearTimeout(h);
	});
	let pro = $state('');

	// pagamento
	let method = $state<PaymentMethod | null>(null);
	let received = $state(0);
	let receipt = $state(true);
	let busy = $state(false);
	let err = $state('');
	let saleId = $state(uuid7());
	const change = $derived(method?.kind === 'cash' && received > total ? received - total : 0);
	const short = $derived(method?.kind === 'cash' && received > 0 && received < total);
	let done = $state<OrderDetail | null>(null);

	async function sell() {
		if (!method || !cart.length) return;
		busy = true;
		err = '';
		try {
			const amount = method.kind === 'cash' && received > total ? received : total;
			const r = await postQueued<OrderDetail>('/orders/quick', {
				id: saleId, client_id: client?.id ?? null, professional_id: pro || null,
				items: cart.map((l) => ({ product_id: l.p.product_id, qty_milli: l.n * 1000, discount_cents: l.discount })),
				payments: [{ kind: 'method', method_id: method.id, amount_cents: amount, installments: 1 }],
				send_receipt: receipt && !!client?.phone
			}, `Venda de balcão · ${brl(total)}`);
			if (isQueued(r)) {
				toasts.show('Sem internet: a venda ficou guardada neste computador e sobe sozinha quando a conexão voltar');
				next();
				return;
			}
			done = r;
			toasts.show(`Venda nº ${done.number} registrada`);
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível registrar. Verifique a conexão e tente de novo: a venda não é registrada duas vezes.';
		} finally {
			busy = false;
		}
	}
	function next() {
		cart = [];
		client = null;
		cq = '';
		pro = '';
		method = null;
		received = 0;
		err = '';
		done = null;
		saleId = uuid7();
		setTimeout(() => scanEl?.focus(), 0);
	}
	const ICON: Record<string, string> = { cash: 'cash', pix: 'pix', debit: 'card', credit: 'card', voucher: 'gift', transfer: 'send', other: 'wallet' };
</script>

<Page title="Venda rápida" subtitle="Balcão: produtos sem abrir comanda">
	{#if !canSell}
		<Empty text="Você não tem permissão para vender e receber no caixa. Peça ao responsável pelo salão." />
	{:else if failed}
		<Empty text="Não foi possível carregar os produtos. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !products}
		<div class="skeleton" style="height:320px"></div>
	{:else if done}
		<div class="card pdv-done">
			<span class="pdv-ok"><Icon name="check" /></span>
			<h2>Venda nº {done.number} registrada</h2>
			<div class="total">{brl(done.total_cents)}</div>
			{#if done.change_cents}<p style="font-size:20px">Troco <b>{brl(done.change_cents)}</b></p>{/if}
			<p class="sec">{done.client_name ? `${done.client_name} · ` : ''}{units} {units === 1 ? 'item' : 'itens'} · baixa feita no estoque{receipt && client?.phone ? ' · recibo enviado' : ''}</p>
			<div class="row-flex" style="justify-content:center">
				<button class="btn pri lg" onclick={next}><Icon name="plus" />Nova venda</button>
				<a class="btn lg" href="/comandas?id={done.id}">Ver na lista de comandas</a>
			</div>
		</div>
	{:else if !products.length}
		<Empty text="Nenhum produto de venda cadastrado. Marque os produtos como “venda” em Serviços e produtos."><a class="btn" href="/catalogo?aba=produtos"><Icon name="tag2" />Cadastrar produtos</a></Empty>
	{:else}
		<div class="pdv">
			<section>
				<div style="position:relative">
					<!-- svelte-ignore a11y_autofocus -->
					<input bind:this={scanEl} class="inp pdv-scan" type="search" placeholder="Ler o código de barras ou buscar produto" bind:value={find} onkeydown={onScan} autofocus autocomplete="off" aria-label="Código de barras ou nome do produto" />
					{#if matches.length}
						<div class="list card pdv-pop">
							{#each matches as m (m.product_id)}
								<button type="button" class="li" style="width:100%;text-align:left" onclick={() => add(m)}>
									<div class="grow">{m.name}<small>{m.brand_name ?? ''}{m.brand_name ? ' · ' : ''}estoque {measureQty(m.qty_milli, m.measure)}</small></div>
									<span class="v money">{brl(m.sale_price_cents)}</span>
								</button>
							{/each}
						</div>
					{/if}
				</div>
				{#if !cart.length}
					<Empty text="Leia o código de barras ou busque o produto para começar." />
				{:else}
					<div class="list card">
						{#each cart as l, i (l.p.product_id)}
							<div class="li" style="flex-wrap:wrap">
								<div class="grow" style="min-width:160px">{l.p.name}<small>{brl(l.p.sale_price_cents)} cada{l.p.qty_milli < l.n * 1000 ? ` · estoque ${measureQty(l.p.qty_milli, l.p.measure)}` : ''}</small></div>
								<div class="pdv-qty">
									<button class="btn icon sm" aria-label="Menos um {l.p.name}" onclick={() => (l.n > 1 ? (l.n -= 1) : cart.splice(i, 1))}>−</button>
									<b aria-live="polite">{l.n}</b>
									<button class="btn icon sm" aria-label="Mais um {l.p.name}" onclick={() => (l.n += 1)}><Icon name="plus" /></button>
								</div>
								<label class="pdv-disc" for="pd-d{i}"><span class="cap">Desconto</span><Money id="pd-d{i}" bind:value={l.discount} /></label>
								<span class="v money" style="min-width:90px;font-weight:600">{brl(lineTotal(l))}</span>
							</div>
						{/each}
					</div>
					<p class="help">Venda de balcão fatura na hora: a baixa sai do estoque (lote que vence antes) e o valor entra no caixa aberto.</p>
				{/if}
			</section>
			<aside class="card pdv-pay">
				<div class="sec">{units} {units === 1 ? 'item' : 'itens'}</div>
				<div class="total">{brl(total)}</div>
				<div class="lh" style="margin:12px 0 6px">Cliente <span class="sec">(opcional)</span></div>
				{#if client}
					<div class="row-flex"><span class="grow">{client.full_name}{client.phone ? ` · ${phoneBR(client.phone)}` : ''}</span><button class="btn sm ghost" onclick={() => (client = null)}>Trocar</button></div>
				{:else}
					<div style="position:relative">
						<input class="inp" style="width:100%" type="search" placeholder="Nome ou telefone" bind:value={cq} aria-label="Buscar cliente" autocomplete="off" />
						{#if found.length}
							<div class="list card pdv-pop">
								{#each found as c (c.id)}<button type="button" class="li" style="width:100%;text-align:left" onclick={() => { client = c; cq = ''; }}><div class="grow">{c.full_name}<small>{phoneBR(c.phone)}</small></div></button>{/each}
							</div>
						{/if}
					</div>
				{/if}
				{#if pros.length}
					<div class="lh" style="margin:12px 0 6px">Quem vendeu <span class="sec">(comissão)</span></div>
					<select class="inp" style="width:100%" bind:value={pro} aria-label="Profissional que vendeu"><option value="">Ninguém</option>{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}</select>
				{/if}
				<div class="lh" style="margin:12px 0 6px">Pagamento</div>
				<div class="pdv-methods">
					{#each methods as m (m.id)}<button class="chip" aria-pressed={method?.id === m.id} onclick={() => (method = m)}><Icon name={ICON[m.kind] ?? 'wallet'} />{m.name}</button>{/each}
				</div>
				{#if method?.kind === 'cash'}
					<div class="lh" style="margin:12px 0 6px">Valor recebido</div>
					<Money id="pd-r" bind:value={received} />
					{#if change}<p style="font-size:18px;margin:8px 0 0">Troco <b>{brl(change)}</b></p>{:else if short}<p class="neg" style="margin:8px 0 0">Falta {brl(total - received)}</p>{/if}
				{/if}
				{#if client?.phone}<label class="row-flex" style="margin-top:10px"><input type="checkbox" bind:checked={receipt} />Enviar recibo por WhatsApp</label>{/if}
				{#if err}<div class="banner err" role="alert" style="margin-top:10px">{err}</div>{/if}
				<button class="btn pri lg" style="width:100%;margin-top:14px" disabled={busy || !cart.length || !method || short || total < 0} onclick={sell}>
					{busy ? 'Registrando…' : !cart.length ? 'Adicione produtos' : !method ? 'Escolha o pagamento' : `Receber ${brl(total)}`}
				</button>
			</aside>
		</div>
	{/if}
</Page>

<style>
	.pdv{display:grid;grid-template-columns:minmax(0,1fr) 340px;gap:16px;align-items:start}
	.pdv section{display:grid;gap:12px}
	.pdv-scan{width:100%;height:48px;font-size:17px}
	.pdv-pop{position:absolute;left:0;right:0;top:calc(100% + 4px);z-index:5;box-shadow:var(--shadow-pop, 0 8px 24px rgba(0,0,0,.12))}
	.pdv-qty{display:flex;align-items:center;gap:8px}
	.pdv-qty b{min-width:24px;text-align:center;font-variant-numeric:tabular-nums}
	.pdv-pay{padding:16px;position:sticky;top:12px}
	.pdv-methods{display:flex;flex-wrap:wrap;gap:6px}
	.total{font-size:40px;font-weight:600;font-variant-numeric:tabular-nums;letter-spacing:-.02em}
	.pdv-done{padding:32px;text-align:center;display:grid;gap:8px;justify-items:center;max-width:520px;margin:24px auto}
	.pdv-done h2{margin:0}
	.pdv-ok{width:56px;height:56px;border-radius:50%;display:grid;place-items:center;background:color-mix(in srgb,var(--st-fat) 18%,transparent);color:var(--st-fat)}
	.pdv-ok :global(svg){width:28px;height:28px}
	.pdv-disc{display:grid;gap:2px;width:110px}
	@media (max-width:820px){.pdv{grid-template-columns:1fr}.pdv-pay{position:static}}
</style>
