<script lang="ts">
	// Conciliação (FN-08): importa o extrato do banco (OFX ou CSV) ou o
	// relatório da maquininha (CSV), casa sozinho pelo valor e data e deixa
	// casar, criar ou ignorar o resto. Na maquininha, aponta taxa diferente
	// da combinada na forma de pagamento.
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type { Account, DivReport, FinCategory, ImportResult, OpenItem, StatementDetail, StatementImport, StatementLine } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let { from, to }: { from: string; to: string } = $props();

	let imports = $state<StatementImport[] | null>(null);
	let failed = $state(false);
	let sel = $state('');
	let det = $state<StatementDetail | null>(null);
	let div = $state<DivReport | null>(null);
	let accounts = $state<Account[]>([]);
	let categories = $state<FinCategory[]>([]);
	type Show = 'pending' | 'done' | 'ignored' | 'all';
	let show = $state<Show>('pending');
	const canEdit = $derived(session.can('finance', 'edit'));

	async function loadImports() {
		try {
			imports = await get<StatementImport[]>('/finance/statements');
			failed = false;
			if (!sel && imports[0]) sel = imports[0].id;
		} catch {
			failed = true;
		}
	}
	async function loadDetail() {
		if (!sel) return (det = null);
		try {
			det = await get<StatementDetail>(`/finance/statements/${sel}`);
		} catch (e) {
			toasts.error(e);
		}
	}
	$effect(() => {
		loadImports();
		get<Account[]>('/finance/accounts').then((a) => (accounts = a)).catch(() => {});
		get<FinCategory[]>('/finance/categories').then((c) => (categories = c)).catch(() => {});
	});
	$effect(() => {
		void sel;
		loadDetail();
	});
	$effect(() => {
		get<DivReport>(`/finance/fee-divergences${qs({ from, to })}`).then((d) => (div = d)).catch(() => (div = null));
	});

	const lines = $derived(
		(det?.lines ?? []).filter((l) =>
			show === 'all' ? true : show === 'pending' ? l.status === 'pending' : show === 'ignored' ? l.status === 'ignored' : l.status === 'matched' || l.status === 'created'
		)
	);
	const cur = $derived(imports?.find((i) => i.id === sel));

	// ---- importar ----
	let up = $state<{ open: boolean; account_id: string; kind: 'bank' | 'acquirer'; file: File | null; busy: boolean; error: string }>({
		open: false, account_id: '', kind: 'bank', file: null, busy: false, error: ''
	});
	function openUpload() {
		const acc = accounts.find((a) => a.active && a.kind === 'bank') ?? accounts.find((a) => a.active && a.kind !== 'cash');
		up = { open: true, account_id: acc?.id ?? '', kind: acc?.kind === 'acquirer' ? 'acquirer' : 'bank', file: null, busy: false, error: '' };
	}
	async function readText(f: File): Promise<string> {
		const buf = await f.arrayBuffer();
		const utf = new TextDecoder('utf-8', { fatal: false }).decode(buf);
		// Muitos bancos ainda mandam OFX/CSV em Latin-1.
		return utf.includes('�') ? new TextDecoder('windows-1252').decode(buf) : utf;
	}
	async function sendUpload(e: Event) {
		e.preventDefault();
		if (!up.file) return (up.error = 'Escolha o arquivo do extrato.');
		if (up.file.size > 3_500_000) return (up.error = 'Arquivo grande demais. Exporte um período menor (até 3 MB).');
		up.busy = true;
		up.error = '';
		try {
			const content = await readText(up.file);
			const r = await post<ImportResult>('/finance/statements', { account_id: up.account_id, kind: up.kind, file_name: up.file.name, content });
			toasts.show(`${r.import.lines} ${r.import.lines === 1 ? 'linha importada' : 'linhas importadas'}, ${r.matched} ${r.matched === 1 ? 'casada' : 'casadas'} sozinhas${r.duplicates ? `, ${r.duplicates} já importadas antes` : ''}.`);
			up.open = false;
			sel = r.import.id;
			show = 'pending';
			await loadImports();
			await loadDetail();
		} catch (err) {
			up.error = err instanceof ApiError ? err.message : 'Não foi possível importar.';
		} finally {
			up.busy = false;
		}
	}

	// ---- ações por linha ----
	let act = $state<{ mode: 'match' | 'create' | null; line: StatementLine | null; category_id: string; description: string; busy: boolean }>({
		mode: null, line: null, category_id: '', description: '', busy: false
	});
	const candidates = $derived.by((): OpenItem[] => {
		const l = act.line;
		if (!l || !det) return [];
		const dir = l.amount_cents < 0 ? 'out' : 'in';
		const target = Math.abs(l.kind === 'acquirer' ? (l.gross_cents ?? l.amount_cents) : l.amount_cents);
		const val = (o: OpenItem) => (l.kind === 'acquirer' ? o.gross_cents : o.status === 'settled' ? o.net_cents : o.net_cents);
		return det.open
			.filter((o) => o.direction === dir)
			.toSorted((a, b) => Math.abs(val(a) - target) - Math.abs(val(b) - target) || Math.abs(Date.parse(a.due_on) - Date.parse(l.posted_on)) - Math.abs(Date.parse(b.due_on) - Date.parse(l.posted_on)))
			.slice(0, 30);
	});
	function replace(l: StatementLine) {
		if (det) det.lines = det.lines.map((x) => (x.id === l.id ? l : x));
	}
	async function run(path: string, body: unknown, ok: string) {
		act.busy = true;
		try {
			const l = await post<StatementLine>(path, body);
			replace(l);
			toasts.show(ok);
			act.mode = null;
			await Promise.all([loadDetail(), loadImports()]);
		} catch (e) {
			toasts.error(e);
		} finally {
			act.busy = false;
		}
	}
	const matchTo = (o: OpenItem) => act.line && run(`/finance/statement-lines/${act.line.id}/match`, { transaction_id: o.id }, 'Linha conciliada');
	const unmatch = (l: StatementLine) => run(`/finance/statement-lines/${l.id}/unmatch`, {}, l.status === 'created' ? 'Desfeito. O lançamento criado foi cancelado.' : 'Conciliação desfeita');
	const ignore = (l: StatementLine) => run(`/finance/statement-lines/${l.id}/ignore`, {}, 'Linha ignorada');
	function openCreate(l: StatementLine) {
		const dir = l.amount_cents < 0 ? 'out' : 'in';
		act = { mode: 'create', line: l, category_id: categories.find((c) => c.direction === dir && c.active && !c.system_key)?.id ?? '', description: l.description, busy: false };
	}
	const create = (e: Event) => {
		e.preventDefault();
		if (act.line) run(`/finance/statement-lines/${act.line.id}/create`, { category_id: act.category_id, description: act.description }, 'Lançamento criado e conciliado');
	};

	const STATUS: Record<string, string> = { pending: 'Pendente', matched: 'Conciliada', created: 'Lançamento criado', ignored: 'Ignorada' };
	const parc = (a: number | null, b: number | null) => (b && b > 1 ? ` ${a}/${b}` : '');
</script>

{#if failed}
	<Empty text="Não foi possível carregar a conciliação. Verifique a conexão."><button class="btn" onclick={loadImports}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !imports}
	<div class="skeleton" style="height:300px"></div>
{:else}
	<div class="fin-bar">
		{#if imports.length}
			<select class="inp grow" bind:value={sel} aria-label="Extrato importado">
				{#each imports as i (i.id)}
					<option value={i.id}>{i.account_name} · {i.kind === 'acquirer' ? 'maquininha' : 'banco'} · {dateBR(i.first_on)} a {dateBR(i.last_on)} · {i.pending ? `${i.pending} pendentes` : 'tudo conciliado'}</option>
				{/each}
			</select>
		{/if}
		{#if canEdit}<button class="btn pri" onclick={openUpload}><Icon name="up" />Importar extrato</button>{/if}
	</div>

	{#if !imports.length}
		<Empty text="Nenhum extrato importado ainda. Baixe o extrato do banco em OFX (ou CSV) ou o relatório de vendas da maquininha em CSV e importe aqui: o sistema casa sozinho o que bater em valor e data.">
			{#if canEdit}<button class="btn pri" onclick={openUpload}><Icon name="up" />Importar extrato</button>{/if}
		</Empty>
	{:else if cur}
		<div class="kpis">
			<div class="kpi"><span class="cap">Linhas</span><span class="v">{cur.lines}</span><small>{cur.file_name}</small></div>
			<div class="kpi"><span class="cap">Conciliadas</span><span class="v">{cur.matched}</span><small>{cur.lines ? Math.round((cur.matched / cur.lines) * 100) : 0}% do extrato</small></div>
			<button class="kpi" class:alert={cur.pending > 0} onclick={() => (show = 'pending')}><span class="cap">Pendentes</span><span class="v">{cur.pending}</span><small>{cur.pending ? 'Case, crie ou ignore' : 'Nada pendente'}</small></button>
		</div>
		<div class="fin-bar">
			<Seg label="Mostrar" bind:value={show} options={[['pending', 'Pendentes'], ['done', 'Conciliadas'], ['ignored', 'Ignoradas'], ['all', 'Todas']]} />
		</div>
		{#if !det}
			<div class="skeleton" style="height:240px"></div>
		{:else if !lines.length}
			<Empty text={show === 'pending' ? 'Tudo conciliado neste extrato.' : 'Nenhuma linha aqui.'} />
		{:else}
			<table class="tbl rec">
				<thead><tr><th>Data</th><th>No extrato</th><th class="num">Valor</th><th>No sistema</th><th></th></tr></thead>
				<tbody>
					{#each lines as l (l.id)}
						<tr>
							<td class="num" style="text-align:left">{dateBR(l.posted_on)}</td>
							<td>
								{l.description || '—'}
								{#if l.kind === 'acquirer'}
									<small class="sub">{l.description.includes(l.brand) ? "" : `${l.brand}${parc(l.installment, l.installments)} · `}bruto {brl(l.gross_cents)} · taxa {brl(l.fee_cents)}
										{#if l.expected_fee_cents !== null && l.fee_cents !== null && l.fee_cents !== l.expected_fee_cents}<b class="neg"> · combinado {brl(l.expected_fee_cents)}</b>{/if}
									</small>
								{/if}
							</td>
							<td class="num money" class:neg={l.amount_cents < 0}>{l.amount_cents < 0 ? '− ' : ''}{brl(Math.abs(l.amount_cents))}</td>
							<td>
								<span class="st st-{l.status}"><i></i>{STATUS[l.status]}</span>
								{#if l.tx_description}<small class="sub">{l.tx_description}{l.tx_order_number ? ` · comanda ${l.tx_order_number}` : ''} · {brl(l.tx_net_cents)}{l.matched_by_name ? ` · por ${l.matched_by_name}` : ' · automático'}</small>{/if}
							</td>
							<td class="acts-cell">
								{#if canEdit}
									{#if l.status === 'pending'}
										<button class="btn sm" onclick={() => (act = { mode: 'match', line: l, category_id: '', description: '', busy: false })}>Casar</button>
										<button class="btn sm ghost" onclick={() => openCreate(l)}>Criar</button>
										<button class="btn sm ghost" onclick={() => ignore(l)}>Ignorar</button>
									{:else}
										<button class="btn sm ghost" onclick={() => unmatch(l)}><Icon name="undo" />{l.status === 'ignored' ? 'Voltar' : 'Desfazer'}</button>
									{/if}
								{/if}
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		{/if}
	{/if}

	<section class="card divs">
		<div class="row-flex" style="justify-content:space-between">
			<div><div class="hl">Taxas da maquininha</div><p class="help" style="margin:2px 0 0">Vendas do período em que a taxa cobrada difere da combinada na forma de pagamento.</p></div>
			{#if div && div.rows.length}<span class="money" class:neg={div.diff_cents > 0}>{div.diff_cents > 0 ? 'Cobrado a mais ' : 'Cobrado a menos '}{brl(Math.abs(div.diff_cents))}</span>{/if}
		</div>
		{#if !div}
			<p class="help">Sem dados da maquininha para o período.</p>
		{:else if !div.rows.length}
			<p class="help"><Icon name="check" /> Nenhuma diferença de taxa no período. Importe o relatório da maquininha para conferir.</p>
		{:else}
			<table class="tbl">
				<thead><tr><th>Data</th><th>Venda</th><th class="num">Bruto</th><th class="num">Cobrada</th><th class="num">Combinada</th><th class="num">Diferença</th></tr></thead>
				<tbody>
					{#each div.rows as r (r.line_id)}
						<tr>
							<td class="num" style="text-align:left">{dateBR(r.posted_on)}</td>
							<td>{r.method_name ?? r.brand}{parc(r.installment, r.installments)}<small class="sub">{r.account_name}{r.order_number ? ` · comanda ${r.order_number}` : ''}{r.reference ? ` · ${r.reference}` : ''}</small></td>
							<td class="num money">{brl(r.gross_cents)}</td>
							<td class="num money">{brl(r.fee_cents)}</td>
							<td class="num money">{brl(r.expected_fee_cents)}</td>
							<td class="num money" class:neg={r.diff_cents > 0}>{r.diff_cents > 0 ? '+' : '−'} {brl(Math.abs(r.diff_cents))}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		{/if}
	</section>
{/if}

<Inspector open={up.open} title="Importar extrato" onclose={() => (up.open = false)}>
	{#if up.open}
		<form class="stack" onsubmit={sendUpload}>
			<Field label="Conta" id="st-a">
				<select id="st-a" class="inp" bind:value={up.account_id} onchange={() => (up.kind = accounts.find((a) => a.id === up.account_id)?.kind === 'acquirer' ? 'acquirer' : 'bank')}>
					{#each accounts.filter((a) => a.active && a.kind !== 'cash') as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
				</select>
			</Field>
			<Seg label="Tipo de arquivo" bind:value={up.kind} options={[['bank', 'Extrato do banco'], ['acquirer', 'Maquininha']]} />
			<Field label="Arquivo" id="st-f" error={up.error} help={up.kind === 'bank' ? 'OFX (recomendado) ou CSV com data, descrição e valor. Linhas repetidas de outra importação são puladas.' : 'CSV do portal da maquininha com data, bruto, taxa, líquido, bandeira e parcela.'}>
				<input id="st-f" class="inp" type="file" accept=".ofx,.csv,.txt" onchange={(e) => (up.file = e.currentTarget.files?.[0] ?? null)} />
			</Field>
			<div class="row-flex"><button class="btn pri" disabled={up.busy || !up.account_id}>{up.busy ? 'Importando…' : 'Importar'}</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={act.mode === 'match'} title="Casar com lançamento" subtitle={act.line ? `${dateBR(act.line.posted_on)} · ${brl(Math.abs(act.line.amount_cents))}` : ''} onclose={() => (act.mode = null)}>
	{#if act.mode === 'match' && act.line}
		<p class="help" style="margin-top:0">{act.line.description}. Os mais parecidos em valor e data aparecem primeiro. Se o lançamento estiver em aberto, ele recebe baixa na data do extrato.</p>
		{#if !candidates.length}
			<Empty text="Nenhum lançamento em aberto ou sem conciliar perto desta data. Use Criar para lançar a partir da linha." />
		{:else}
			<div class="list card">
				{#each candidates as o (o.id)}
					<button class="li" disabled={act.busy} onclick={() => matchTo(o)}>
						<span class="grow">{o.description}<small>{o.status === 'open' ? `Vence ${dateBR(o.due_on)}` : `Baixado ${dateBR(o.settled_on)}`}{o.method_name ? ` · ${o.method_name}` : ''}{o.installments > 1 ? ` · ${o.installment}/${o.installments}` : ''}{o.order_number ? ` · comanda ${o.order_number}` : ''}</small></span>
						<span class="v money">{brl(act.line.kind === 'acquirer' ? o.gross_cents : o.net_cents)}</span>
					</button>
				{/each}
			</div>
		{/if}
	{/if}
</Inspector>

<Inspector open={act.mode === 'create'} title="Criar lançamento" subtitle={act.line ? `${dateBR(act.line.posted_on)} · ${brl(Math.abs(act.line.amount_cents))}` : ''} onclose={() => (act.mode = null)}>
	{#if act.mode === 'create' && act.line}
		{@const dir = act.line.amount_cents < 0 ? 'out' : 'in'}
		<form class="stack" onsubmit={create}>
			<p class="help" style="margin:0">Para o que só apareceu no banco, como tarifa ou Pix sem comanda. O lançamento já entra baixado e conciliado.</p>
			<Field label="Descrição" id="cl-d"><input id="cl-d" class="inp" bind:value={act.description} /></Field>
			<Field label="Categoria" id="cl-c">
				<select id="cl-c" class="inp" bind:value={act.category_id}>
					{#each categories.filter((c) => c.direction === dir && c.active) as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
				</select>
			</Field>
			<div class="row-flex"><button class="btn pri" disabled={act.busy || !act.category_id}>Criar e conciliar</button></div>
		</form>
	{/if}
</Inspector>

<style>
	.sub { display: block; color: var(--text2); font-size: 12px; margin-top: 2px; }
	.st { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; }
	.st i { width: 8px; height: 8px; border-radius: 50%; background: var(--st-fat); }
	.st-matched i, .st-created i { background: var(--st-conf); }
	.st-pending i { background: var(--st-agu); }
	.acts-cell { white-space: nowrap; text-align: right; }
	.acts-cell .btn { margin-left: 4px; }
	.divs { padding: 16px; margin-top: 20px; display: grid; gap: 10px; }
	@media (max-width: 720px) {
		.rec thead { display: none; }
		.rec tr { display: grid; grid-template-columns: auto 1fr auto; gap: 2px 10px; padding: 10px 0; border-bottom: 1px solid var(--sep); }
		.rec td { border: 0 !important; padding: 0 !important; }
		.rec td:nth-child(2) { grid-column: 2; }
		.rec td:nth-child(4), .rec td:nth-child(5) { grid-column: 1 / -1; text-align: left; }
		.acts-cell .btn { margin: 6px 6px 0 0; }
	}
</style>
