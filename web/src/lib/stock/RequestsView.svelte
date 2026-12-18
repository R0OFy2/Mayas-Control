<script lang="ts">
	// Pedidos de produto (ES-03): a profissional pede o que vai usar, o
	// estoque separa e entrega; a entrega dá baixa como consumo dela.
	import { page } from '$app/state';
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type { Professional, ProductRequest, StockPosition } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { dateTimeBR, measureQty, parseQty } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let { q }: { q: string } = $props();
	type St = 'active' | 'done' | 'cancelled' | '';
	let st = $state<St>('active');
	let list = $state<ProductRequest[] | null>(null);
	let failed = $state(false);
	const keeper = $derived(session.can('stock', 'edit'));
	const myPro = $derived(session.me?.professional_id ?? null);
	const canAsk = $derived(keeper || !!myPro);
	const focus = page.url.searchParams.get('id');

	async function load() {
		try {
			list = await get<ProductRequest[]>(`/stock/requests${qs({ status: st === 'active' || !st ? null : st })}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void st;
		load();
	});
	const shown = $derived.by(() => {
		const t = q.trim().toLowerCase();
		return (list ?? [])
			.filter((r) => (st === 'active' ? r.status === 'open' || r.status === 'picked' : true))
			.filter((r) => !t || r.product_name.toLowerCase().includes(t) || r.professional_name.toLowerCase().includes(t) || String(r.number) === t);
	});
	const STL: Record<string, string> = { open: 'Aberto', picked: 'Separado', done: 'Entregue', cancelled: 'Cancelado' };
	const STC: Record<string, string> = { open: 'var(--st-agu)', picked: 'var(--accent)', done: 'var(--st-fat)', cancelled: 'var(--st-canc)' };

	let busy = $state('');
	async function go(r: ProductRequest, status: 'picked' | 'done' | 'open' | 'cancelled') {
		let reason: string | null = null;
		if (status === 'cancelled') {
			const own = r.requested_by === session.me?.user.id && r.status === 'open';
			if (own && !keeper) {
				if (!(await dialog.confirm(`Cancelar o pedido nº ${r.number}?`, `${r.product_name}, ${measureQty(r.qty_milli, r.measure)}.`, 'Cancelar pedido'))) return;
			} else {
				reason = await dialog.reason(`Cancelar o pedido nº ${r.number}?`, `${r.professional_name} recebe um aviso com o motivo.`, 'Cancelar pedido');
				if (reason === null) return;
			}
		}
		busy = r.id;
		try {
			const n = await post<ProductRequest>(`/stock/requests/${r.id}/status`, { status, reason });
			toasts.show(status === 'picked' ? `Pedido nº ${n.number} separado: ${n.professional_name} foi avisada` : status === 'done' ? `Pedido nº ${n.number} entregue: baixa de ${measureQty(n.qty_milli, n.measure)}` : status === 'open' ? 'Pedido reaberto' : 'Pedido cancelado');
			await load();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = '';
		}
	}

	// ---- novo pedido ----
	let open = $state(false);
	let products = $state<StockPosition[]>([]);
	let pros = $state<Professional[]>([]);
	let f = $state({ product: null as StockPosition | null, pick: '', qty: '', notes: '', pro: '' });
	let err = $state('');
	let saving = $state(false);
	export async function start() {
		f = { product: null, pick: '', qty: '', notes: '', pro: myPro ?? '' };
		err = '';
		open = true;
		products = await get<StockPosition[]>(`/stock/positions${qs({ only: 'use' })}`).catch(() => []);
		if (keeper) pros = await get<Professional[]>('/team/professionals').then((p) => p.filter((x) => x.active)).catch(() => []);
	}
	const matches = $derived.by(() => {
		const t = f.pick.trim().toLowerCase();
		if (!t || f.product) return [];
		return products.filter((p) => p.name.toLowerCase().includes(t) || p.barcode === t || (p.brand_name ?? '').toLowerCase().includes(t)).slice(0, 6);
	});
	async function save() {
		const n = parseQty(f.qty);
		if (!f.product) return (err = 'Escolha o produto.');
		if (!n || n <= 0) return (err = 'Informe a quantidade.');
		if (!f.pro) return (err = 'Escolha a profissional.');
		saving = true;
		err = '';
		try {
			const r = await post<ProductRequest>('/stock/requests', { product_id: f.product.product_id, qty_milli: n, notes: f.notes, professional_id: f.pro || null });
			toasts.show(`Pedido nº ${r.number} enviado ao estoque`);
			open = false;
			st = 'active';
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível enviar o pedido.';
		} finally {
			saving = false;
		}
	}
</script>

{#if failed}
	<Empty text="Não foi possível carregar os pedidos. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else}
	<div class="fin-bar">
		<Seg label="Situação" bind:value={st} options={[['active', 'Em aberto'], ['done', 'Entregues'], ['cancelled', 'Cancelados'], ['', 'Todos']]} />
	</div>
	{#if !list}
		<div class="skeleton" style="height:240px"></div>
	{:else if !shown.length}
		<Empty text={st === 'active' ? (keeper ? 'Nenhum pedido aguardando. Quando uma profissional pedir um produto, ele aparece aqui e você recebe um aviso.' : 'Nenhum pedido em aberto. Peça ao estoque o produto que vai usar.') : 'Nenhum pedido com esse filtro.'}>
			{#if canAsk && st === 'active'}<button class="btn pri" onclick={start}><Icon name="plus" />Pedir produto</button>{/if}
		</Empty>
	{:else}
		<div class="list card">
			{#each shown as r (r.id)}
				<div class="li" style="flex-wrap:wrap" class:hl={r.id === focus}>
					<div class="grow" style="min-width:220px">
						<b>{r.product_name}</b> · {measureQty(r.qty_milli, r.measure)}
						<small>
							Nº {r.number} · {r.professional_name} · {dateTimeBR(r.created_at)}{r.notes ? ` · ${r.notes}` : ''}
							{#if r.status === 'open' || r.status === 'picked'} · em estoque: {measureQty(r.stock_milli, r.measure)}{/if}
							{#if r.status === 'done' && r.done_by_name} · entregue por {r.done_by_name} em {dateTimeBR(r.done_at)}{/if}
							{#if r.status === 'cancelled' && r.cancel_reason} · motivo: {r.cancel_reason}{/if}
						</small>
					</div>
					<span class="tag"><i style="background:{STC[r.status]}"></i>{STL[r.status]}</span>
					<div class="row-flex">
						{#if keeper && r.status === 'open'}<button class="btn sm" disabled={busy === r.id} onclick={() => go(r, 'picked')}><Icon name="check" />Separar</button>{/if}
						{#if keeper && (r.status === 'open' || r.status === 'picked')}<button class="btn sm pri" disabled={busy === r.id} onclick={() => go(r, 'done')}><Icon name="pkg" />Entregar</button>{/if}
						{#if keeper && r.status === 'picked'}<button class="btn sm ghost" disabled={busy === r.id} onclick={() => go(r, 'open')}>Voltar</button>{/if}
						{#if (keeper && (r.status === 'open' || r.status === 'picked')) || (r.status === 'open' && r.requested_by === session.me?.user.id)}
							<button class="btn sm ghost" disabled={busy === r.id} onclick={() => go(r, 'cancelled')} aria-label="Cancelar pedido nº {r.number}"><Icon name="x" /></button>
						{/if}
					</div>
				</div>
			{/each}
		</div>
	{/if}
	<p class="help" style="margin-top:12px">Ao entregar, o produto sai do estoque como consumo da profissional, do lote que vence antes. Quem pediu recebe um aviso quando o pedido é separado ou cancelado.</p>
{/if}

<Inspector {open} title="Pedir produto" subtitle="O estoque recebe um aviso" onclose={() => (open = false)}>
	{#if open}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); save(); }}>
			{#if keeper}
				<Field label="Para quem" id="rq-p">
					<select id="rq-p" class="inp" bind:value={f.pro}>
						<option value="">Escolha a profissional</option>
						{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
					</select>
				</Field>
			{/if}
			<Field label="Produto" id="rq-s" help="Só aparecem produtos de uso interno">
				{#if f.product}
					<div class="row-flex"><span class="grow">{f.product.name}{f.product.brand_name ? ` · ${f.product.brand_name}` : ''}</span><button type="button" class="btn sm ghost" onclick={() => (f.product = null)}>Trocar</button></div>
				{:else}
					<div style="position:relative">
						<input id="rq-s" class="inp" style="width:100%" type="search" placeholder="Nome, marca ou código de barras" bind:value={f.pick} autocomplete="off"
							onkeydown={(e) => { if (e.key === 'Enter' && matches[0]) { e.preventDefault(); f.product = matches[0]; } }} />
						{#if matches.length}
							<div class="list card" style="position:absolute;left:0;right:0;top:calc(100% + 4px);z-index:5">
								{#each matches as m (m.product_id)}
									<button type="button" class="li" style="width:100%;text-align:left" onclick={() => (f.product = m)}>
										<div class="grow">{m.name}<small>{m.brand_name ?? ''} · em estoque {measureQty(m.qty_milli, m.measure)}</small></div>
									</button>
								{/each}
							</div>
						{/if}
					</div>
				{/if}
			</Field>
			<Field label="Quantidade{f.product ? ` (${f.product.measure})` : ''}" id="rq-q" help={f.product && f.product.measure !== 'un' ? `Uma embalagem tem ${measureQty(f.product.content_milli, f.product.measure)}.` : ''}>
				<input id="rq-q" class="inp" inputmode="decimal" bind:value={f.qty} />
			</Field>
			<Field label="Observação" id="rq-n" help="Opcional. Ex.: para a cliente das 15h"><input id="rq-n" class="inp" bind:value={f.notes} maxlength="300" /></Field>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={saving}>Enviar pedido</button></div>
		</form>
	{/if}
</Inspector>
