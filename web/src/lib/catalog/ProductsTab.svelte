<script lang="ts">
	import { get, post, put, del, api, qs, uuid7 } from '#lib/api/client.ts';
	import type { Brand, Category, Product, ImportReport } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, pct, qty, parseQty, downloadCsv } from '#lib/format.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Money from '#lib/ui/Money.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import { parseCsv } from '#lib/clients/csv.ts';
	import { mapCatalogRows } from './import.ts';

	let { categories, brands, reloadMeta }: { categories: Category[]; brands: Brand[]; reloadMeta: () => void } = $props();

	let list = $state<Product[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let q = $state('');
	let cat = $state('');
	let showAll = $state(false);
	let selected = $state<Set<string>>(new Set());
	const form = new FormState();
	const canEdit = $derived(session.can('catalog', 'edit'));
	const cats = $derived(categories.filter((c) => c.kind === 'product'));

	async function load() {
		try {
			list = await get<Product[]>(`/catalog/products${qs({ q, category_id: cat, all: showAll || null })}`);
			failed = false;
		} catch {
			failed = true;
		}
		loaded = true;
	}
	let timer: ReturnType<typeof setTimeout>;
	$effect(() => {
		void q; void cat; void showAll;
		clearTimeout(timer);
		timer = setTimeout(load, q ? 200 : 0);
	});

	let open = $state(false);
	let tab = $state<'dados' | 'fiscal'>('dados');
	let editing = $state<Product | null>(null);
	let f = $state(blank());
	let content = $state('1');
	let minStock = $state('0');
	let brandName = $state('');

	function blank() {
		return {
			category_id: null as string | null, name: '', description: '', sale_price_cents: 0 as number | null, cost_cents: 0 as number | null,
			professional_price_cents: null as number | null, measure: 'un' as Product['measure'], barcode: '', sku: '',
			sellable: true, for_use: false, commission_bp: 0, active: true, fiscal: {} as Record<string, string | number | null | undefined>
		};
	}
	function openNew() {
		editing = null;
		f = blank();
		f.category_id = cat || null;
		content = '1'; minStock = '0'; brandName = '';
		tab = 'dados';
		open = true;
	}
	function openEdit(p: Product) {
		editing = p;
		f = {
			category_id: p.category_id, name: p.name, description: p.description, sale_price_cents: p.sale_price_cents, cost_cents: p.cost_cents,
			professional_price_cents: p.professional_price_cents, measure: p.measure, barcode: p.barcode ?? '', sku: p.sku ?? '',
			sellable: p.sellable, for_use: p.for_use, commission_bp: p.commission_bp, active: p.active, fiscal: { ...p.fiscal }
		};
		content = qty(p.content_milli); minStock = qty(p.min_stock_milli); brandName = p.brand_name ?? '';
		tab = 'dados';
		open = true;
	}
	async function save(e?: Event) {
		e?.preventDefault();
		const body = {
			...f, sale_price_cents: f.sale_price_cents ?? 0, cost_cents: f.cost_cents ?? 0,
			content_milli: parseQty(content) ?? 1000, min_stock_milli: parseQty(minStock) ?? 0,
			barcode: f.barcode.trim() || null, sku: f.sku.trim() || null, brand_name: brandName.trim() || null, brand_id: null
		};
		const r = await form.run(
			() => (editing ? put<Product>(`/catalog/products/${editing.id}`, { ...body, version: editing.version }) : post<Product>('/catalog/products', { ...body, id: uuid7() })),
			editing ? 'Produto salvo' : 'Produto cadastrado'
		);
		if (r) { open = false; await load(); reloadMeta(); }
		else if (form.errors.ncm || form.errors.cfop || form.errors.cest || form.errors.approx_tax_bp) tab = 'fiscal';
	}
	async function remove() {
		if (!editing) return;
		if (!(await dialog.confirm(`Excluir ${editing.name}?`, 'O produto sai do catálogo. Movimentos de estoque e vendas continuam no histórico.', 'Excluir'))) return;
		const r = await form.run(() => del(`/catalog/products/${editing!.id}`), 'Produto excluído');
		if (r !== undefined) { open = false; load(); }
	}
	let photoInput = $state<HTMLInputElement>();
	async function photo(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!file || !editing) return;
		const fd = new FormData();
		fd.append('file', file);
		const r = await form.run(() => api<Product>(`/catalog/products/${editing!.id}/photo`, { method: 'POST', body: fd }), 'Foto enviada');
		if (r) { editing = r; load(); }
	}
	const unitCost = $derived.by(() => {
		const c = parseQty(content);
		if (!c || !f.cost_cents || f.measure === 'un') return '';
		const per = f.measure === 'g' ? 'g' : 'ml';
		return `${brl(Math.round((f.cost_cents * 1000) / c))} por ${per}`;
	});

	function toggle(id: string) {
		const s = new Set(selected);
		if (s.has(id)) s.delete(id); else s.add(id);
		selected = s;
	}
	let bulkCat = $state('');
	let bulkPct = $state('');
	async function bulk(extra: Record<string, unknown>, msg: string) {
		const r = await form.run(() => post<{ updated: number }>('/catalog/products/bulk', { ids: [...selected], ...extra }));
		if (r) { toasts.show(`${msg}: ${r.updated} produto(s)`); selected = new Set(); load(); reloadMeta(); }
	}

	let fileInput = $state<HTMLInputElement>();
	let importing = $state<{ rows: ReturnType<typeof mapCatalogRows>; report: ImportReport } | null>(null);
	async function pickFile(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!file) return;
		const rows = mapCatalogRows(parseCsv(await file.text()));
		if (fileInput) fileInput.value = '';
		if (!rows.length) { toasts.error('Não encontrei a coluna Nome na planilha.'); return; }
		const report = await form.run(() => post<ImportReport>('/catalog/import', { kind: 'products', rows, dry_run: true }));
		if (report) importing = { rows, report };
	}
	async function confirmImport() {
		if (!importing) return;
		const r = await form.run(() => post<ImportReport>('/catalog/import', { kind: 'products', rows: importing!.rows }));
		if (r) { toasts.show(`${r.created} produtos importados`); importing = null; load(); reloadMeta(); }
	}
	function exportCsv() {
		downloadCsv('produtos.csv', [
			['Nome', 'Marca', 'Preço de venda', 'Custo', 'Unidade', 'Conteúdo', 'Estoque mínimo', 'Código de barras'],
			...list.map((p) => [p.name, p.brand_name, (p.sale_price_cents / 100).toFixed(2).replace('.', ','), (p.cost_cents / 100).toFixed(2).replace('.', ','),
				p.measure, qty(p.content_milli), qty(p.min_stock_milli), p.barcode])
		]);
	}
	const use = (p: Product) => (p.sellable && p.for_use ? 'Venda e uso' : p.sellable ? 'Venda' : 'Uso interno');
</script>

<div class="toolbar-list">
	<input class="inp" type="search" placeholder="Nome, marca ou código de barras" aria-label="Buscar produto" bind:value={q} style="max-width:260px" />
	{#if cats.length}
		<select class="inp" aria-label="Categoria" bind:value={cat} style="max-width:190px">
			<option value="">Todas as categorias</option>
			{#each cats as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
		</select>
	{/if}
	<label class="check"><input type="checkbox" bind:checked={showAll} />Mostrar inativos</label>
	<span class="sp"></span>
	{#if session.can('catalog', 'create')}
		<button class="btn" onclick={() => fileInput?.click()}><Icon name="up" />Importar</button>
		<input bind:this={fileInput} type="file" accept=".csv,text/csv" hidden onchange={pickFile} />
	{/if}
	<button class="btn" onclick={exportCsv} disabled={!list.length}><Icon name="down" />Exportar</button>
	{#if session.can('catalog', 'create')}<button class="btn pri" onclick={openNew}><Icon name="plus" />Novo produto</button>{/if}
</div>

{#if selected.size && canEdit}
	<div class="card bulk" role="region" aria-label="Edição em massa">
		<b>{selected.size} selecionado(s)</b>
		<select class="inp" aria-label="Mover para categoria" bind:value={bulkCat} style="max-width:180px">
			<option value="">Mover para…</option><option value="none">Sem categoria</option>
			{#each cats as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
		</select>
		<button class="btn" disabled={!bulkCat} onclick={() => bulk({ category_id: bulkCat === 'none' ? null : bulkCat }, 'Categoria trocada')}>Mover</button>
		<input class="inp" style="width:90px" placeholder="+10%" aria-label="Reajuste de preço em %" bind:value={bulkPct} />
		<button class="btn" disabled={!bulkPct} onclick={() => bulk({ price_change_bp: Math.round(Number(bulkPct.replace('%', '').replace(',', '.')) * 100), round_to_cents: 10 }, 'Preços reajustados')}>Reajustar</button>
		<button class="btn" onclick={() => bulk({ active: false }, 'Desativados')}>Desativar</button>
		<button class="btn ghost" onclick={() => (selected = new Set())}>Limpar</button>
	</div>
{/if}

{#if failed}
	<Empty text="Não foi possível carregar os produtos."><button class="btn" onclick={load}>Tentar de novo</button></Empty>
{:else if loaded && !list.length}
	<Empty text={q || cat ? 'Nenhum produto com esse filtro.' : 'Cadastre os produtos de revenda e os de uso no salão (tintas, oxidantes) para controlar estoque e custo dos serviços.'}>
		{#if !q && session.can('catalog', 'create')}<button class="btn pri" onclick={openNew}>Cadastrar o primeiro</button>{/if}
	</Empty>
{:else}
	<table class="tbl">
		<thead><tr>
			{#if canEdit}<th style="width:36px"><span class="sr">Selecionar</span></th>{/if}
			<th>Produto</th><th>Uso</th><th class="num">Embalagem</th><th class="num">Venda</th>{#if canEdit}<th class="num">Custo</th>{/if}
		</tr></thead>
		<tbody>
			{#each list as p (p.id)}
				<tr onclick={() => openEdit(p)} aria-selected={editing?.id === p.id && open}>
					{#if canEdit}<td onclick={(e) => e.stopPropagation()}><input type="checkbox" aria-label="Selecionar {p.name}" checked={selected.has(p.id)} onchange={() => toggle(p.id)} /></td>{/if}
					<td><b>{p.name}</b>{#if !p.active}<span class="pill" style="margin-left:6px">Inativo</span>{/if}<div class="sec">{p.brand_name ?? ''}{p.barcode ? ` · ${p.barcode}` : ''}</div></td>
					<td class="sec">{use(p)}{p.used_by_services ? ` · ${p.used_by_services} serviço(s)` : ''}</td>
					<td class="num">{qty(p.content_milli)} {p.measure}</td>
					<td class="num">{p.sellable ? brl(p.sale_price_cents) : '—'}</td>
					{#if canEdit}<td class="num">{brl(p.cost_cents)}</td>{/if}
				</tr>
			{/each}
		</tbody>
	</table>
{/if}

<Inspector bind:open title={editing ? editing.name : 'Novo produto'} subtitle={editing?.brand_name ?? 'Revenda ou uso no salão'}>
	{#snippet tabs()}<Seg label="Seções" bind:value={tab} options={[['dados', 'Dados'], ['fiscal', 'Fiscal']]} />{/snippet}
	<form id="fProd" onsubmit={save} style="display:grid;gap:14px" novalidate>
		{#if tab === 'dados'}
			<Field label="Nome" id="p_name" error={form.errors.name}><input class="inp" id="p_name" maxlength="120" bind:value={f.name} /></Field>
			<div class="grid2">
				<Field label="Marca" id="p_brand"><input class="inp" id="p_brand" list="brandopts" bind:value={brandName} /></Field>
				<Field label="Categoria" id="p_cat" error={form.errors.category_id}>
					<select class="inp" id="p_cat" bind:value={f.category_id}><option value={null}>Sem categoria</option>{#each cats as c (c.id)}<option value={c.id}>{c.name}</option>{/each}</select>
				</Field>
			</div>
			<datalist id="brandopts">{#each brands as b (b.id)}<option value={b.name}></option>{/each}</datalist>
			<div class="list">
				<label class="li sw-row"><span class="grow">Vende na comanda</span><input type="checkbox" class="sw" bind:checked={f.sellable} /></label>
				<label class="li sw-row"><span class="grow">Usa nos serviços<small>Consumo interno, baixado pela ficha do serviço</small></span><input type="checkbox" class="sw" bind:checked={f.for_use} /></label>
			</div>
			{#if form.errors.sellable}<span class="err" role="alert">{form.errors.sellable}</span>{/if}
			<div class="grid2">
				{#if f.sellable}<Field label="Preço de venda (R$)" id="p_sale" error={form.errors.sale_price_cents}><Money id="p_sale" bind:value={f.sale_price_cents} /></Field>{/if}
				{#if canEdit}<Field label="Custo da embalagem (R$)" id="p_cost" help={unitCost}><Money id="p_cost" bind:value={f.cost_cents} /></Field>{/if}
			</div>
			{#if f.sellable}
				<div class="grid2">
					<Field label="Preço para profissional (R$)" id="p_pro" help="Quando a profissional compra para uso próprio."><Money id="p_pro" nullable placeholder="" bind:value={f.professional_price_cents} /></Field>
					{#if canEdit}<Field label="Comissão na venda (%)" id="p_com" error={form.errors.commission_bp}>
						<input class="inp" id="p_com" type="number" min="0" max="100" step="0.5" value={f.commission_bp / 100} oninput={(e) => (f.commission_bp = Math.round(Number(e.currentTarget.value) * 100))} /></Field>{/if}
				</div>
			{/if}
			<div class="grid2">
				<Field label="Unidade de consumo" id="p_meas" error={form.errors.measure}>
					<select class="inp" id="p_meas" bind:value={f.measure}><option value="un">Unidade</option><option value="g">Gramas (g)</option><option value="ml">Mililitros (ml)</option></select>
				</Field>
				<Field label="Conteúdo da embalagem" id="p_cont" error={form.errors.content_milli} help={f.measure === 'un' ? 'Unidades por embalagem' : `Em ${f.measure}. Ex.: 60 para um tubo de 60 g`}>
					<input class="inp" id="p_cont" inputmode="decimal" bind:value={content} />
				</Field>
			</div>
			<div class="grid2">
				<Field label="Estoque mínimo ({f.measure})" id="p_min" error={form.errors.min_stock_milli} help="Alerta de reposição."><input class="inp" id="p_min" inputmode="decimal" bind:value={minStock} /></Field>
				<Field label="Código de barras" id="p_bar" error={form.errors.barcode}><input class="inp" id="p_bar" inputmode="numeric" bind:value={f.barcode} /></Field>
			</div>
			<Field label="Código interno (SKU)" id="p_sku"><input class="inp" id="p_sku" bind:value={f.sku} /></Field>
			<label class="li sw-row"><span class="grow">Ativo</span><input type="checkbox" class="sw" bind:checked={f.active} /></label>
			{#if editing}
				<div class="row-flex">
					{#if editing.photo_file_id}<img src="/api/files/{editing.photo_file_id}" alt="Foto de {editing.name}" style="width:72px;height:72px;object-fit:cover;border-radius:12px" />{/if}
					<button type="button" class="btn" onclick={() => photoInput?.click()}><Icon name="up" />{editing.photo_file_id ? 'Trocar foto' : 'Enviar foto'}</button>
					<input bind:this={photoInput} type="file" accept="image/*" hidden onchange={photo} />
				</div>
			{/if}
		{:else}
			<p class="help" style="margin:0">Usados na NF-e/NFC-e de venda. Confira com a contabilidade.</p>
			<div class="grid2">
				<Field label="NCM" id="f_ncm" error={form.errors.ncm}><input class="inp" id="f_ncm" placeholder="3305.90.00" bind:value={f.fiscal.ncm} /></Field>
				<Field label="CEST" id="f_cest" error={form.errors.cest}><input class="inp" id="f_cest" bind:value={f.fiscal.cest} /></Field>
			</div>
			<div class="grid2">
				<Field label="CFOP" id="f_cfop" error={form.errors.cfop}><input class="inp" id="f_cfop" placeholder="5102" bind:value={f.fiscal.cfop} /></Field>
				<Field label="Tributos aproximados (%)" id="f_tax" error={form.errors.approx_tax_bp}>
					<input class="inp" id="f_tax" type="number" min="0" max="100" step="0.01" value={f.fiscal.approx_tax_bp == null ? '' : Number(f.fiscal.approx_tax_bp) / 100}
						oninput={(e) => (f.fiscal.approx_tax_bp = e.currentTarget.value ? Math.round(Number(e.currentTarget.value) * 100) : null)} />
				</Field>
			</div>
		{/if}
		{#if form.message}<div class="note" role="alert" style="color:var(--danger)">{form.message}</div>{/if}
	</form>
	{#snippet footer()}
		{#if editing && session.can('catalog', 'delete')}<button class="btn danger" onclick={remove}>Excluir</button>{/if}
		{#if canEdit || !editing}<button class="btn pri" type="submit" form="fProd" disabled={form.busy}>{form.busy ? 'Salvando…' : editing ? 'Salvar' : 'Cadastrar'}</button>{/if}
	{/snippet}
</Inspector>

<Inspector open={!!importing} title="Importar produtos" subtitle="Prévia antes de gravar" onclose={() => (importing = null)}>
	{#if importing}
		<div class="list">
			<div class="li"><span class="grow">Serão cadastrados</span><b>{importing.report.created}</b></div>
			<div class="li"><span class="grow">Já existem (mesmo nome)</span><b>{importing.report.skipped_duplicates}</b></div>
			<div class="li"><span class="grow">Linhas com erro</span><b>{importing.report.errors.length}</b></div>
		</div>
		{#each importing.report.errors.slice(0, 50) as er (er.row)}<div class="li"><span class="grow">Linha {er.row}<small>{er.message}</small></span></div>{/each}
		<p class="sec">Colunas reconhecidas: Nome, Marca, Categoria, Preço, Custo, Unidade, Conteúdo, Estoque mínimo, Código de barras.</p>
	{/if}
	{#snippet footer()}
		<button class="btn" onclick={() => (importing = null)}>Cancelar</button>
		<button class="btn pri" onclick={confirmImport} disabled={form.busy || !importing?.report.created}>Importar {importing?.report.created ?? 0}</button>
	{/snippet}
</Inspector>

<style>
	.bulk { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 10px 14px; margin-bottom: 12px; }
</style>
