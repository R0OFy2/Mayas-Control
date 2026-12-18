<script lang="ts">
	// Inventário por contagem (ES-06): abre a contagem da unidade, a equipe
	// conta pelo celular (busca ou leitor de código de barras), diz o motivo
	// de cada diferença e o gestor encerra: as diferenças viram ajuste/perda.
	import { ApiError, get, post, put } from '#lib/api/client.ts';
	import type { CountLine, InventoryCount, InventoryDetail } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateTimeBR, measureQty, parseQty, qty } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';

	let { unit, onchanged }: { unit: string; onchanged?: () => void } = $props();
	const canEdit = $derived(session.can('stock', 'edit'));
	const canClose = $derived(session.can('stock', 'special'));
	const canCost = $derived(session.can('stock', 'view_all'));

	let counts = $state<InventoryCount[] | null>(null);
	let cur = $state<InventoryDetail | null>(null);
	let failed = $state(false);
	async function load() {
		try {
			counts = await get<InventoryCount[]>('/stock/inventories');
			failed = false;
			const open = counts.find((c) => c.status === 'open' && (!unit || c.unit_id === unit));
			if (open && !cur) await openCount(open.id);
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void unit;
		cur = null;
		load();
	});

	type Draft = { text: string; reason: string; notes: string; err: string; saving: boolean };
	let drafts = $state<Record<string, Draft>>({});
	async function openCount(id: string) {
		cur = await get<InventoryDetail>(`/stock/inventories/${id}`);
		drafts = Object.fromEntries(cur.lines.map((l) => [l.product_id, fromLine(l)]));
	}
	const fromLine = (l: CountLine): Draft => ({ text: l.counted_milli === null ? '' : qty(l.counted_milli), reason: l.reason ?? '', notes: l.reason_notes ?? '', err: '', saving: false });
	const expected = (l: CountLine) => l.expected_milli ?? l.stock_milli;

	let starting = $state(false);
	async function start() {
		starting = true;
		try {
			const d = await post<InventoryDetail>('/stock/inventories', { unit_id: unit || null, notes: '' });
			toasts.show(`Contagem nº ${d.number} aberta`);
			cur = d;
			drafts = Object.fromEntries(d.lines.map((l) => [l.product_id, fromLine(l)]));
			counts = await get<InventoryCount[]>('/stock/inventories');
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			starting = false;
		}
	}

	// Salva a linha quando a contagem bate, ou quando a diferença já tem motivo.
	async function save(l: CountLine, force = false) {
		if (!cur) return;
		const d = drafts[l.product_id];
		if (!d) return;
		const text = d.text.trim();
		const n = text === '' ? null : parseQty(text);
		if (text !== '' && (n === null || n < 0)) {
			d.err = 'Quantidade inválida.';
			return;
		}
		const diff = n !== null && n !== expected(l);
		if (diff && !d.reason && !force) {
			d.err = '';
			return; // espera o motivo
		}
		if (diff && d.reason === 'other' && !d.notes.trim()) {
			d.err = 'Descreva o motivo.';
			return;
		}
		d.saving = true;
		d.err = '';
		try {
			const r = await put<{ line: CountLine; count: InventoryCount }>(`/stock/inventories/${cur.id}/items/${l.product_id}`, {
				counted_milli: n, reason: diff ? d.reason : null, reason_notes: diff ? d.notes : ''
			});
			const ix = cur.lines.findIndex((x) => x.product_id === l.product_id);
			if (ix >= 0) cur.lines[ix] = r.line;
			Object.assign(cur, r.count);
		} catch (x) {
			d.err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		} finally {
			d.saving = false;
		}
	}

	// ---- busca / leitor ----
	let find = $state('');
	let only = $state<'' | 'todo' | 'diff'>('');
	const shown = $derived.by(() => {
		if (!cur) return [];
		const t = find.trim().toLowerCase();
		return cur.lines.filter((l) => {
			if (only === 'todo' && l.counted_milli !== null) return false;
			if (only === 'diff' && (l.counted_milli === null || l.counted_milli === expected(l))) return false;
			return !t || l.name.toLowerCase().includes(t) || (l.brand_name ?? '').toLowerCase().includes(t) || l.barcode === t;
		});
	});
	function onScan(e: KeyboardEvent) {
		if (e.key !== 'Enter' || !cur) return;
		e.preventDefault();
		const t = find.trim();
		const hit = cur.lines.find((l) => l.barcode === t) ?? (shown.length === 1 ? shown[0] : null);
		if (!hit) return;
		const el = document.getElementById(`ct-${hit.product_id}`) as HTMLInputElement | null;
		el?.focus();
		el?.select();
	}
	const todo = $derived(cur ? cur.lines.filter((l) => l.counted_milli === null).length : 0);

	let closing = $state(false);
	async function close() {
		if (!cur) return;
		const pend = todo ? ` ${todo} ${todo === 1 ? 'produto não foi contado e fica' : 'produtos não foram contados e ficam'} como estão.` : '';
		const money = canCost && cur.difference_cents ? ` Diferença em valor: ${brl(cur.difference_cents)}.` : '';
		if (!(await dialog.confirm(`Encerrar a contagem nº ${cur.number}?`, `${cur.differences} ${cur.differences === 1 ? 'diferença vira ajuste' : 'diferenças viram ajustes'} no estoque (perdas e vencidos entram como perda).${money}${pend}`, 'Encerrar e ajustar', false))) return;
		closing = true;
		try {
			cur = await post<InventoryDetail>(`/stock/inventories/${cur.id}/close`, {});
			toasts.show(`Contagem nº ${cur.number} encerrada`);
			counts = await get<InventoryCount[]>('/stock/inventories');
			onchanged?.();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			closing = false;
		}
	}
	async function cancel() {
		if (!cur) return;
		if (!(await dialog.confirm(`Descartar a contagem nº ${cur.number}?`, 'O que foi contado é descartado e o estoque não muda.', 'Descartar'))) return;
		try {
			await post(`/stock/inventories/${cur.id}/cancel`, {});
			toasts.show('Contagem descartada');
			cur = null;
			counts = await get<InventoryCount[]>('/stock/inventories');
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		}
	}
	const STL: Record<string, string> = { open: 'Em contagem', closed: 'Encerrada', cancelled: 'Descartada' };
	const STC: Record<string, string> = { open: 'var(--st-agu)', closed: 'var(--st-fat)', cancelled: 'var(--st-canc)' };
</script>

{#if failed}
	<Empty text="Não foi possível carregar o inventário. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !counts}
	<div class="skeleton" style="height:240px"></div>
{:else if cur}
	{@const c = cur}
	<div class="inv-head card">
		<div class="grow">
			<b>Contagem nº {c.number}</b> · {c.unit_name}
			<div class="sec" style="font-size:13px">
				{STL[c.status]} · aberta {dateTimeBR(c.created_at)}{c.started_by_name ? ` por ${c.started_by_name}` : ''}
				{#if c.status === 'closed'} · encerrada {dateTimeBR(c.closed_at)}{c.closed_by_name ? ` por ${c.closed_by_name}` : ''}{/if}
			</div>
		</div>
		<div class="inv-kpi"><b>{c.counted}</b><span>de {c.lines.length} contados</span></div>
		<div class="inv-kpi"><b>{c.differences}</b><span>diferenças</span></div>
		{#if canCost}<div class="inv-kpi"><b class:neg={c.difference_cents < 0}>{brl(c.difference_cents)}</b><span>em valor</span></div>{/if}
		<div class="row-flex">
			{#if c.status === 'open' && canClose}<button class="btn pri" disabled={closing || !c.counted} onclick={close}><Icon name="check" />Encerrar e ajustar</button>{/if}
			{#if c.status === 'open' && canEdit}<button class="btn ghost" onclick={cancel}>Descartar</button>{/if}
			{#if c.status !== 'open'}<button class="btn" onclick={() => (cur = null)}><Icon name="l" />Todas as contagens</button>{/if}
		</div>
	</div>
	<div class="fin-bar">
		<input class="inp grow" type="search" placeholder="Buscar ou ler o código de barras" bind:value={find} onkeydown={onScan} aria-label="Buscar produto ou ler código" autocomplete="off" />
		<Seg label="Mostrar" bind:value={only} options={[['', 'Todos'], ['todo', `Falta contar${todo ? ` (${todo})` : ''}`], ['diff', 'Com diferença']]} />
	</div>
	{#if !shown.length}
		<Empty text={find ? 'Nenhum produto com essa busca.' : only === 'todo' ? 'Todos os produtos foram contados.' : only === 'diff' ? 'Nenhuma diferença até agora.' : 'Nenhum produto ativo para contar.'} />
	{:else}
		<div class="list card">
			{#each shown as l (l.product_id)}
				{@const d = drafts[l.product_id]}
				{@const n = d && d.text.trim() !== '' ? parseQty(d.text) : null}
				{@const diff = n !== null ? n - expected(l) : 0}
				<div class="li inv-line">
					<div class="grow">
						{l.name}
						<small>{l.brand_name ? `${l.brand_name} · ` : ''}sistema: {measureQty(expected(l), l.measure)}{l.counted_by_name ? ` · contado por ${l.counted_by_name}` : ''}</small>
					</div>
					{#if d}
						<div class="inv-in">
							<input id="ct-{l.product_id}" class="inp" inputmode="decimal" placeholder="Contado" aria-label="Quantidade contada de {l.name} ({l.measure})"
								bind:value={d.text} disabled={c.status !== 'open' || !canEdit} onchange={() => save(l)}
								onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); (e.currentTarget as HTMLInputElement).blur(); } }} />
							<span class="sec">{l.measure}</span>
							{#if d.saving}<span class="sec" aria-live="polite">…</span>{:else if l.counted_milli !== null && n === l.counted_milli && (!diff || l.reason)}<span class="pos" aria-label="Salvo"><Icon name="check" /></span>{/if}
						</div>
						{#if diff}
							<div class="inv-why">
								<span class:neg={diff < 0} class:pos={diff > 0}>{diff > 0 ? '+' : '−'}{measureQty(Math.abs(diff), l.measure)}</span>
								<select class="inp" bind:value={d.reason} disabled={c.status !== 'open' || !canEdit} onchange={() => save(l)} aria-label="Motivo da diferença de {l.name}">
									<option value="">Motivo da diferença</option>
									{#each c.reasons as r (r.value)}<option value={r.value}>{r.label}</option>{/each}
								</select>
								{#if d.reason === 'other'}<input class="inp" placeholder="Descreva" bind:value={d.notes} maxlength="200" onchange={() => save(l)} disabled={c.status !== 'open' || !canEdit} aria-label="Descrição do motivo" />{/if}
							</div>
						{/if}
						{#if d.err}<div class="err" role="alert" style="flex-basis:100%">{d.err}</div>{/if}
					{/if}
				</div>
			{/each}
		</div>
	{/if}
	<p class="help" style="margin-top:12px">Conte o que está na prateleira e digite na unidade de consumo (g, ml ou un). Com leitor de código de barras, leia o produto e digite a quantidade. Diferença precisa de motivo. Vendas feitas durante a contagem continuam valendo: o ajuste usa o saldo do momento em que o item foi contado.</p>
{:else}
	<div class="fin-bar">
		<span class="sp"></span>
		{#if canEdit}<button class="btn pri" disabled={starting} onclick={start}><Icon name="list" />Iniciar contagem</button>{/if}
	</div>
	{#if !counts.length}
		<Empty text="Nenhuma contagem feita. Faça o inventário para conferir o estoque do sistema com o que está na prateleira." />
	{:else}
		<table class="tbl">
			<thead><tr><th>Nº</th><th>Aberta em</th><th class="opt">Unidade</th><th class="num">Contados</th><th class="num">Diferenças</th>{#if canCost}<th class="num opt">Valor</th>{/if}<th>Situação</th></tr></thead>
			<tbody>
				{#each counts as c (c.id)}
					<tr onclick={() => openCount(c.id)}>
						<td>{c.number}</td>
						<td>{dateTimeBR(c.created_at)}<div class="sec" style="font-size:12px">{c.started_by_name ?? ''}</div></td>
						<td class="opt">{c.unit_name}</td>
						<td class="num">{c.counted}</td>
						<td class="num">{c.differences}</td>
						{#if canCost}<td class="num money opt" class:neg={c.difference_cents < 0}>{brl(c.difference_cents)}</td>{/if}
						<td><span class="tag"><i style="background:{STC[c.status]}"></i>{STL[c.status]}</span></td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
{/if}

<style>
	.inv-head{display:flex;align-items:center;gap:16px;flex-wrap:wrap;padding:12px 16px;margin-bottom:12px}
	.inv-head .grow{flex:1;min-width:200px}
	.inv-kpi{display:grid;text-align:right}
	.inv-kpi b{font-size:18px;font-variant-numeric:tabular-nums}
	.inv-kpi span{font-size:12px;color:var(--text2)}
	.inv-line{flex-wrap:wrap}
	.inv-line .grow{min-width:180px}
	.inv-in{display:flex;align-items:center;gap:6px}
	.inv-in .inp{width:110px;text-align:right;font-variant-numeric:tabular-nums}
	.inv-why{display:flex;align-items:center;gap:8px;flex-basis:100%;justify-content:flex-end;flex-wrap:wrap}
	.inv-why span{font-variant-numeric:tabular-nums;font-size:13px}
	.inv-why .inp{max-width:220px}
	.err{color:var(--danger);font-size:13px}
</style>
