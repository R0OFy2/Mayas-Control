<script lang="ts">
	// Resultado do mês (FN-10): DRE gerencial por competência, comparada ao
	// período anterior, com margem de contribuição e ponto de equilíbrio.
	// Exportação para o contador (FN-11) com os códigos do plano de contas.
	import { get, qs } from '#lib/api/client.ts';
	import type { Dre, DreGroup, DreReport, LedgerExport } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, downloadCsv, pct } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';

	let { from, to, label }: { from: string; to: string; label: string } = $props();

	let r = $state<DreReport | null>(null);
	let failed = $state(false);
	let open = $state<Record<string, boolean>>({});
	let exporting = $state(false);

	async function load() {
		try {
			r = await get<DreReport>(`/finance/dre${qs({ from, to })}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void from;
		void to;
		r = null;
		load();
	});

	type Row = { key: keyof Dre; label: string; sign: '' | '−' | '+' | '='; group?: DreGroup | 'fixed' | 'variable'; strong?: boolean; help?: string };
	const ROWS: Row[] = [
		{ key: 'revenue_cents', label: 'Receita bruta', sign: '', group: 'revenue', strong: true, help: 'Serviços, produtos e pacotes pela data da venda.' },
		{ key: 'deductions_cents', label: 'Deduções', sign: '−', group: 'deduction', help: 'Taxas de cartão e impostos sobre a venda.' },
		{ key: 'net_revenue_cents', label: 'Receita líquida', sign: '=', strong: true },
		{ key: 'costs_cents', label: 'Custos', sign: '−', group: 'cost', help: 'Comissões (sem gorjetas) e custo dos produtos vendidos e usados.' },
		{ key: 'gross_profit_cents', label: 'Lucro bruto', sign: '=', strong: true },
		{ key: 'variable_expenses_cents', label: 'Despesas variáveis', sign: '−', group: 'variable' },
		{ key: 'fixed_expenses_cents', label: 'Despesas fixas', sign: '−', group: 'fixed', help: 'Marque as fixas em Configurações › Financeiro.' },
		{ key: 'operating_cents', label: 'Resultado operacional', sign: '=', strong: true },
		{ key: 'other_in_cents', label: 'Outras receitas', sign: '+', group: 'other_in' },
		{ key: 'other_out_cents', label: 'Outras saídas', sign: '−', group: 'other_out' },
		{ key: 'result_cents', label: 'Resultado do período', sign: '=', strong: true }
	];
	function detail(g: Row['group']): [string, number][] {
		if (!r || !g) return [];
		const out: [string, number][] = r.lines
			.filter((l) => (g === 'fixed' ? l.dre_group === 'expense' && l.fixed : g === 'variable' ? l.dre_group === 'expense' && !l.fixed : l.dre_group === g))
			.map((l) => [l.name, l.cents]);
		if (g === 'deduction' && r.card_fees_cents) out.unshift(['Taxas de cartão e Pix', r.card_fees_cents]);
		if (g === 'cost') {
			if (r.commissions_cents) out.unshift(['Comissões das profissionais', r.commissions_cents]);
			if (r.cogs_cents) out.push(['Custo dos produtos', r.cogs_cents]);
		}
		return out.filter(([, c]) => c !== 0).toSorted((a, b) => b[1] - a[1]);
	}
	function variation(cur: number, prev: number): string {
		if (!prev) return cur ? 'novo' : '—';
		const v = Math.round(((cur - prev) / Math.abs(prev)) * 1000) / 10;
		return `${v > 0 ? '+' : ''}${v.toLocaleString('pt-BR')}%`;
	}
	const v = (x: Dre, k: keyof Dre) => (x[k] as number | null) ?? 0;
	const empty = $derived(!!r && !r.dre.revenue_cents && !r.dre.costs_cents && !r.dre.fixed_expenses_cents && !r.dre.variable_expenses_cents);
	const reach = $derived(r?.dre.breakeven_cents ? Math.min(100, Math.round((r.dre.revenue_cents / r.dre.breakeven_cents) * 100)) : null);

	async function exportLedger() {
		exporting = true;
		try {
			const x = await get<LedgerExport>(`/finance/accounting-export${qs({ from, to })}`);
			if (!x.rows.length) {
				toasts.show('Nenhum lançamento baixado no período.');
				return;
			}
			downloadCsv(`contador-${from}-a-${to}.csv`, [
				['Data', 'Competência', 'Tipo', 'Descrição', 'Documento', 'Favorecido', 'Conta', 'Código da conta', 'Categoria', 'Código da categoria', 'Forma', 'Bruto', 'Taxa', 'Líquido', 'Comanda'],
				...x.rows.map((l) => [
					dateBR(l.settled_on), dateBR(l.competence_on), l.direction === 'in' ? 'Entrada' : 'Saída', l.description, l.document, l.counterparty,
					l.account_name, l.account_code, l.category_name, l.category_code, l.method_name,
					((l.direction === 'out' ? -1 : 1) * l.gross_cents / 100).toFixed(2).replace('.', ','), (l.fee_cents / 100).toFixed(2).replace('.', ','),
					((l.direction === 'out' ? -1 : 1) * l.net_cents / 100).toFixed(2).replace('.', ','), l.order_number
				])
			]);
			if (x.missing_codes.length) toasts.show(`Arquivo gerado. Sem código contábil: ${x.missing_codes.slice(0, 4).join(', ')}${x.missing_codes.length > 4 ? ` e mais ${x.missing_codes.length - 4}` : ''}.`, undefined, 9000);
			else toasts.show(`Arquivo para o contador gerado com ${x.rows.length} lançamentos.`);
		} catch (e) {
			toasts.error(e);
		} finally {
			exporting = false;
		}
	}
</script>

<div class="fin-bar">
	<span class="help grow">Por competência: a venda conta no mês em que foi feita, mesmo que o cartão caia depois. Gorjetas, vales e transferências ficam de fora.</span>
	<button class="btn" onclick={exportLedger} disabled={exporting}><Icon name="down" />{exporting ? 'Gerando…' : 'Exportar para o contador'}</button>
</div>

{#if failed}
	<Empty text="Não foi possível montar o resultado. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="kpis"><div class="skeleton" style="height:80px"></div><div class="skeleton" style="height:80px"></div><div class="skeleton" style="height:80px"></div></div>
	<div class="skeleton" style="height:360px"></div>
{:else if empty}
	<Empty text="Sem vendas nem despesas em {label}. O resultado aparece assim que houver comandas fechadas ou contas lançadas." />
{:else}
	{@const d = r.dre}
	<div class="kpis">
		<div class="kpi"><span class="cap">Receita bruta</span><span class="v">{brl(d.revenue_cents)}</span><small>{variation(d.revenue_cents, r.previous.revenue_cents)} sobre {dateBR(r.previous_from)} a {dateBR(r.previous_to)}</small></div>
		<div class="kpi" class:alert={d.result_cents < 0}><span class="cap">Resultado</span><span class="v">{brl(d.result_cents)}</span><small>{d.margin_bp !== null ? `Margem de ${pct(d.margin_bp)}` : 'Sem receita no período'}</small></div>
		<div class="kpi">
			<span class="cap">Ponto de equilíbrio</span>
			<span class="v">{d.breakeven_cents !== null ? brl(d.breakeven_cents) : '—'}</span>
			<small>
				{#if d.breakeven_cents === null}Precisa de margem de contribuição positiva
				{:else if d.revenue_cents >= d.breakeven_cents}Atingido: {brl(d.revenue_cents - d.breakeven_cents)} acima
				{:else}Faltam {brl(d.breakeven_cents - d.revenue_cents)} em vendas{/if}
			</small>
			{#if reach !== null}<span class="meter" role="meter" aria-label="Quanto do ponto de equilíbrio foi atingido" aria-valuenow={reach} aria-valuemin={0} aria-valuemax={100}><i style="width:{reach}%"></i></span>{/if}
		</div>
	</div>

	<table class="tbl dre">
		<thead><tr><th>{label}</th><th class="num">Valor</th><th class="num">% da receita</th><th class="num">Anterior</th><th class="num">Variação</th></tr></thead>
		<tbody>
			{#each ROWS as row (row.key)}
				{@const cur = v(d, row.key)}
				{@const prev = v(r.previous, row.key)}
				{@const items = detail(row.group)}
				<tr class:strong={row.strong} class:sum={row.sign === '='}>
					<td>
						{#if items.length}
							<button class="exp" aria-expanded={!!open[row.key]} onclick={() => (open[row.key] = !open[row.key])}><span class="chev" class:on={!!open[row.key]}><Icon name="r" /></span>{row.sign && row.sign !== '=' ? `(${row.sign}) ` : ''}{row.label}</button>
						{:else}
							<span class="exp-sp">{row.sign && row.sign !== '=' ? `(${row.sign}) ` : ''}{row.label}</span>
						{/if}
						{#if row.help}<small class="sub">{row.help}</small>{/if}
					</td>
					<td class="num money" class:neg={row.sign === '=' && cur < 0}>{brl(cur)}</td>
					<td class="num">{d.revenue_cents ? pct(Math.round((cur * 10000) / d.revenue_cents)) : '—'}</td>
					<td class="num money muted">{brl(prev)}</td>
					<td class="num muted">{variation(cur, prev)}</td>
				</tr>
				{#if open[row.key]}
					{#each items as [name, c] (name)}
						<tr class="det"><td>{name}</td><td class="num money">{brl(c)}</td><td class="num">{d.revenue_cents ? pct(Math.round((c * 10000) / d.revenue_cents)) : '—'}</td><td></td><td></td></tr>
					{/each}
				{/if}
			{/each}
		</tbody>
	</table>
	{#if d.contribution_bp !== null}
		<p class="help">Margem de contribuição: {pct(d.contribution_bp)} de cada real vendido sobra depois de taxas, custos e despesas variáveis para pagar as fixas ({brl(d.fixed_expenses_cents)} no período).</p>
	{/if}
{/if}

<style>
	.sub { display: block; color: var(--text2); font-size: 12px; font-weight: 400; margin: 2px 0 0 22px; }
	.dre tr.strong td { font-weight: 600; }
	.dre tr.sum td { background: var(--fill); }
	.dre tr.det td { font-size: 13px; color: var(--text2); }
	.dre tr.det td:first-child { padding-left: 40px; }
	.exp { all: unset; cursor: pointer; display: inline-flex; align-items: center; gap: 6px; }
	.exp:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; border-radius: 4px; }
	.exp :global(svg) { width: 14px; height: 14px; color: var(--text2); }
	.chev { display: inline-flex; transition: transform 0.15s; }
	.chev.on { transform: rotate(90deg); }
	.exp-sp { padding-left: 20px; }
	.muted { color: var(--text2); }
	.meter { display: block; height: 4px; border-radius: 2px; background: var(--fill2); margin-top: 8px; overflow: hidden; }
	.meter i { display: block; height: 100%; background: var(--accent); border-radius: 2px; }
	@media (max-width: 720px) {
		.dre th:nth-child(4), .dre td:nth-child(4), .dre th:nth-child(5), .dre td:nth-child(5) { display: none; }
	}
</style>
