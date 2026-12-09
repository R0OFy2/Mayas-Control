<script lang="ts">
	// Adicionar serviço ou produto à comanda: busca, profissional e auxiliar.
	import { ApiError, post } from '#lib/api/client.ts';
	import type { OrderDetail, Product, Professional, Service } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, duration } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';

	let {
		order,
		services,
		products,
		pros,
		lastPro,
		onadded
	}: { order: OrderDetail; services: Service[]; products: Product[]; pros: Professional[]; lastPro: string; onadded: (d: OrderDetail) => void } = $props();

	let tab = $state<'service' | 'product'>('service');
	let q = $state('');
	const own = $derived(!session.can('sales', 'view_all') ? (session.me?.professional_id ?? '') : '');
	// svelte-ignore state_referenced_locally
	let pro = $state(own || lastPro || pros[0]?.id || '');
	let assistant = $state('');
	let busy = $state(false);

	const norm = (s: string) => s.normalize('NFD').replace(/\p{Diacritic}/gu, '').toLowerCase();
	const list = $derived.by(() => {
		const t = norm(q.trim());
		if (tab === 'service') return services.filter((s) => s.active && (!t || norm(s.name).includes(t)));
		return products.filter((p) => p.active && p.sellable && (!t || norm(p.name).includes(t) || p.barcode === q.trim()));
	});

	async function add(id: string) {
		busy = true;
		try {
			const body =
				tab === 'service'
					? { kind: 'service', service_id: id, professional_id: pro || null, assistant_id: assistant || null }
					: { kind: 'product', product_id: id, professional_id: pro || null };
			const d = await post<OrderDetail>(`/orders/${order.id}/items`, body);
			const name = tab === 'service' ? services.find((s) => s.id === id)?.name : products.find((p) => p.id === id)?.name;
			toasts.show(`${name} adicionado à comanda nº ${order.number}`);
			onadded(d);
		} catch (e) {
			toasts.error(e instanceof ApiError ? e.message : e);
		} finally {
			busy = false;
		}
	}
	// Leitor de código de barras: Enter com um único produto encontrado adiciona.
	function onkey(e: KeyboardEvent) {
		if (e.key === 'Enter' && list.length === 1) {
			e.preventDefault();
			add(list[0]!.id);
			q = '';
		}
	}
</script>

<div class="stack">
	<Seg label="Tipo" bind:value={tab} options={[['service', 'Serviços'], ['product', 'Produtos']]} />
	<input class="inp" placeholder={tab === 'service' ? 'Buscar serviço' : 'Buscar produto ou ler código de barras'} bind:value={q} onkeydown={onkey} aria-label="Buscar" />
	<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
		<div class="field">
			<label for="ai-p">{tab === 'service' ? 'Profissional' : 'Quem vendeu'}</label>
			<select id="ai-p" class="inp" bind:value={pro} disabled={!!own}>
				{#if tab === 'product'}<option value="">Ninguém (balcão)</option>{/if}
				{#each pros.filter((p) => p.active) as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
			</select>
		</div>
		{#if tab === 'service'}
			<div class="field">
				<label for="ai-a">Auxiliar</label>
				<select id="ai-a" class="inp" bind:value={assistant}>
					<option value="">Sem auxiliar</option>
					{#each pros.filter((p) => p.active && p.id !== pro) as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
				</select>
			</div>
		{/if}
	</div>
	<div class="list card">
		{#each list.slice(0, 60) as it (it.id)}
			<div class="li">
				<div class="grow">
					{it.name}
					<small>{'duration_min' in it ? duration(it.duration_min) : (it as Product).brand_name || 'Produto'}</small>
				</div>
				<span class="v money">{brl('price_cents' in it ? it.price_cents : (it as Product).sale_price_cents)}</span>
				<button class="btn icon" disabled={busy || (tab === 'service' && !pro)} onclick={() => add(it.id)} aria-label="Adicionar {it.name}"><Icon name="plus" /></button>
			</div>
		{:else}
			<div class="li"><div class="grow sec">Nada encontrado. Cadastre em Serviços e produtos.</div></div>
		{/each}
	</div>
</div>
