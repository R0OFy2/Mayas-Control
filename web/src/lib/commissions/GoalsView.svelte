<script lang="ts">
	// Metas (CO-08): um cartão por profissional com anéis de progresso, um
	// anel por meta (faturamento, serviços, produtos, ticket). Cada anel tem
	// rótulo e número ao lado, então a cor nunca é a única pista.
	import { get, post, put, del } from '#lib/api/client.ts';
	import type { GoalMetric, GoalView, GoalsReport, Professional } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, pct } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let { month, label, pros }: { month: string; label: string; pros: Professional[] } = $props();

	let r = $state<GoalsReport | null>(null);
	let failed = $state(false);
	const canEdit = $derived(session.can('commissions', 'edit'));
	const form = new FormState();

	async function load() {
		try {
			r = await get<GoalsReport>(`/goals?month=${month}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void month;
		r = null;
		load();
	});

	const ORDER: GoalMetric[] = ['revenue', 'services', 'products', 'ticket'];
	const LABEL: Record<GoalMetric, string> = { revenue: 'Faturamento', services: 'Serviços feitos', products: 'Venda de produtos', ticket: 'Ticket médio' };
	const HELP: Record<GoalMetric, string> = {
		revenue: 'Serviços e produtos da profissional nas comandas faturadas, já com descontos.',
		services: 'Quantidade de serviços feitos no mês.',
		products: 'Venda de produtos registrada no nome dela.',
		ticket: 'Faturamento dividido pelo número de comandas atendidas.'
	};
	const cards = $derived.by(() => {
		const m = new Map<string, { id: string; name: string; goals: GoalView[] }>();
		for (const g of r?.goals ?? []) {
			const c = m.get(g.professional_id) ?? { id: g.professional_id, name: g.professional_name, goals: [] };
			c.goals.push(g);
			m.set(g.professional_id, c);
		}
		for (const c of m.values()) c.goals.sort((a, b) => ORDER.indexOf(a.metric) - ORDER.indexOf(b.metric));
		return [...m.values()];
	});
	const isCurrent = $derived(!!r && r.today.slice(0, 7) === month);
	const isPast = $derived(!!r && r.today.slice(0, 7) > month);
	const fmt = (g: { is_money: boolean }, v: number) => (g.is_money ? brl(v) : `${v.toLocaleString('pt-BR')}`);

	// Anéis concêntricos: 12 px de espessura e 2 px de respiro entre eles.
	const SIZE = 132;
	const W = 12;
	const GAP = 2;
	function ring(i: number) {
		const rad = SIZE / 2 - W / 2 - i * (W + GAP);
		return { rad, len: 2 * Math.PI * rad };
	}

	// ---- nova / editar ----
	type Draft = { id: string; pros: string[]; metric: GoalMetric; target: number; bonus: number; notes: string; version: number };
	let d = $state<Draft | null>(null);
	function openNew(pro?: string) {
		d = { id: '', pros: pro ? [pro] : [], metric: 'revenue', target: 0, bonus: 0, notes: '', version: 0 };
	}
	function openEdit(g: GoalView) {
		if (!canEdit || g.bonus_entry_id) return;
		d = { id: g.id, pros: [g.professional_id], metric: g.metric, target: g.target, bonus: g.bonus_cents, notes: g.notes, version: g.version };
	}
	const money = $derived(d ? d.metric !== 'services' : true);
	async function save(e: Event) {
		e.preventDefault();
		if (!d) return;
		const x = d;
		const ok = x.id
			? await form.run(() => put(`/goals/${x.id}`, { target: x.target, bonus_cents: x.bonus, notes: x.notes, version: x.version }), 'Meta salva')
			: await form.run(() => post('/goals', { professional_ids: x.pros, metric: x.metric, month, target: x.target, bonus_cents: x.bonus, notes: x.notes }), x.pros.length > 1 ? `${x.pros.length} metas criadas` : 'Meta criada');
		if (ok) {
			d = null;
			load();
		}
	}
	async function remove() {
		if (!d?.id) return;
		if (!(await dialog.confirm('Excluir esta meta?', 'O progresso não se perde: ele vem das comandas.', 'Excluir'))) return;
		const id = d.id;
		if (await form.run(() => del(`/goals/${id}`).then(() => true), 'Meta excluída')) {
			d = null;
			load();
		}
	}
	async function bonus(g: GoalView) {
		if (!(await dialog.confirm(`Lançar o bônus de ${brl(g.bonus_cents)} para ${g.professional_name}?`, 'Entra como bonificação no próximo fechamento de comissões.', 'Lançar bônus', false))) return;
		try {
			await post(`/goals/${g.id}/bonus`, {});
			toasts.show('Bônus lançado nas comissões');
			load();
		} catch (e) {
			toasts.error(e);
		}
	}
	function prevMonth(m: string) {
		const [y, mm] = m.split('-').map(Number) as [number, number];
		const dt = new Date(Date.UTC(y, mm - 2, 1));
		return `${dt.getUTCFullYear()}-${String(dt.getUTCMonth() + 1).padStart(2, '0')}`;
	}
	async function copyPrev() {
		try {
			const c = await post<{ created: number; skipped: number }>('/goals/copy', { from: prevMonth(month), to: month });
			toasts.show(c.created ? `${c.created} ${c.created === 1 ? 'meta copiada' : 'metas copiadas'} do mês anterior` : 'Todas as metas do mês anterior já estavam aqui');
			load();
		} catch (e) {
			toasts.error(e);
		}
	}
</script>

{#if canEdit && !isPast}
	<div class="fin-bar">
		<span class="help grow">O progresso vem das comandas faturadas no mês. Quem bate a meta recebe um aviso; o bônus entra nas comissões ao virar o mês, ou antes, se você lançar.</span>
		<button class="btn" onclick={copyPrev}><Icon name="copy" />Copiar do mês anterior</button>
		<button class="btn pri" onclick={() => openNew()}><Icon name="plus" />Nova meta</button>
	</div>
{/if}

{#if failed}
	<Empty text="Não foi possível carregar as metas. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="goal-grid"><div class="skeleton" style="height:220px"></div><div class="skeleton" style="height:220px"></div></div>
{:else if !cards.length}
	<Empty text={canEdit ? `Nenhuma meta em ${label}. Defina faturamento, serviços, produtos ou ticket médio para cada profissional, com bônus para quem bater.` : `Nenhuma meta para você em ${label}.`}>
		{#if canEdit && !isPast}<button class="btn pri" onclick={() => openNew()}><Icon name="plus" />Nova meta</button>{/if}
	</Empty>
{:else}
	<div class="goal-grid">
		{#each cards as c (c.id)}
			<section class="card goal-card">
				<header class="row-flex" style="justify-content:space-between">
					<b>{c.name}</b>
					{#if canEdit && !isPast && c.goals.length < 4}<button class="btn sm ghost" onclick={() => openNew(c.id)}><Icon name="plus" />Meta</button>{/if}
				</header>
				<div class="goal-body">
					<svg width={SIZE} height={SIZE} viewBox="0 0 {SIZE} {SIZE}" role="img" aria-label="Progresso das metas de {c.name}: {c.goals.map((g) => `${LABEL[g.metric]} ${pct(Math.min(g.progress_bp, 99999))}`).join(', ')}">
						{#each c.goals as g, i (g.id)}
							{@const k = ring(i)}
							{@const p = Math.min(1, g.progress_bp / 10000)}
							<g class="m-{g.metric}">
								<circle cx={SIZE / 2} cy={SIZE / 2} r={k.rad} class="track" stroke-width={W} />
								{#if p > 0}
									<circle cx={SIZE / 2} cy={SIZE / 2} r={k.rad} class="arc" stroke-width={W}
										stroke-dasharray="{Math.max(0.001, p * k.len)} {k.len}" transform="rotate(-90 {SIZE / 2} {SIZE / 2})">
										<title>{LABEL[g.metric]}: {fmt(g, g.value)} de {fmt(g, g.target)}</title>
									</circle>
								{/if}
							</g>
						{/each}
					</svg>
					<ul class="goal-list">
						{#each c.goals as g (g.id)}
							<li class="m-{g.metric}">
								<button class="row" onclick={() => openEdit(g)} disabled={!canEdit || !!g.bonus_entry_id} title={g.bonus_entry_id ? 'Bônus lançado: a meta não muda mais' : ''}>
									<i class="key"></i>
									<span class="grow">
										<span class="lbl">{LABEL[g.metric]}</span>
										<span class="val">{fmt(g, g.value)} <small>de {fmt(g, g.target)}</small></span>
										<small class="sub">
											{#if g.reached}<Icon name="check" /> Meta batida ({pct(g.progress_bp)})
											{:else if isCurrent && g.metric !== 'ticket'}{pct(g.progress_bp)} · {g.pace.on_track ? 'no ritmo para bater' : `faltam ${fmt(g, Math.max(0, g.target - g.value))}, ${fmt(g, g.pace.per_day)} por dia`}
											{:else}{pct(g.progress_bp)}{isPast ? ' · não bateu' : ''}{/if}
										</small>
									</span>
								</button>
								{#if g.bonus_cents}
									<div class="bonus">
										{#if g.bonus_entry_id}<span class="tag">Bônus {brl(g.bonus_cents)} lançado</span>
										{:else if g.reached && canEdit}<button class="btn sm pri" onclick={() => bonus(g)}>Lançar bônus de {brl(g.bonus_cents)}</button>
										{:else}<span class="help">Bônus de {brl(g.bonus_cents)} ao bater</span>{/if}
									</div>
								{/if}
							</li>
						{/each}
					</ul>
				</div>
			</section>
		{/each}
	</div>
{/if}

<Inspector open={!!d} title={d?.id ? 'Editar meta' : 'Nova meta'} subtitle={label} onclose={() => (d = null)}>
	{#if d}
		<form class="stack" onsubmit={save}>
			{#if !d.id}
				<Field label="Profissionais" id="g-p" error={form.errors.professional_ids} help="A mesma meta para cada uma das marcadas.">
					<div class="list card" id="g-p">
						{#each pros as p (p.id)}
							<label class="li"><input type="checkbox" bind:group={d.pros} value={p.id} /><span class="grow">{p.display_name}</span></label>
						{/each}
					</div>
				</Field>
				<Field label="Tipo de meta" id="g-m" error={form.errors.metric} help={HELP[d.metric]}>
					<select id="g-m" class="inp" bind:value={d.metric}>{#each ORDER as m (m)}<option value={m}>{LABEL[m]}</option>{/each}</select>
				</Field>
			{:else}
				<p class="help" style="margin:0">{LABEL[d.metric]}. {HELP[d.metric]}</p>
			{/if}
			{#if money}
				<Field label="Alvo do mês (R$)" id="g-t" error={form.errors.target}><Money id="g-t" bind:value={d.target} /></Field>
			{:else}
				<Field label="Alvo do mês (serviços)" id="g-t" error={form.errors.target}><input id="g-t" class="inp" type="number" min="1" max="100000" bind:value={d.target} /></Field>
			{/if}
			<Field label="Bônus ao bater (R$)" id="g-b" error={form.errors.bonus_cents} help="Opcional. Vira bonificação nas comissões."><Money id="g-b" bind:value={d.bonus} /></Field>
			<Field label="Observação" id="g-n" error={form.errors.notes}><input id="g-n" class="inp" maxlength="200" bind:value={d.notes} placeholder="Ex.: campanha de coloração" /></Field>
			<div class="row-flex">
				<button class="btn pri" disabled={form.busy || (!d.id && !d.pros.length)}>Salvar</button>
				{#if d.id}<button type="button" class="btn danger" onclick={remove}><Icon name="trash" />Excluir</button>{/if}
			</div>
		</form>
	{/if}
</Inspector>

<style>
	/* Categóricas na ordem fixa (faturamento, serviços, produtos, ticket); passos próprios no escuro. */
	.goal-grid { --g1: #257de0; --g2: #f47230; --g3: #00b894; --g4: #f2a600; display: grid; grid-template-columns: repeat(auto-fill, minmax(340px, 1fr)); gap: 16px; }
	:global([data-theme='dark']) .goal-grid { --g1: #338ced; --g2: #e76624; --g3: #00a888; --g4: #d28e05; }
	@media (prefers-color-scheme: dark) { :global(:root:where(:not([data-theme='light']))) .goal-grid { --g1: #338ced; --g2: #e76624; --g3: #00a888; --g4: #d28e05; } }
	.m-revenue { --c: var(--g1); }
	.m-services { --c: var(--g2); }
	.m-products { --c: var(--g3); }
	.m-ticket { --c: var(--g4); }
	.goal-card { padding: 16px; display: grid; gap: 12px; align-content: start; }
	.goal-body { display: flex; gap: 16px; align-items: flex-start; }
	svg { flex: none; }
	.track { fill: none; stroke: var(--fill2); }
	.arc { fill: none; stroke: var(--c); stroke-linecap: round; transition: stroke-dasharray 0.4s; }
	.goal-list { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; flex: 1; min-width: 0; }
	.row { all: unset; display: flex; gap: 8px; align-items: flex-start; width: 100%; cursor: pointer; border-radius: 8px; }
	.row:disabled { cursor: default; }
	.row:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
	.key { width: 10px; height: 10px; border-radius: 50%; background: var(--c); margin-top: 5px; flex: none; }
	.lbl { display: block; font-size: 12px; color: var(--text2); }
	.val { display: block; font-weight: 600; font-variant-numeric: tabular-nums; }
	.val small { font-weight: 400; color: var(--text2); }
	.sub { display: flex; gap: 4px; align-items: center; color: var(--text2); font-size: 12px; }
	.sub :global(svg) { width: 12px; height: 12px; }
	.bonus { margin: 4px 0 0 18px; }
	.bonus .help { font-size: 12px; color: var(--text2); }
	@media (max-width: 420px) { .goal-body { flex-direction: column; align-items: center; } .goal-list { width: 100%; } }
</style>
