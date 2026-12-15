<script lang="ts">
	// Promoções e cupons (MK-08): promoção sem código entra sozinha no item da
	// comanda; cupom (com código) vale para a comanda inteira.
	import { ApiError, get, post, put } from '#lib/api/client.ts';
	import type { Product, Promotion, PromotionTarget, Service } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, pct } from '#lib/format.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';

	let { newSignal = 0 }: { newSignal?: number } = $props();
	const canCreate = $derived(session.can('marketing', 'create'));
	const canEdit = $derived(session.can('marketing', 'edit'));
	let list = $state<Promotion[] | null>(null);
	let failed = $state(false);
	let services = $state<Service[]>([]);
	let products = $state<Product[]>([]);
	async function load() {
		try {
			list = await get<Promotion[]>('/promotions');
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		load();
		get<Service[]>('/catalog/services').then((s) => (services = s.filter((x) => x.active))).catch(() => {});
		get<Product[]>('/catalog/products').then((s) => (products = s.filter((x) => x.active && x.sellable))).catch(() => {});
	});
	let lastSignal = 0;
	$effect(() => {
		if (newSignal !== lastSignal) {
			lastSignal = newSignal;
			if (newSignal) open();
		}
	});

	const DAYS = ['Seg', 'Ter', 'Qua', 'Qui', 'Sex', 'Sáb', 'Dom'];
	const daysLabel = (w: number) => (w === 127 ? 'Todos os dias' : DAYS.filter((_, i) => w & (1 << i)).join(', '));
	const discountLabel = (p: Promotion) => (p.discount_kind === 'percent' ? pct(p.discount_bp) : brl(p.discount_cents));
	const period = (p: Promotion) =>
		p.starts_on && p.ends_on ? `${dateBR(p.starts_on)} a ${dateBR(p.ends_on)}` : p.starts_on ? `desde ${dateBR(p.starts_on)}` : p.ends_on ? `até ${dateBR(p.ends_on)}` : 'Sem prazo';

	let insp = $state(false);
	let busy = $state(false);
	let err = $state('');
	type Draft = {
		id: string; version: number; type: 'auto' | 'coupon'; name: string; code: string; kind: 'percent' | 'fixed'; pctText: string; cents: number;
		starts: string; ends: string; weekdays: number; all: boolean; full: boolean; maxUses: string; perClient: string; min: number; active: boolean;
		targets: PromotionTarget[];
	};
	let f = $state<Draft>(blank());
	let pick = $state('');
	function blank(): Draft {
		return { id: '', version: 0, type: 'auto', name: '', code: '', kind: 'percent', pctText: '10', cents: 0, starts: '', ends: '', weekdays: 127,
			all: false, full: false, maxUses: '', perClient: '', min: 0, active: true, targets: [] };
	}
	function open(p?: Promotion) {
		f = p
			? { id: p.id, version: p.version, type: p.code ? 'coupon' : 'auto', name: p.name, code: p.code ?? '', kind: p.discount_kind,
				pctText: String(p.discount_bp / 100).replace('.', ','), cents: p.discount_cents, starts: p.starts_on ?? '', ends: p.ends_on ?? '',
				weekdays: p.weekdays, all: p.applies_all, full: p.commission_full_price, maxUses: p.max_uses ? String(p.max_uses) : '',
				perClient: p.max_per_client ? String(p.max_per_client) : '', min: p.min_order_cents, active: p.active, targets: [...p.targets] }
			: blank();
		err = '';
		pick = '';
		insp = true;
	}
	const options = $derived([
		...services.map((s) => ({ key: `s:${s.id}`, name: s.name, t: { service_id: s.id, product_id: null, name: s.name } })),
		...products.map((p) => ({ key: `p:${p.id}`, name: `${p.name} (produto)`, t: { service_id: null, product_id: p.id, name: p.name } }))
	].filter((o) => !f.targets.some((t) => (t.service_id ?? t.product_id) === (o.t.service_id ?? o.t.product_id))));
	function addTarget() {
		const o = options.find((x) => x.key === pick);
		if (o) f.targets = [...f.targets, o.t];
		pick = '';
	}
	async function save() {
		const bp = Math.round(Number(f.pctText.replace(',', '.')) * 100);
		busy = true;
		err = '';
		try {
			const body = {
				name: f.name, code: f.type === 'coupon' ? f.code : null, discount_kind: f.kind, discount_bp: f.kind === 'percent' ? bp : 0,
				discount_cents: f.kind === 'fixed' ? f.cents : 0, starts_on: f.starts || null, ends_on: f.ends || null, weekdays: f.weekdays,
				applies_all: f.all, commission_full_price: f.full, max_uses: f.type === 'coupon' && f.maxUses ? Number(f.maxUses) : null,
				max_per_client: f.type === 'coupon' && f.perClient ? Number(f.perClient) : null, min_order_cents: f.type === 'coupon' ? f.min : 0,
				active: f.active, targets: f.all ? [] : f.targets.map((t) => ({ service_id: t.service_id, product_id: t.product_id }))
			};
			const r = f.id ? await put<Promotion>(`/promotions/${f.id}`, { ...body, version: f.version }) : await post<Promotion>('/promotions', body);
			toasts.show(`${r.name} salva`);
			insp = false;
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		} finally {
			busy = false;
		}
	}
</script>

{#if failed}
	<Empty text="Não foi possível carregar as promoções."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !list}
	<div class="skeleton" style="height:240px"></div>
{:else if !list.length}
	<Empty text="Nenhuma promoção. Crie uma promoção (entra sozinha na comanda, por período e dia da semana) ou um cupom com código.">
		{#if canCreate}<button class="btn pri" onclick={() => open()}><Icon name="plus" />Nova promoção</button>{/if}
	</Empty>
{:else}
	<table class="tbl">
		<thead><tr><th>Promoção</th><th>Desconto</th><th class="opt">Quando</th><th class="opt">Vale para</th><th class="num">Usos</th><th class="num opt">Desconto dado</th></tr></thead>
		<tbody>
			{#each list as p (p.id)}
				<tr onclick={() => canEdit && open(p)} class:off={!p.active}>
					<td>{p.name}<div class="sec" style="font-size:12px">{p.code ? `Cupom ${p.code}` : 'Automática na comanda'}{p.active ? '' : ' · inativa'}</div></td>
					<td>{discountLabel(p)}{#if p.commission_full_price}<div class="sec" style="font-size:12px">Comissão cheia</div>{/if}</td>
					<td class="opt">{period(p)}<div class="sec" style="font-size:12px">{daysLabel(p.weekdays)}</div></td>
					<td class="opt">{p.applies_all ? 'Tudo' : p.targets.map((t) => t.name).join(', ')}</td>
					<td class="num">{p.uses}{p.max_uses ? ` / ${p.max_uses}` : ''}</td>
					<td class="num money opt">{brl(p.discount_given_cents)}</td>
				</tr>
			{/each}
		</tbody>
	</table>
	<p class="help" style="margin-top:12px">A promoção automática entra no item ao lançar na comanda, se valer naquele dia. O cupom é digitado no resumo da comanda.</p>
{/if}

<Inspector open={insp} title={f.id ? 'Editar promoção' : 'Nova promoção'} onclose={() => (insp = false)}>
	{#if insp}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); save(); }}>
			<Seg label="Tipo" bind:value={f.type} options={[['auto', 'Promoção automática'], ['coupon', 'Cupom com código']]} />
			<Field label="Nome" id="pr-n"><input id="pr-n" class="inp" bind:value={f.name} maxlength="80" placeholder={f.type === 'coupon' ? 'Ex.: Boas-vindas' : 'Ex.: Terça da escova'} /></Field>
			{#if f.type === 'coupon'}
				<Field label="Código" id="pr-c" help="3 a 20 letras ou números. O cliente fala o código no caixa."><input id="pr-c" class="inp" style="text-transform:uppercase" bind:value={f.code} maxlength="20" /></Field>
			{/if}
			<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
				<Field label="Desconto" id="pr-k"><select id="pr-k" class="inp" bind:value={f.kind}><option value="percent">Percentual</option><option value="fixed">Valor fixo</option></select></Field>
				{#if f.kind === 'percent'}
					<Field label="Percentual (%)" id="pr-p"><input id="pr-p" class="inp" inputmode="decimal" bind:value={f.pctText} /></Field>
				{:else}
					<Field label="Valor" id="pr-v"><Money id="pr-v" bind:value={f.cents} /></Field>
				{/if}
			</div>
			<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
				<Field label="De" id="pr-s" help="Opcional"><input id="pr-s" type="date" class="inp" bind:value={f.starts} /></Field>
				<Field label="Até" id="pr-e" help="Opcional"><input id="pr-e" type="date" class="inp" bind:value={f.ends} /></Field>
			</div>
			<div class="field">
				<span class="lbl" style="font-size:13px;font-weight:500">Dias da semana</span>
				<div class="row-flex" style="flex-wrap:wrap;gap:6px">
					{#each DAYS as d, i (d)}
						<button type="button" class="btn" class:pri={(f.weekdays & (1 << i)) !== 0} aria-pressed={(f.weekdays & (1 << i)) !== 0} onclick={() => (f.weekdays ^= 1 << i)}>{d}</button>
					{/each}
				</div>
			</div>
			<label class="sw-row"><span>Vale para todos os serviços e produtos</span><input type="checkbox" class="sw" bind:checked={f.all} /></label>
			{#if !f.all}
				{#each f.targets as t, ix (t.service_id ?? t.product_id)}
					<div class="row-flex"><span class="grow">{t.name}{t.product_id ? ' (produto)' : ''}</span><button type="button" class="btn icon ghost" aria-label="Remover {t.name}" onclick={() => (f.targets = f.targets.filter((_, i) => i !== ix))}><Icon name="x" /></button></div>
				{/each}
				<div class="row-flex">
					<select class="inp grow" bind:value={pick} aria-label="Adicionar serviço ou produto">
						<option value="">Adicionar serviço ou produto…</option>
						{#each options as o (o.key)}<option value={o.key}>{o.name}</option>{/each}
					</select>
					<button type="button" class="btn" disabled={!pick} onclick={addTarget}><Icon name="plus" />Adicionar</button>
				</div>
			{/if}
			{#if f.type === 'coupon'}
				<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
					<Field label="Usos no total" id="pr-u" help="Vazio = sem limite"><input id="pr-u" class="inp" type="number" min="1" bind:value={f.maxUses} /></Field>
					<Field label="Usos por cliente" id="pr-pc" help="Vazio = sem limite"><input id="pr-pc" class="inp" type="number" min="1" bind:value={f.perClient} /></Field>
				</div>
				<Field label="Pedido mínimo" id="pr-m" help="Soma dos itens alcançados"><Money id="pr-m" bind:value={f.min} /></Field>
			{/if}
			<label class="sw-row"><span>Comissão sobre o preço cheio<small class="help" style="display:block">Desligado, o desconto reduz a base da comissão, como os outros descontos</small></span><input type="checkbox" class="sw" bind:checked={f.full} /></label>
			{#if f.id}<label class="sw-row"><span>Ativa</span><input type="checkbox" class="sw" bind:checked={f.active} /></label>{/if}
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !f.name.trim()}>Salvar</button></div>
		</form>
	{/if}
</Inspector>
