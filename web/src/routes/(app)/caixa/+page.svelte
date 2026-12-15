<script lang="ts">
	// Caixa (FN-04 a FN-06): abrir com fundo de troco, suprimento, sangria,
	// fechamento cego por forma de pagamento, histórico, quebras e conferência.
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type { Account, CashCurrent, CashDetail, CashSession } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, isoDate, timeBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import { devices } from '#lib/stores/devices.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';

	let cur = $state<CashCurrent | null>(null);
	let failed = $state(false);
	let accounts = $state<Account[]>([]);
	let history = $state<CashSession[] | null>(null);
	let filter = $state<'all' | 'diff'>('all');
	let from = $state(isoDate(new Date(Date.now() - 30 * 864e5)));
	let busy = $state(false);
	$effect(() => { if (!devices.checked) devices.probe(); });
	async function drawer() {
		const why = await dialog.reason('Abrir a gaveta?', 'Sem venda, a abertura fica registrada na auditoria com o motivo.', 'Abrir gaveta', false);
		if (!why) return;
		try {
			await devices.openDrawer(why);
			toasts.show('Gaveta aberta');
		} catch (e) {
			toasts.error(e instanceof Error ? e.message : 'Não foi possível abrir a gaveta.');
		}
	}

	let insp = $state<'move' | 'close' | 'result' | 'detail' | null>(null);
	let detail = $state<CashDetail | null>(null);

	const canSeeAll = $derived(session.can('cash', 'view_all') || session.can('cash', 'special'));
	const d = $derived(cur?.detail ?? null);

	async function load() {
		try {
			cur = await get<CashCurrent>('/cash/current');
			failed = false;
		} catch {
			failed = true;
		}
		loadHistory();
	}
	async function loadHistory() {
		history = await get<CashSession[]>(`/cash/sessions${qs({ from, with_diff: filter === 'diff' ? true : null })}`).catch(() => []);
	}
	$effect(() => {
		load();
		get<Account[]>('/finance/accounts').then((a) => (accounts = a)).catch(() => {});
	});
	$effect(() => {
		void filter;
		void from;
		if (cur) loadHistory();
	});

	// ---- abrir ----
	let openForm = $state({ account: '', opening: 0 });
	let openErr = $state('');
	$effect(() => {
		if (!openForm.account) openForm.account = accounts.find((a) => a.kind === 'cash' && a.active)?.id ?? '';
	});
	async function openCash() {
		busy = true;
		openErr = '';
		try {
			const r = await post<CashDetail>('/cash/sessions', { account_id: openForm.account || null, opening_cents: openForm.opening });
			cur = { detail: r, require_open_cash: cur?.require_open_cash ?? false };
			toasts.show(`Caixa aberto com ${brl(openForm.opening)} de troco`);
			loadHistory();
		} catch (e) {
			openErr = e instanceof ApiError ? e.message : 'Não foi possível abrir o caixa.';
		} finally {
			busy = false;
		}
	}

	// ---- suprimento e sangria ----
	let mv = $state({ kind: 'bleed' as 'supply' | 'bleed', amount: 0, reason: '', other: '' });
	let mvErr = $state('');
	function openMove(kind: 'supply' | 'bleed') {
		mv = { kind, amount: 0, reason: '', other: '' };
		mvErr = '';
		insp = 'move';
	}
	async function doMove() {
		if (!d) return;
		busy = true;
		mvErr = '';
		try {
			const r = await post<CashDetail>(`/cash/sessions/${d.session.id}/moves`, {
				kind: mv.kind, amount_cents: mv.amount, reason: mv.reason, other_account_id: mv.other || null
			});
			cur = { detail: r, require_open_cash: cur?.require_open_cash ?? false };
			toasts.show(`${mv.kind === 'supply' ? 'Suprimento' : 'Sangria'} de ${brl(mv.amount)} registrado`);
			insp = null;
		} catch (e) {
			mvErr = e instanceof ApiError ? e.message : 'Não foi possível registrar.';
		} finally {
			busy = false;
		}
	}

	// ---- fechar ----
	let counts = $state<Record<string, number>>({});
	let notes = $state('');
	let closeErr = $state('');
	const countLines = $derived(d ? [{ key: 'cash', label: 'Dinheiro (gaveta)' }, ...d.methods.filter((m) => m.kind !== 'cash').map((m) => ({ key: m.id, label: m.name }))] : []);
	function openClose() {
		counts = Object.fromEntries(countLines.map((l) => [l.key, 0]));
		notes = '';
		closeErr = '';
		insp = 'close';
	}
	async function doClose() {
		if (!d) return;
		busy = true;
		closeErr = '';
		try {
			const r = await post<CashDetail>(`/cash/sessions/${d.session.id}/close`, {
				counted: Object.entries(counts).map(([key, counted_cents]) => ({ key, counted_cents })),
				notes
			});
			detail = r;
			insp = 'result';
			cur = { detail: null, require_open_cash: cur?.require_open_cash ?? false };
			loadHistory();
		} catch (e) {
			closeErr = e instanceof ApiError ? e.message : 'Não foi possível fechar o caixa.';
		} finally {
			busy = false;
		}
	}

	async function openDetail(s: CashSession) {
		detail = await get<CashDetail>(`/cash/sessions/${s.id}`).catch(() => null);
		if (detail) insp = 'detail';
	}
	async function act(path: string, ok: string) {
		if (!detail) return;
		busy = true;
		try {
			detail = await post<CashDetail>(`/cash/sessions/${detail.session.id}/${path}`, {});
			toasts.show(ok);
			load();
		} catch (e) {
			toasts.error(e instanceof ApiError ? e.message : e);
		} finally {
			busy = false;
		}
	}
	const diffTxt = (c: number) => (c === 0 ? 'Sem diferença' : c < 0 ? `Falta ${brl(-c)}` : `Sobra ${brl(c)}`);
</script>

<Page title="Caixa" subtitle={d ? `Aberto às ${timeBR(d.session.opened_at)} por ${d.session.operator_name}` : 'Caixa fechado'}>
	{#snippet actions()}
		<span class="sp"></span>
		{#if devices.printer}<button class="btn" onclick={drawer}><Icon name="cash" />Abrir gaveta</button>{/if}
		{#if d && session.can('cash', 'create')}
			<button class="btn" onclick={() => openMove('supply')}><Icon name="down" />Suprimento</button>
			<button class="btn" onclick={() => openMove('bleed')}><Icon name="up" />Sangria</button>
			<button class="btn pri" onclick={openClose}><Icon name="lock" />Fechar caixa</button>
		{/if}
	{/snippet}

	{#if failed}
		<Empty text="Não foi possível carregar o caixa. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !cur}
		<div class="skeleton" style="height:200px"></div>
	{:else if !d}
		{#if session.can('cash', 'create')}
			<div class="card pass" style="max-width:520px">
				<div class="pass-top"><span class="cap">Abrir caixa</span><span class="tag"><i style="background:var(--st-canc)"></i>Fechado</span></div>
				<form class="stack" onsubmit={(e) => { e.preventDefault(); openCash(); }}>
					<Field label="Gaveta" id="op-a">
						<select id="op-a" class="inp" bind:value={openForm.account}>
							{#each accounts.filter((a) => a.kind === 'cash' && a.active) as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
						</select>
					</Field>
					<Field label="Fundo de troco contado (R$)" id="op-v" help="Conte o dinheiro da gaveta antes de começar."><Money id="op-v" bind:value={openForm.opening} /></Field>
					{#if openErr}<div class="banner err" role="alert">{openErr}</div>{/if}
					<div><button class="btn pri lg" disabled={busy || !openForm.account}><Icon name="check" />Abrir caixa</button></div>
				</form>
				{#if cur.require_open_cash}<p class="help">Este salão só recebe nas comandas com o caixa aberto.</p>{/if}
			</div>
		{:else}
			<Empty text="Você pode consultar os caixas, mas não abrir um." />
		{/if}
	{:else}
		<div class="kpis">
			<div class="kpi"><span class="cap">Fundo de troco</span><span class="v">{brl(d.session.opening_cents)}</span><small>{d.session.account_name}</small></div>
			{#if d.blind}
				<div class="kpi" style="grid-column:span 2"><span class="cap">Fechamento cego</span><small style="font-size:14px;color:var(--text)">O esperado aparece depois que você informar o que contou. Assim a conferência é de verdade.</small></div>
			{:else}
				<div class="kpi"><span class="cap">Esperado na gaveta</span><span class="v">{brl(d.expected_cash_cents)}</span><small>Fundo + dinheiro recebido + suprimentos − sangrias</small></div>
				<div class="kpi"><span class="cap">Recebido no caixa</span><span class="v">{brl(d.flows.reduce((s, f) => s + f.in_cents, 0))}</span><small>{d.flows.reduce((s, f) => s + f.count, 0)} movimentos</small></div>
			{/if}
		</div>
		{#if !d.blind && d.flows.length}
			<div class="lh">Por forma de pagamento</div>
			<table class="tbl" style="margin-bottom:20px">
				<thead><tr><th>Forma</th><th class="num">Entradas</th><th class="num">Saídas</th><th class="num">Suprimentos</th><th class="num">Sangrias</th></tr></thead>
				<tbody>
					{#each d.flows as f (f.key)}
						<tr style="cursor:default"><td>{f.label}</td><td class="num">{brl(f.in_cents)}</td><td class="num">{brl(f.out_cents)}</td><td class="num">{brl(f.supplies_cents)}</td><td class="num">{brl(f.bleeds_cents)}</td></tr>
					{/each}
				</tbody>
			</table>
		{/if}
		<div class="lh">{d.blind ? 'Movimentos da gaveta' : 'Movimentos'}</div>
		{#if d.entries.length}
			<div class="list card" style="margin-bottom:20px">
				{#each d.entries as e (e.id)}
					<div class="li">
						<div class="grow">{e.description}<small>{timeBR(e.created_at)}{e.method_name ? ` · ${e.method_name}` : ''}{e.created_by_name ? ` · ${e.created_by_name}` : ''}</small></div>
						<span class="v money" class:neg={e.direction === 'out'}>{e.direction === 'out' ? '− ' : ''}{brl(e.gross_cents)}</span>
					</div>
				{/each}
			</div>
		{:else}
			<div class="empty card" style="margin-bottom:20px">Nenhum movimento ainda. Recebimentos das comandas entram aqui automaticamente.</div>
		{/if}
	{/if}

	{#if history}
		<div class="fin-bar" style="margin-top:12px">
			<div class="lh" style="margin:0">Caixas anteriores</div>
			<span class="sp" style="flex:1"></span>
			<Seg label="Filtro" bind:value={filter} options={[['all', 'Todos'], ['diff', 'Com quebra ou sobra']]} />
			<input type="date" class="inp" bind:value={from} aria-label="Desde" />
		</div>
		{@const closed = history.filter((s) => s.status === 'closed' || s.id !== d?.session.id)}
		{#if closed.length}
			<table class="tbl">
				<thead><tr><th>Abertura</th>{#if canSeeAll}<th>Operador</th>{/if}<th class="opt">Fechamento</th><th class="num">Diferença</th><th>Situação</th></tr></thead>
				<tbody>
					{#each closed as s (s.id)}
						<tr onclick={() => openDetail(s)}>
							<td>{dateBR(s.opened_at)} {timeBR(s.opened_at)}</td>
							{#if canSeeAll}<td>{s.operator_name}</td>{/if}
							<td class="opt">{s.closed_at ? `${dateBR(s.closed_at)} ${timeBR(s.closed_at)}` : '—'}</td>
							<td class="num diff" class:neg={s.diff_cents < 0} class:pos={s.diff_cents > 0}>{s.status === 'closed' ? diffTxt(s.diff_cents) : '—'}</td>
							<td>
								{#if s.status === 'open'}<span class="tag"><i style="background:var(--st-agu)"></i>Aberto</span>
								{:else if s.checked_at}<span class="tag"><i style="background:var(--st-fat)"></i>Conferido</span>
								{:else}<span class="tag"><i style="background:var(--st-nc)"></i>Aguardando conferência</span>{/if}
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		{:else}
			<Empty text={filter === 'diff' ? 'Nenhum caixa com diferença no período.' : 'Nenhum caixa fechado no período.'} />
		{/if}
	{/if}
</Page>

<Inspector open={insp === 'move'} title={mv.kind === 'supply' ? 'Suprimento' : 'Sangria'} subtitle={mv.kind === 'supply' ? 'Dinheiro que entra na gaveta' : 'Dinheiro que sai da gaveta'} onclose={() => (insp = null)}>
	{#if insp === 'move'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); doMove(); }}>
			<Field label="Valor (R$)" id="mv-v"><Money id="mv-v" bind:value={mv.amount} /></Field>
			<Field label="Motivo" id="mv-r"><input id="mv-r" class="inp" bind:value={mv.reason} placeholder={mv.kind === 'supply' ? 'Ex.: Troco do cofre' : 'Ex.: Depósito no banco'} /></Field>
			<Field label={mv.kind === 'supply' ? 'Veio de' : 'Vai para'} id="mv-o" help="Opcional. Escolher uma conta registra a transferência e o saldo dela muda junto.">
				<select id="mv-o" class="inp" bind:value={mv.other}>
					<option value="">Nenhuma conta</option>
					{#each accounts.filter((a) => a.active && a.id !== d?.session.account_id) as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
				</select>
			</Field>
			{#if mvErr}<div class="banner err" role="alert">{mvErr}</div>{/if}
			<div><button class="btn pri" disabled={busy || !mv.amount || !mv.reason.trim()}>Registrar</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'close'} title="Fechar caixa" subtitle="Conte e informe o valor de cada forma" onclose={() => (insp = null)}>
	{#if insp === 'close'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); doClose(); }}>
			<p class="help">Dinheiro: conte a gaveta inteira, com o fundo de troco. Cartões e Pix: some os comprovantes do dia.</p>
			<div class="count">
				{#each countLines as l (l.key)}
					<label for="ct-{l.key}">{l.label}</label>
					<Money id="ct-{l.key}" bind:value={counts[l.key]!} />
				{/each}
			</div>
			<Field label="Observação" id="ct-n"><input id="ct-n" class="inp" bind:value={notes} placeholder="Ex.: troco dado a mais na comanda 1043" /></Field>
			{#if closeErr}<div class="banner err" role="alert">{closeErr}</div>{/if}
			<div><button class="btn pri" disabled={busy}><Icon name="lock" />Fechar e ver resultado</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'result' || insp === 'detail'} title={insp === 'result' ? 'Caixa fechado' : 'Caixa'} subtitle={detail ? `${detail.session.operator_name} · ${dateBR(detail.session.opened_at)}` : ''} onclose={() => (insp = null)}>
	{#if detail && (insp === 'result' || insp === 'detail')}
		{@const s = detail.session}
		{#if s.status === 'closed'}
			<div class="total diff" style="font-size:32px" class:neg={s.diff_cents < 0} class:pos={s.diff_cents > 0}>{diffTxt(s.diff_cents)}</div>
			<table class="tbl" style="margin-top:12px">
				<thead><tr><th>Forma</th><th class="num">Esperado</th><th class="num">Contado</th><th class="num">Diferença</th></tr></thead>
				<tbody>
					{#each s.lines as l (l.key)}
						<tr style="cursor:default">
							<td>{l.label}</td><td class="num">{brl(l.expected_cents)}</td><td class="num">{brl(l.counted_cents)}</td>
							<td class="num diff" class:neg={l.diff_cents < 0} class:pos={l.diff_cents > 0}>{l.diff_cents ? brl(l.diff_cents) : '—'}</td>
						</tr>
					{/each}
				</tbody>
			</table>
			{#if s.notes}<div class="note" style="margin-top:12px">{s.notes}</div>{/if}
		{:else}
			<p class="help">Caixa ainda aberto.</p>
		{/if}
		<div class="list card" style="margin-top:12px">
			<div class="li"><div class="grow">Abertura</div><span class="v">{timeBR(s.opened_at)} · troco {brl(s.opening_cents)}</span></div>
			{#if s.closed_at}<div class="li"><div class="grow">Fechamento</div><span class="v">{dateBR(s.closed_at)} {timeBR(s.closed_at)}{s.closed_by_name ? ` · ${s.closed_by_name}` : ''}</span></div>{/if}
			{#if s.checked_at}<div class="li"><div class="grow">Conferido</div><span class="v">{dateBR(s.checked_at)} · {s.checked_by_name}</span></div>{/if}
		</div>
		{#if detail.entries.length}
			<details class="why" style="margin-top:12px">
				<summary><Icon name="r" class="chev" />Movimentos<span class="sec" style="margin-left:auto">{detail.entries.length}</span></summary>
				<div class="why-b">
					<table><tbody>
						{#each detail.entries as e (e.id)}
							<tr><td>{e.description}<br /><span class="sec">{timeBR(e.created_at)}{e.method_name ? ` · ${e.method_name}` : ''}</span></td><td class:neg={e.direction === 'out'}>{e.direction === 'out' ? '− ' : ''}{brl(e.gross_cents)}</td></tr>
						{/each}
					</tbody></table>
				</div>
			</details>
		{/if}
		{#if session.can('cash', 'special') && s.status === 'closed'}
			<div class="row-flex" style="margin-top:16px">
				{#if !s.checked_at}<button class="btn pri" disabled={busy} onclick={() => act('check', 'Caixa conferido')}><Icon name="shield" />Conferir</button>{/if}
				<button class="btn" disabled={busy} onclick={() => act('reopen', 'Caixa reaberto')}><Icon name="undo" />Reabrir</button>
			</div>
		{/if}
	{/if}
</Inspector>
