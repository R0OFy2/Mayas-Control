<script lang="ts">
	// Importar XML da NF-e (ES-05): lê a nota, sugere o produto de cada item
	// (código já usado com esse fornecedor ou código de barras), pede o fator
	// de conversão e cria a compra em rascunho com lotes, frete e parcelas.
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { NfePreview, PurchaseDetail, StockPosition } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, measureQty, parseQty, qty } from '#lib/format.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Icon from '#lib/ui/Icon.svelte';

	let { open = $bindable(false), unit, onimported }: { open: boolean; unit: string; onimported: (d: PurchaseDetail) => void } = $props();

	let xml = $state('');
	let fileName = $state('');
	let pv = $state<NfePreview | null>(null);
	let map = $state<{ line: NfePreview['lines'][number]; product: string; factor: string }[]>([]);
	let products = $state<StockPosition[]>([]);
	let updateCost = $state(true);
	let err = $state('');
	let busy = $state(false);

	$effect(() => {
		if (open) {
			xml = '';
			fileName = '';
			pv = null;
			err = '';
			updateCost = true;
			get<StockPosition[]>('/stock/positions').then((p) => (products = p)).catch(() => {});
		}
	});

	async function pickFile(e: Event) {
		const f = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!f) return;
		if (f.size > 2_000_000) {
			err = 'Arquivo grande demais (até 2 MB).';
			return;
		}
		fileName = f.name;
		xml = await f.text();
		await preview();
	}
	async function preview() {
		busy = true;
		err = '';
		pv = null;
		try {
			pv = await post<NfePreview>('/stock/nfe/preview', { xml });
			map = pv.lines.map((l) => ({ line: l, product: l.product_id ?? '', factor: qty(l.factor_milli) }));
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível ler o arquivo.';
		} finally {
			busy = false;
		}
	}
	const prod = (id: string) => products.find((p) => p.product_id === id);
	const missing = $derived(map.filter((m) => !m.product).length);

	async function doImport() {
		if (!pv) return;
		busy = true;
		err = '';
		try {
			const d = await post<PurchaseDetail>('/stock/nfe/import', {
				xml, unit_id: unit || null, update_cost: updateCost,
				items: map.map((m) => ({ index: m.line.index, product_id: m.product, factor_milli: parseQty(m.factor) ?? 1000 }))
			});
			toasts.show(`Nota ${pv.nfe.number} importada: compra nº ${d.number} em rascunho`);
			open = false;
			onimported(d);
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível importar.';
		} finally {
			busy = false;
		}
	}
	const MATCH: Record<string, string> = { code: 'Associado antes', barcode: 'Pelo código de barras' };
</script>

<Inspector {open} title="Importar XML da NF-e" subtitle={pv ? `Nota ${pv.nfe.number}, série ${pv.nfe.series}` : 'Entrada pelo arquivo da nota do fornecedor'} onclose={() => (open = false)}>
	{#if open}
		<div class="stack">
			<Field label="Arquivo XML" id="nfe-f" help={fileName || 'O fornecedor envia por e-mail junto com o DANFE.'}>
				<input id="nfe-f" class="inp" type="file" accept=".xml,text/xml,application/xml" onchange={pickFile} />
			</Field>
			{#if busy && !pv}<div class="skeleton" style="height:120px"></div>{/if}
			{#if pv}
				{@const n = pv.nfe}
				{#if pv.duplicate_purchase}
					<div class="banner warn" role="alert"><Icon name="alert" />Esta nota já entrou na compra nº {pv.duplicate_purchase}. Cancele aquela compra para importar de novo.</div>
				{/if}
				<div class="list card">
					<div class="li"><div class="grow">Fornecedor<small>{n.supplier_document}</small></div><span class="v">{pv.supplier_name ?? (n.supplier_trade_name || n.supplier_name)}{#if !pv.supplier_id}<small class="sec" style="display:block">será cadastrado</small>{/if}</span></div>
					<div class="li"><div class="grow">Emissão</div><span class="v">{dateBR(n.issued_on)}</span></div>
					<div class="li"><div class="grow">Produtos</div><span class="v money">{brl(n.items_cents)}</span></div>
					{#if n.freight_cents}<div class="li"><div class="grow">Frete</div><span class="v money">{brl(n.freight_cents)}</span></div>{/if}
					{#if n.other_cents}<div class="li"><div class="grow">Impostos e despesas</div><span class="v money">{brl(n.other_cents)}</span></div>{/if}
					{#if n.discount_cents}<div class="li"><div class="grow">Desconto</div><span class="v money">−{brl(n.discount_cents)}</span></div>{/if}
					<div class="li"><div class="grow"><b>Total da nota</b></div><span class="v money"><b>{brl(n.total_cents)}</b></span></div>
					{#each n.dues as d, k (k)}<div class="li"><div class="grow">Parcela {d.number || k + 1}<small>vence {dateBR(d.due_on)}</small></div><span class="v money">{brl(d.amount_cents)}</span></div>{/each}
				</div>

				<div class="lh" style="margin:0">Itens da nota ({pv.lines.length})</div>
				{#each map as m, i (m.line.index)}
					{@const l = m.line}
					{@const p = prod(m.product)}
					{@const f = parseQty(m.factor) ?? 0}
					<div class="card" style="padding:10px 12px;display:grid;gap:8px">
						<div>
							<b>{l.name}</b>
							<div class="sec" style="font-size:12px">Cód. {l.code}{l.ean ? ` · EAN ${l.ean}` : ''} · {qty(l.qty_milli)} {l.unit} × {brl(l.unit_price_cents)} = {brl(l.total_cents)}{l.lots.length ? ` · lote ${l.lots.map((x) => x.lot).join(', ')}` : ''}</div>
						</div>
						<div style="display:grid;grid-template-columns:2fr 1fr;gap:8px">
							<Field label="Produto no sistema" id="nfe-p{i}" help={l.matched_by && m.product === l.product_id ? MATCH[l.matched_by] : ''}>
								<select id="nfe-p{i}" class="inp" bind:value={m.product}>
									<option value="">Escolha o produto</option>
									{#each products as o (o.product_id)}<option value={o.product_id}>{o.name}{o.brand_name ? ` · ${o.brand_name}` : ''}</option>{/each}
								</select>
							</Field>
							<Field label="Embalagens por {l.unit}" id="nfe-x{i}">
								<input id="nfe-x{i}" class="inp" inputmode="decimal" bind:value={m.factor} />
							</Field>
						</div>
						{#if p}
							<small class="sec">Entram {qty(Math.round((l.qty_milli * f) / 1000))} {Math.round((l.qty_milli * f) / 1000) === 1000 ? 'embalagem' : 'embalagens'} de {p.name}{p.measure !== 'un' ? ` (${measureQty(Math.round((((l.qty_milli * f) / 1000) * p.content_milli) / 1000), p.measure)})` : ''}.</small>
						{/if}
					</div>
				{/each}
				<label class="row-flex"><input type="checkbox" bind:checked={updateCost} />Atualizar o custo dos produtos ao receber</label>
				<p class="help" style="margin:0">Em “Embalagens por”, diga quantas embalagens do produto vêm em cada unidade da nota (ex.: caixa com 6 frascos = 6). A compra fica em rascunho para você conferir. Ao receber, as parcelas da nota já vêm preenchidas nas contas a pagar. A associação de cada código fica salva para a próxima nota deste fornecedor.</p>
			{/if}
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			{#if pv}
				<div><button class="btn pri" disabled={busy || !!missing || !!pv.duplicate_purchase} onclick={doImport}>{missing ? `Associe ${missing} ${missing === 1 ? 'item' : 'itens'}` : 'Criar compra'}</button></div>
			{/if}
		</div>
	{/if}
</Inspector>
