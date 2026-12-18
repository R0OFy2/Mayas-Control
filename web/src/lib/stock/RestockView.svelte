<script lang="ts">
	// Sugestão de compra (ES-07) e consumo fora do padrão (ES-08).
	// A sugestão vira compras em rascunho, uma por fornecedor; o consumo
	// compara o gasto por serviço de cada profissional com o das colegas.
	import { ApiError, get, post, put, qs } from '#lib/api/client.ts';
	import type { ConsumptionView, CreatedPurchase, RestockRow, RestockView } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, isoDate, measureQty, pct } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let { tab = $bindable('compra') }: { tab?: 'compra' | 'consumo' } = $props();
	const keeper = $derived(session.can('stock', 'edit'));

	// ---- sugestão ----
	let r = $state<RestockView | null>(null);
	let failed = $state(false);
	let only = $state<'buy' | 'all'>('buy');
	type Item = RestockRow & { on: boolean; n: number };
	let items = $state<Item[]>([]);
	let created = $state<CreatedPurchase[]>([]);
	async function load() {
		try {
			const v = await get<RestockView>('/stock/restock');
			items = v.rows.map((x) => ({ ...x, on: x.packages_milli > 0, n: Math.max(1, x.packages_milli / 1000) }));
			r = v;
			failed = false;
		} catch {
			failed = true;
		}
	}
	const toBuy = $derived((r?.rows ?? []).filter((x) => x.packages_milli > 0));
	const shown = $derived(only === 'buy' ? toBuy.length : items.length);
	const chosen = $derived(items.filter((x) => x.on && Math.round(x.n) > 0));
	const chosenTotal = $derived(chosen.reduce((s, x) => s + x.cost_cents * Math.round(x.n), 0));
	const suppliers = $derived(new Set(chosen.map((x) => x.supplier_id ?? '')).size);
	const critical = $derived(toBuy.filter((x) => x.status === 'critical').length);
	const ST: Record<'critical' | 'soon' | 'ok', [string, string]> = { critical: ['Comprar já', 'var(--danger)'], soon: ['Acabando', 'var(--st-agu)'], ok: ['Repor', 'var(--accent)'] };
	// Médias com uma casa decimal (70,9 ml, não 70,909 ml).
	const avg = (milli: number, m: string) => measureQty(Math.round(milli / 100) * 100, m);
	const pk = (x: RestockRow, n: number) => `${n} ${n === 1 ? 'embalagem' : 'embalagens'} de ${measureQty(x.content_milli, x.measure)}`;

	let ordering = $state(false);
	async function order() {
		if (!chosen.length) return;
		ordering = true;
		try {
			created = await post<CreatedPurchase[]>('/stock/restock/order', {
				items: chosen.map((x) => ({ product_id: x.product_id, packages_milli: Math.round(x.n) * 1000, supplier_id: x.supplier_id }))
			});
			toasts.show(created.length === 1 && created[0] ? `Compra nº ${created[0].number} criada em rascunho` : `${created.length} compras criadas em rascunho`);
			await load();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			ordering = false;
		}
	}

	// ---- consumo ----
	type Range = '30' | 'month' | 'last';
	let range = $state<Range>('30');
	let c = $state<ConsumptionView | null>(null);
	let cfailed = $state(false);
	function bounds(k: Range): [string, string] {
		const t = new Date();
		if (k === 'month') return [isoDate(new Date(t.getFullYear(), t.getMonth(), 1)), isoDate(t)];
		if (k === 'last') return [isoDate(new Date(t.getFullYear(), t.getMonth() - 1, 1)), isoDate(new Date(t.getFullYear(), t.getMonth(), 0))];
		return [isoDate(new Date(t.getFullYear(), t.getMonth(), t.getDate() - 29)), isoDate(t)];
	}
	async function loadC() {
		const [from, to] = bounds(range);
		try {
			c = await get<ConsumptionView>(`/stock/consumption${qs({ from, to })}`);
			cfailed = false;
		} catch {
			cfailed = true;
		}
	}
	$effect(() => {
		if (tab === 'compra') load();
	});
	$effect(() => {
		void range;
		if (tab === 'consumo' && keeper) {
			c = null;
			loadC();
		}
	});

	// ---- regras ----
	let open = $state(false);
	let f = $state({ lookback_days: 60, lead_days: 7, cover_days: 30, tolerance: 30, min_services: 5 });
	let errs = $state<Record<string, string>>({});
	let busy = $state(false);
	function openRules() {
		const s = r?.settings ?? c?.settings;
		if (!s) return;
		f = { lookback_days: s.lookback_days, lead_days: s.lead_days, cover_days: s.cover_days, tolerance: s.tolerance_bp / 100, min_services: s.min_services };
		errs = {};
		open = true;
	}
	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		errs = {};
		try {
			await put('/stock/restock/settings', {
				lookback_days: Number(f.lookback_days), lead_days: Number(f.lead_days), cover_days: Number(f.cover_days),
				tolerance_bp: Math.round(Number(f.tolerance) * 100), min_services: Number(f.min_services)
			});
			toasts.show('Regras da sugestão salvas');
			open = false;
			if (tab === 'compra') load();
			else loadC();
		} catch (x) {
			if (x instanceof ApiError && x.field) errs = { [x.field === 'tolerance_bp' ? 'tolerance' : x.field]: x.message };
			else errs = { form: x instanceof ApiError ? x.message : 'Não foi possível salvar.' };
		} finally {
			busy = false;
		}
	}
</script>

{#if keeper}
	<div class="fin-bar">
		<Seg label="Análise" bind:value={tab} options={[['compra', 'Compra sugerida'], ['consumo', 'Consumo por profissional']]} />
		<span class="sp"></span>
		<button class="btn" onclick={openRules} disabled={!r && !c}><Icon name="sliders" />Regras</button>
	</div>
{/if}

{#if tab === 'compra'}
	{#if failed}
		<Empty text="Não foi possível carregar a sugestão de compra. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !r}
		<div class="skeleton" style="height:320px"></div>
	{:else if !r.rows.length}
		<Empty text="Ainda não há consumo nem estoque mínimo cadastrado. A sugestão aparece quando os produtos começarem a sair ou quando você definir o mínimo de cada um.">
			<a class="btn" href="/catalogo?aba=produtos"><Icon name="tag2" />Definir estoque mínimo</a>
		</Empty>
	{:else}
		<div class="kpis" style="grid-template-columns:repeat(auto-fit,minmax(150px,1fr))">
			<div class="kpi" class:alert={critical > 0}><span class="cap">Comprar já</span><span class="v">{critical}</span><small>Zerados ou abaixo do mínimo</small></div>
			<div class="kpi"><span class="cap">Produtos a repor</span><span class="v">{toBuy.length}</span><small>Para {r.settings.cover_days} dias de consumo</small></div>
			<div class="kpi"><span class="cap">Total estimado</span><span class="v">{brl(r.total_cents)}</span><small>Pelo último custo</small></div>
		</div>

		{#if created.length}
			<div class="banner ok" role="status">
				<Icon name="check" />
				<span class="grow">Criad{created.length === 1 ? 'a' : 'as'} em rascunho: {created.map((p) => `nº ${p.number} (${p.supplier_name ?? 'sem fornecedor'}, ${brl(p.total_cents)})`).join(' · ')}. Confira e receba em Compras quando chegar.</span>
				<a class="btn" href="/estoque?visao=compras">Ver compras</a>
			</div>
		{/if}

		<div class="fin-bar">
			<Seg label="Mostrar" bind:value={only} options={[['buy', `Para comprar (${toBuy.length})`], ['all', `Todos (${r.rows.length})`]]} />
			<span class="sp"></span>
			{#if r.can_order}
				<button class="btn pri" onclick={order} disabled={!chosen.length || ordering}>
					<Icon name="truck" />{chosen.length ? `Criar ${suppliers === 1 ? 'pedido' : `${suppliers} pedidos`} de compra · ${brl(chosenTotal)}` : 'Escolha os produtos'}
				</button>
			{/if}
		</div>

		{#if !shown}
			<Empty text="Nada para comprar agora: o estoque cobre o consumo dos próximos {r.settings.lead_days + r.settings.cover_days} dias." />
		{:else}
			<div class="rs-wrap"><table class="tbl rs-tbl">
				<thead>
					<tr>
						{#if r.can_order}<th style="width:32px"><span class="sr">Incluir</span></th>{/if}
						<th>Produto</th>
						<th class="num">Saldo</th>
						<th class="num opt">Consumo/dia</th>
						<th class="opt">Acaba em</th>
						<th class="num" style="width:120px">Comprar</th>
						<th class="opt">Fornecedor</th>
						<th class="num opt">Total</th>
					</tr>
				</thead>
				<tbody>
					{#each items as x (x.product_id)}
						{#if only === 'all' || x.packages_milli > 0}
						<tr class:dim={r.can_order && !x.on}>
							{#if r.can_order}<td><input type="checkbox" bind:checked={x.on} aria-label="Incluir {x.name}" /></td>{/if}
							<td>
								<b>{x.name}</b>
								<div class="rs-why"><span class="tag"><i style="background:{ST[x.status][1]}"></i>{ST[x.status][0]}</span><span class="sec">{x.reason}</span></div>
							</td>
							<td class="num" class:neg={x.balance_milli < 0}>{measureQty(x.balance_milli, x.measure)}{#if x.incoming_milli}<div class="sec rs-sm">+{measureQty(x.incoming_milli, x.measure)} pedido</div>{/if}</td>
							<td class="num opt">{x.daily_milli ? avg(x.daily_milli, x.measure) : '—'}</td>
							<td class="opt">{x.runs_out_on ? `${dateBR(x.runs_out_on)}` : '—'}{#if x.days_left !== null}<div class="sec rs-sm">{x.days_left} {x.days_left === 1 ? 'dia' : 'dias'}</div>{/if}</td>
							<td class="num">
								{#if r.can_order}
									<input class="inp rs-n" type="number" min="1" max="1000" step="1" bind:value={x.n} aria-label="Embalagens de {x.name}" disabled={!x.on} />
									<div class="sec rs-sm">sugerido {x.packages_milli / 1000}</div>
								{:else}
									{x.packages_milli ? pk(x, x.packages_milli / 1000) : '—'}
								{/if}
							</td>
							<td class="opt">{x.supplier_name ?? '—'}</td>
							<td class="num money opt">{brl(r.can_order ? (x.on ? x.cost_cents * Math.round(x.n) : 0) : x.total_cents)}</td>
						</tr>
						{/if}
					{/each}
				</tbody>
			</table></div>
		{/if}
		<p class="help" style="margin-top:12px">
			A sugestão usa o consumo médio dos últimos {r.settings.lookback_days} dias (vendas, serviços e pedidos das profissionais), o prazo de entrega de {r.settings.lead_days} dias e compra para {r.settings.cover_days} dias,
			nunca deixando abaixo do dobro do mínimo. Compras em rascunho contam como já pedido. Cada fornecedor (o da última compra do produto) vira um pedido separado.
		</p>
	{/if}
{:else if !keeper}
	<Empty text="Só quem cuida do estoque vê o consumo por profissional." />
{:else if cfailed}
	<Empty text="Não foi possível carregar o consumo. Verifique a conexão."><button class="btn" onclick={loadC}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else}
	<div class="fin-bar">
		<Seg label="Período" bind:value={range} options={[['30', 'Últimos 30 dias'], ['month', 'Este mês'], ['last', 'Mês passado']]} />
	</div>
	{#if !c}
		<div class="skeleton" style="height:300px"></div>
	{:else if !c.rows.length}
		<Empty text="Nenhum consumo registrado por profissional no período. O consumo vem das receitas dos serviços faturados e dos pedidos de produto." />
	{:else}
		<div class="kpis" style="grid-template-columns:repeat(auto-fit,minmax(150px,1fr))">
			<div class="kpi" class:alert={c.flagged > 0}><span class="cap">Fora do padrão</span><span class="v">{c.flagged}</span><small>Acima de {pct(c.settings.tolerance_bp)} das colegas</small></div>
			<div class="kpi"><span class="cap">Custo a mais</span><span class="v">{brl(c.excess_cost_cents)}</span><small>Comparado ao ritmo das colegas</small></div>
			<div class="kpi"><span class="cap">Período</span><span class="v rs-p">{dateBR(c.period.from)} a {dateBR(c.period.to)}</span><small>Mínimo de {c.settings.min_services} serviços</small></div>
		</div>
		<table class="tbl">
			<thead>
				<tr>
					<th>Profissional</th>
					<th>Produto</th>
					<th class="num opt">Serviços</th>
					<th class="num">Por serviço</th>
					<th class="num opt">Colegas</th>
					<th>Situação</th>
					<th class="num opt">A mais</th>
				</tr>
			</thead>
			<tbody>
				{#each c.rows as u (`${u.professional_id}-${u.product_id}`)}
					<tr>
						<td>{u.professional_name}</td>
						<td>{u.product_name}<div class="sec rs-sm">{measureQty(u.qty_milli, u.measure)} no período</div></td>
						<td class="num opt">{u.services}</td>
						<td class="num">{u.rate_milli === null ? '—' : avg(u.rate_milli, u.measure)}</td>
						<td class="num opt">{u.team_rate_milli === null ? '—' : avg(u.team_rate_milli, u.measure)}</td>
						<td>
							{#if u.flagged}<span class="tag"><i style="background:var(--danger)"></i>{pct(u.over_bp ?? 0)} acima</span>
							{:else if u.over_bp === null}<span class="tag"><i style="background:var(--text2)"></i>{u.services < c.settings.min_services ? 'Poucos serviços' : 'Sem comparação'}</span>
							{:else}<span class="tag"><i style="background:var(--st-fat)"></i>No padrão</span>{/if}
						</td>
						<td class="num opt money">{u.flagged ? `${measureQty(u.excess_milli, u.measure)} · ${brl(u.excess_cost_cents)}` : '—'}</td>
					</tr>
				{/each}
			</tbody>
		</table>
		<p class="help" style="margin-top:12px">
			Compara o gasto por serviço de cada profissional (receitas dos serviços faturados e pedidos de produto entregues) com o das colegas que usam o mesmo produto, sem contar ela mesma.
			Pode ser técnica, cliente com mais cabelo ou desperdício: use como ponto de conversa. Quem cuida do estoque recebe um aviso por mês quando alguém sai do padrão.
		</p>
	{/if}
{/if}

<Inspector bind:open title="Regras da sugestão" subtitle="Valem para a compra sugerida e o consumo">
	<form id="rs-f" class="stack" onsubmit={save}>
		<div class="grid2">
			<Field label="Dias de histórico" id="rs-l" error={errs.lookback_days} help="Base do consumo médio."><input id="rs-l" class="inp" type="number" min="14" max="365" bind:value={f.lookback_days} /></Field>
			<Field label="Prazo de entrega (dias)" id="rs-d" error={errs.lead_days}><input id="rs-d" class="inp" type="number" min="0" max="90" bind:value={f.lead_days} /></Field>
			<Field label="Comprar para quantos dias" id="rs-c" error={errs.cover_days}><input id="rs-c" class="inp" type="number" min="7" max="180" bind:value={f.cover_days} /></Field>
		</div>
		<div class="grid2">
			<Field label="Tolerância de consumo (%)" id="rs-t" error={errs.tolerance} help="Acima disso das colegas vira alerta."><input id="rs-t" class="inp" type="number" min="10" max="200" bind:value={f.tolerance} /></Field>
			<Field label="Serviços mínimos para comparar" id="rs-m" error={errs.min_services}><input id="rs-m" class="inp" type="number" min="1" max="200" bind:value={f.min_services} /></Field>
		</div>
		{#if errs.form}<div class="banner err" role="alert">{errs.form}</div>{/if}
	</form>
	{#snippet footer()}
		<button class="btn" onclick={() => (open = false)}>Cancelar</button>
		<button class="btn pri" type="submit" form="rs-f" disabled={busy}>Salvar regras</button>
	{/snippet}
</Inspector>

<style>
	.rs-why { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin-top: 3px; font-size: 12px; }
	.rs-sm { font-size: 12px; }
	.rs-n { width: 64px; text-align: right; }
	.rs-wrap { overflow-x: auto; }
	@media (max-width: 600px) { .rs-tbl th, .rs-tbl td { padding-left: 8px; padding-right: 8px; } }
	.rs-tbl td { vertical-align: middle; }
	.rs-p { font-size: 16px !important; }
	tr.dim td { opacity: 0.55; }
	tr.dim td:first-child { opacity: 1; }
	.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
</style>
