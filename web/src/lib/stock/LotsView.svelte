<script lang="ts">
	// Validades (ES-02): saldo por lote, do que vence primeiro ao último.
	// As saídas já usam o lote que vence antes e bloqueiam o vencido; aqui a
	// equipe vê o que está para vencer e dá baixa do vencido como perda.
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type { StockLot } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateBR, downloadCsv, measureQty } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';

	let { unit, q }: { unit: string; q: string } = $props();
	type Only = 'alert' | 'expired' | 'all';
	let only = $state<Only>('alert');
	let lots = $state<StockLot[] | null>(null);
	let failed = $state(false);
	const canEdit = $derived(session.can('stock', 'edit'));
	const canCost = $derived(session.can('stock', 'view_all'));

	async function load() {
		try {
			lots = await get<StockLot[]>(`/stock/lots${qs({ unit_id: unit || null })}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void unit;
		load();
	});

	const expired = $derived((lots ?? []).filter((l) => l.state === 'expired'));
	const soon = $derived((lots ?? []).filter((l) => l.state === 'soon'));
	const shown = $derived.by(() => {
		const t = q.trim().toLowerCase();
		return (lots ?? [])
			.filter((l) => (only === 'all' ? true : only === 'expired' ? l.state === 'expired' : l.state === 'expired' || l.state === 'soon'))
			.filter((l) => !t || l.product_name.toLowerCase().includes(t) || l.lot.toLowerCase().includes(t));
	});

	function when(l: StockLot) {
		if (l.days === null) return 'Sem validade';
		if (l.days < 0) return `Venceu há ${-l.days} ${l.days === -1 ? 'dia' : 'dias'}`;
		if (l.days === 0) return 'Vence hoje';
		return `Vence em ${l.days} ${l.days === 1 ? 'dia' : 'dias'}`;
	}
	const COLOR = { expired: 'var(--danger)', soon: 'var(--st-agu)', ok: 'var(--st-fat)' } as const;

	let busy = $state('');
	async function writeOff(l: StockLot) {
		const what = `${measureQty(l.qty_milli, l.measure)} de ${l.product_name}${l.lot ? `, lote ${l.lot}` : ''}`;
		const notes = await dialog.reason(`Dar baixa em ${what}?`, 'Sai do estoque como perda e entra no relatório de perdas. Diga o motivo.', 'Dar baixa');
		if (notes === null) return;
		busy = `${l.unit_id}${l.product_id}${l.lot}${l.expires_on}`;
		try {
			await post('/stock/adjustments', {
				unit_id: l.unit_id, product_id: l.product_id, mode: 'loss', qty_milli: l.qty_milli, notes: notes || 'Vencido', lot: l.lot, expires_on: l.expires_on
			});
			toasts.show(`Baixa registrada: ${what}`);
			await load();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = '';
		}
	}

	export function exportCsv() {
		downloadCsv('validades.csv', [
			['Produto', 'Unidade', 'Lote', 'Validade', 'Saldo', 'Medida', 'Valor', 'Situação'],
			...shown.map((l) => [l.product_name, l.unit_name, l.lot, l.expires_on ?? '', (l.qty_milli / 1000).toFixed(3), l.measure, (l.value_cents / 100).toFixed(2), when(l)])
		]);
	}
</script>

{#if failed}
	<Empty text="Não foi possível carregar as validades. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else}
	<div class="fin-bar">
		<Seg label="Mostrar" bind:value={only} options={[['alert', `Vencidos e a vencer${lots ? ` (${expired.length + soon.length})` : ''}`], ['expired', `Vencidos${expired.length ? ` (${expired.length})` : ''}`], ['all', 'Todos os lotes']]} />
		<span class="sp"></span>
		<button class="btn" onclick={exportCsv} disabled={!shown.length}><Icon name="down" />Exportar</button>
	</div>
	{#if !lots}
		<div class="skeleton" style="height:240px"></div>
	{:else if !shown.length}
		<Empty text={only === 'all' ? 'Nenhum lote com saldo. Informe lote e validade ao lançar as compras para acompanhar aqui.' : only === 'expired' ? 'Nenhum lote vencido com saldo.' : 'Nada vencido ou vencendo nos próximos 30 dias.'} />
	{:else}
		<table class="tbl">
			<thead><tr><th>Produto</th><th>Lote</th><th>Validade</th><th class="num">Saldo</th>{#if canCost}<th class="num opt">Valor</th>{/if}<th></th></tr></thead>
			<tbody>
				{#each shown as l (`${l.unit_id}${l.product_id}${l.lot}${l.expires_on}`)}
					<tr>
						<td>{l.product_name}{#if l.unit_name && (session.me?.units.length ?? 0) > 1}<div class="sec" style="font-size:12px">{l.unit_name}</div>{/if}</td>
						<td>{l.lot || '—'}</td>
						<td>
							{l.expires_on ? dateBR(l.expires_on) : '—'}
							{#if l.state}<div style="margin-top:2px"><span class="tag"><i style="background:{COLOR[l.state]}"></i>{when(l)}</span></div>{/if}
						</td>
						<td class="num">{measureQty(l.qty_milli, l.measure)}</td>
						{#if canCost}<td class="num money opt">{brl(l.value_cents)}</td>{/if}
						<td style="text-align:right">
							{#if canEdit && l.state === 'expired'}
								<button class="btn sm" disabled={busy === `${l.unit_id}${l.product_id}${l.lot}${l.expires_on}`} onclick={() => writeOff(l)}><Icon name="ban" />Dar baixa</button>
							{/if}
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
	<p class="help" style="margin-top:12px">Vendas, serviços e pedidos tiram primeiro do lote que vence antes. Lote vencido não sai em venda nem em serviço: dê baixa como perda. O sistema avisa quem cuida do estoque 30 dias antes de vencer.</p>
{/if}
