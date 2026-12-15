<script lang="ts">
	// Adicionar serviço, produto ou pacote à comanda: busca, profissional e
	// auxiliar. Com cliente que tem pacote, mostra as sessões para usar (CM-02).
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type { MembershipView, OrderDetail, PackageAvailable, PackageTemplate, Product, Professional, Service } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, duration } from '#lib/format.ts';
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

	let tab = $state<'service' | 'product' | 'package'>('service');
	const canPkg = $derived(session.can('packages', 'create'));
	let templates = $state<PackageTemplate[] | null>(null);
	let avail = $state<PackageAvailable[]>([]);
	$effect(() => {
		const c = order.client_id;
		void order.version;
		avail = [];
		if (c) get<PackageAvailable[]>(`/packages/available${qs({ client_id: c })}`).then((a) => (avail = a)).catch(() => {});
	});
	// Assinaturas da cliente (PC-04): o uso já conta as linhas desta comanda.
	let mems = $state<MembershipView[]>([]);
	$effect(() => {
		const c = order.client_id;
		void order.version;
		mems = [];
		if (c) get<MembershipView[]>(`/clients/${c}/memberships`).then((m) => (mems = m.filter((x) => x.status !== 'cancelled'))).catch(() => {});
	});
	async function useMem(m: MembershipView, serviceId: string, name: string) {
		busy = true;
		try {
			const d = await post<OrderDetail>(`/orders/${order.id}/items`, {
				kind: 'service', service_id: serviceId, membership_id: m.id, professional_id: pro || null, assistant_id: assistant || null
			});
			toasts.show(`${name} da assinatura ${m.name} lançado sem cobrança`);
			onadded(d);
		} catch (e) {
			toasts.error(e instanceof ApiError ? e.message : e);
		} finally {
			busy = false;
		}
	}
	$effect(() => {
		if (tab === 'package' && !templates) get<PackageTemplate[]>('/packages/templates').then((t) => (templates = t)).catch(() => (templates = []));
	});
	// Sessões já lançadas nesta comanda e ainda não faturadas.
	const pending = (pi: string) => order.items.filter((i) => i.package_item_id === pi).reduce((s, i) => s + i.qty_milli / 1000, 0);
	const canExpired = $derived(session.can('packages', 'special'));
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
		if (tab === 'package') return [];
		return products.filter((p) => p.active && p.sellable && (!t || norm(p.name).includes(t) || p.barcode === q.trim()));
	});

	async function usePkg(a: PackageAvailable) {
		busy = true;
		try {
			const d = await post<OrderDetail>(`/orders/${order.id}/items`, {
				kind: 'service', service_id: a.service_id, package_item_id: a.package_item_id, professional_id: pro || null, assistant_id: assistant || null
			});
			toasts.show(`Sessão de ${a.service_name} do pacote ${a.package_name} lançada`);
			onadded(d);
		} catch (e) {
			toasts.error(e instanceof ApiError ? e.message : e);
		} finally {
			busy = false;
		}
	}
	async function sellPkg(t: PackageTemplate) {
		busy = true;
		try {
			const d = await post<OrderDetail>(`/orders/${order.id}/items`, { kind: 'package', package_template_id: t.id, professional_id: pro || null });
			toasts.show(`${t.name} adicionado à comanda nº ${order.number}`);
			onadded(d);
		} catch (e) {
			toasts.error(e instanceof ApiError ? e.message : e);
		} finally {
			busy = false;
		}
	}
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
	<Seg label="Tipo" bind:value={tab} options={canPkg ? [['service', 'Serviços'], ['product', 'Produtos'], ['package', 'Pacotes']] : [['service', 'Serviços'], ['product', 'Produtos']]} />
	{#if tab !== 'package'}<input class="inp" placeholder={tab === 'service' ? 'Buscar serviço' : 'Buscar produto ou ler código de barras'} bind:value={q} onkeydown={onkey} aria-label="Buscar" />{/if}
	<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
		<div class="field">
			<label for="ai-p">{tab === 'service' ? 'Profissional' : 'Quem vendeu'}</label>
			<select id="ai-p" class="inp" bind:value={pro} disabled={!!own}>
				{#if tab !== 'service'}<option value="">Ninguém (balcão)</option>{/if}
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
	{#if tab === 'service' && mems.some((m) => m.usage.length)}
		<div class="lh" style="margin:0">Assinatura de {order.client_name ?? 'cliente'}</div>
		<div class="list card">
			{#each mems as m (m.id)}
				{#each m.usage as u (u.service_id)}
					{@const left = u.included - u.used}
					<div class="li">
						<div class="grow">
							{u.service_name}
							<small>{m.name} · {m.status === 'past_due' ? 'mensalidade em atraso: uso suspenso' : m.status === 'pending' ? 'aguardando o 1º pagamento' : left > 0 ? `${left} de ${u.included} restantes no mês` : 'todas usadas no mês'}</small>
						</div>
						<button class="btn" disabled={busy || !pro || left <= 0 || m.status !== 'active'} onclick={() => useMem(m, u.service_id, u.service_name)}>Usar assinatura</button>
					</div>
				{/each}
			{/each}
		</div>
	{/if}
	{#if tab === 'service' && avail.length}
		<div class="lh" style="margin:0">Sessões de pacote de {order.client_name ?? 'cliente'}</div>
		<div class="list card">
			{#each avail as a (a.package_item_id)}
				{@const left = a.remaining - pending(a.package_item_id)}
				<div class="li">
					<div class="grow">
						{a.service_name}
						<small>{a.package_name} · {left > 0 ? `${left} de ${a.sessions} restantes` : 'todas lançadas nesta comanda'} · {a.expired ? 'venceu' : 'vence'} {dateBR(a.expires_on)}</small>
					</div>
					<button class="btn" disabled={busy || !pro || left <= 0 || (a.expired && !canExpired)} onclick={() => usePkg(a)}
						title={a.expired && !canExpired ? 'Pacote vencido: peça a quem pode estender a validade' : ''}>Usar sessão</button>
				</div>
			{/each}
		</div>
	{/if}
	{#if tab === 'package'}
		<div class="list card">
			{#if !templates}
				<div class="li"><div class="grow sec">Carregando…</div></div>
			{:else}
				{#each templates.filter((t) => t.active) as t (t.id)}
					<div class="li">
						<div class="grow">
							{t.name}
							<small>{t.items.map((i) => `${i.sessions}× ${i.service_name}`).join(' · ')} · {t.validity_days} dias</small>
						</div>
						<span class="v money">{brl(t.price_cents)}</span>
						<button class="btn icon" disabled={busy} onclick={() => sellPkg(t)} aria-label="Adicionar {t.name}"><Icon name="plus" /></button>
					</div>
				{:else}
					<div class="li"><div class="grow sec">Nenhum pacote cadastrado. Monte os modelos em Pacotes.</div></div>
				{/each}
			{/if}
		</div>
		{#if !order.client_id}<p class="help">Para faturar um pacote, escolha o cliente da comanda: o saldo fica com ele.</p>{/if}
	{:else}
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
	{/if}
</div>
