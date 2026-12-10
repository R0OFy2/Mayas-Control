<script lang="ts">
	// Fluxo de caixa (FN-10): saldo realizado até hoje e projetado pelos
	// lançamentos em aberto (vencidos entram como atrasados, à parte).
	// Uma série só: linha cheia no realizado, tracejada no projetado.
	import { get, qs } from '#lib/api/client.ts';
	import type { CashFlowReport, FlowPoint } from '#lib/api/types.ts';
	import { brl, dateBR } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';

	type Win = '30' | '60' | '90';
	let win = $state<Win>('60');
	let f = $state<CashFlowReport | null>(null);
	let failed = $state(false);

	function addDays(iso: string, n: number) {
		const d = new Date(`${iso}T12:00:00Z`);
		d.setUTCDate(d.getUTCDate() + n);
		return d.toISOString().slice(0, 10);
	}
	async function load() {
		try {
			// Sem datas, a API usa hoje−30 a hoje+60; com janela, pede a partir do "hoje" do salão.
			const base = f?.today;
			f = await get<CashFlowReport>(`/finance/cash-flow${base ? qs({ from: addDays(base, -30), to: addDays(base, Number(win)) }) : ''}`);
			if (!base && win !== '60') return load();
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void win;
		load();
	});

	// ---- gráfico ----
	let w = $state(640);
	const H = 220;
	const padT = 16;
	const padB = 24;
	const padR = 64;
	let hover = $state<number | null>(null);
	const days = $derived(f?.days ?? []);
	const bounds = $derived.by(() => {
		const vals = days.map((d) => d.balance_cents);
		let lo = Math.min(0, ...vals);
		let hi = Math.max(1, ...vals);
		const pad = (hi - lo) * 0.08 || 100;
		return { lo: lo - (lo < 0 ? pad : 0), hi: hi + pad };
	});
	const x = (i: number) => (days.length > 1 ? (i / (days.length - 1)) * (w - padR) : 0);
	const y = (v: number) => padT + (1 - (v - bounds.lo) / (bounds.hi - bounds.lo)) * (H - padT - padB);
	const ti = $derived(days.findIndex((d) => d.projected));
	const todayIdx = $derived(ti === -1 ? days.length - 1 : Math.max(0, ti - 1));
	const pathOf = (from: number, to: number) =>
		days.slice(from, to + 1).map((d, k) => `${k ? 'L' : 'M'}${x(from + k).toFixed(1)},${y(d.balance_cents).toFixed(1)}`).join('');
	const real = $derived(days.length ? pathOf(0, todayIdx) : '');
	const proj = $derived(days.length && todayIdx < days.length - 1 ? pathOf(todayIdx, days.length - 1) : '');
	const grid = $derived.by(() => {
		const span = bounds.hi - bounds.lo;
		const raw = span / 4;
		const p = 10 ** Math.floor(Math.log10(Math.max(1, raw)));
		const n = raw / p;
		const step = (n >= 5 ? 5 : n >= 2 ? 2 : 1) * p;
		const out: number[] = [];
		for (let v = Math.ceil(bounds.lo / step) * step; v <= bounds.hi; v += step) out.push(v);
		return out;
	});
	const lowIdx = $derived(days.findIndex((d) => d.day === f?.lowest_on));
	const short = (iso: string) => `${iso.slice(8, 10)}/${iso.slice(5, 7)}`;
	const compact = (c: number) => {
		const r = c / 100;
		return Math.abs(r) >= 1000 ? `${(r / 1000).toLocaleString('pt-BR', { maximumFractionDigits: 1 })} mil` : r.toLocaleString('pt-BR', { maximumFractionDigits: 0 });
	};
	const ticks = $derived.by(() => {
		const n = Math.max(2, Math.floor(w / 90));
		const step = Math.max(1, Math.ceil(days.length / n));
		return days.map((_, i) => i).filter((i) => i % step === 0);
	});
	function onMove(e: PointerEvent) {
		const r = (e.currentTarget as SVGElement).getBoundingClientRect();
		const i = Math.round(((e.clientX - r.left) / Math.max(1, w - padR)) * (days.length - 1));
		hover = Math.max(0, Math.min(days.length - 1, i));
	}
	const hp = $derived<FlowPoint | undefined>(hover === null ? undefined : days[hover]);
	const moves = $derived(days.filter((d) => d.in_cents || d.out_cents || d.planned_in_cents || d.planned_out_cents));
	let showTable = $state(false);
</script>

<div class="fin-bar">
	<Seg label="Projeção" bind:value={win} options={[['30', 'Próximos 30 dias'], ['60', '60 dias'], ['90', '90 dias']]} />
	<span class="help grow">Saldo de todas as contas. Daqui para frente, usa o que está a receber e a pagar.</span>
</div>

{#if failed}
	<Empty text="Não foi possível montar o fluxo de caixa. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !f}
	<div class="skeleton" style="height:300px"></div>
{:else}
	<div class="kpis">
		<div class="kpi"><span class="cap">Saldo hoje</span><span class="v" class:neg={(days[todayIdx]?.balance_cents ?? 0) < 0}>{brl(days[todayIdx]?.balance_cents ?? f.opening_cents)}</span><small>{dateBR(f.today)}</small></div>
		<div class="kpi"><span class="cap">Saldo previsto em {dateBR(f.to)}</span><span class="v" class:neg={f.closing_cents < 0}>{brl(f.closing_cents)}</span><small>Se tudo for pago e recebido em dia</small></div>
		<div class="kpi" class:alert={f.lowest_cents < 0}><span class="cap">Menor saldo</span><span class="v">{brl(f.lowest_cents)}</span><small>{f.lowest_cents < 0 ? `Fica negativo em ${dateBR(f.lowest_on)}` : `Em ${dateBR(f.lowest_on)}`}</small></div>
	</div>
	{#if f.late_in_cents || f.late_out_cents}
		<p class="help late"><Icon name="alert" />Vencidos fora da projeção: a receber {brl(f.late_in_cents)} · a pagar {brl(f.late_out_cents)}. Dê baixa ou renegocie em A receber e A pagar.</p>
	{/if}

	<figure class="card chart" bind:clientWidth={w}>
		<figcaption class="hl">Saldo diário, {dateBR(f.from)} a {dateBR(f.to)}</figcaption>
		<svg width={w} height={H} role="img" aria-label="Saldo diário: hoje {brl(days[todayIdx]?.balance_cents ?? 0)}, menor {brl(f.lowest_cents)} em {dateBR(f.lowest_on)}, previsto no fim {brl(f.closing_cents)}"
			onpointermove={onMove} onpointerleave={() => (hover = null)}>
			{#each grid as g (g)}
				<line x1="0" x2={w - padR + 6} y1={y(g)} y2={y(g)} class={g === 0 ? 'zero' : 'grid'} />
				<text x={w} y={y(g) + 4} class="gl" text-anchor="end">{compact(g)}</text>
			{/each}
			{#each ticks as i (i)}<text x={x(i)} y={H - 6} class="gl" text-anchor={i === 0 ? 'start' : 'middle'}>{short(days[i]?.day ?? '')}</text>{/each}
			<line x1={x(todayIdx)} x2={x(todayIdx)} y1={padT - 6} y2={H - padB} class="today" />
			<text x={x(todayIdx) + 4} y={padT - 4} class="gl">hoje</text>
			<path d={real} class="ln" />
			{#if proj}<path d={proj} class="ln proj" />{/if}
			{#if lowIdx >= 0}
				{@const lp = days[lowIdx]}
				{#if lp}<circle cx={x(lowIdx)} cy={y(lp.balance_cents)} r="4.5" class="dot" />{/if}
			{/if}
			{#if hp && hover !== null}
				<line x1={x(hover)} x2={x(hover)} y1={padT} y2={H - padB} class="cross" />
				<circle cx={x(hover)} cy={y(hp.balance_cents)} r="4.5" class="dot" />
			{/if}
		</svg>
		<div class="keys" aria-hidden="true"><span><i class="k"></i>Realizado</span><span><i class="k proj"></i>Projetado</span></div>
		{#if hp && hover !== null}
			<div class="tip" style="left:{Math.min(Math.max(x(hover), 90), w - 90)}px" role="status">
				<b>{brl(hp.balance_cents)}</b>
				<span>{dateBR(hp.day)}{hp.projected ? ' · previsto' : ''}</span>
				{#if hp.projected}
					{#if hp.planned_in_cents}<span>A receber {brl(hp.planned_in_cents)}</span>{/if}
					{#if hp.planned_out_cents}<span>A pagar {brl(hp.planned_out_cents)}</span>{/if}
				{:else}
					{#if hp.in_cents}<span>Entrou {brl(hp.in_cents)}</span>{/if}
					{#if hp.out_cents}<span>Saiu {brl(hp.out_cents)}</span>{/if}
				{/if}
			</div>
		{/if}
	</figure>

	<button class="btn ghost" onclick={() => (showTable = !showTable)} aria-expanded={showTable}><Icon name="list" />{showTable ? 'Esconder tabela' : 'Ver dias com movimento em tabela'}</button>
	{#if showTable}
		{#if !moves.length}
			<Empty text="Nenhum movimento no período." />
		{:else}
			<table class="tbl">
				<thead><tr><th>Dia</th><th class="num">Entradas</th><th class="num">Saídas</th><th class="num">Saldo</th></tr></thead>
				<tbody>
					{#each moves as d (d.day)}
						<tr>
							<td>{dateBR(d.day)}{d.projected ? ' · previsto' : ''}</td>
							<td class="num money">{brl(d.projected ? d.planned_in_cents : d.in_cents)}</td>
							<td class="num money">{brl(d.projected ? d.planned_out_cents : d.out_cents)}</td>
							<td class="num money" class:neg={d.balance_cents < 0}>{brl(d.balance_cents)}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		{/if}
	{/if}
{/if}

<style>
	.chart { position: relative; margin: 0 0 12px; padding: 14px 16px 10px; }
	.chart figcaption { margin-bottom: 8px; }
	svg { display: block; overflow: visible; touch-action: pan-y; }
	.grid { stroke: var(--sep); stroke-dasharray: 2 3; }
	.zero { stroke: var(--text2); stroke-opacity: 0.5; }
	.gl { fill: var(--text2); font-size: 11px; font-variant-numeric: tabular-nums; }
	.ln { fill: none; stroke: var(--accent); stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
	.ln.proj { stroke-dasharray: 5 4; }
	.today { stroke: var(--text2); stroke-opacity: 0.6; }
	.cross { stroke: var(--text2); stroke-opacity: 0.4; }
	.dot { fill: var(--accent); stroke: var(--surface); stroke-width: 2; }
	.keys { display: flex; gap: 16px; font-size: 12px; color: var(--text2); margin-top: 6px; }
	.keys span { display: inline-flex; align-items: center; gap: 6px; }
	.k { width: 18px; height: 0; border-top: 2px solid var(--accent); }
	.k.proj { border-top-style: dashed; }
	.tip { position: absolute; top: 34px; transform: translateX(-50%); background: var(--surface); box-shadow: var(--shadow), 0 0 0 1px var(--sep); border-radius: 8px; padding: 6px 10px; font-size: 12px; display: grid; gap: 1px; pointer-events: none; white-space: nowrap; }
	.tip b { font-size: 13px; font-variant-numeric: tabular-nums; }
	.tip span { color: var(--text2); }
	.late { display: flex; gap: 6px; align-items: center; margin: 0 0 12px; }
</style>
