<script lang="ts">
	import { get, post, put, del, api, qs, uuid7 } from '#lib/api/client.ts';
	import type { Category, Product, Resource, Service, ServiceDetail, ServicePro, ImportReport } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, duration, pct, qty, parseQty, downloadCsv, parseMoney } from '#lib/format.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Money from '#lib/ui/Money.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import { parseCsv } from '#lib/clients/csv.ts';
	import { mapCatalogRows } from './import.ts';

	let { categories, resources, reloadMeta }: { categories: Category[]; resources: Resource[]; reloadMeta: () => void } = $props();

	let list = $state<Service[]>([]);
	let products = $state<Product[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let q = $state('');
	let cat = $state('');
	let showAll = $state(false);
	let selected = $state<Set<string>>(new Set());
	const form = new FormState();
	const canEdit = $derived(session.can('catalog', 'edit'));
	const cats = $derived(categories.filter((c) => c.kind === 'service'));
	const catName = (id: string | null) => cats.find((c) => c.id === id)?.name ?? 'Sem categoria';

	async function load() {
		try {
			list = await get<Service[]>(`/catalog/services${qs({ q, category_id: cat, all: showAll || null })}`);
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

	const groups = $derived.by(() => {
		const m = new Map<string, Service[]>();
		for (const s of list) {
			const k = s.category_id ?? '';
			if (!m.has(k)) m.set(k, []);
			m.get(k)!.push(s);
		}
		return [...m.entries()];
	});

	// ---- inspetor ----
	type Tab = 'dados' | 'pros' | 'produtos' | 'cuidados' | 'fiscal';
	let open = $state(false);
	let tab = $state<Tab>('dados');
	let detail = $state<ServiceDetail | null>(null);
	let f = $state(blank());
	let pros = $state<ServicePro[]>([]);
	let uses = $state<{ product_id: string; name: string; measure: string; qty: string }[]>([]);
	let resIds = $state<string[]>([]);
	let feePct = $state('3');
	let targetPct = $state('30');
	const marginQs = () => `fee_bp=${Math.round(Number(feePct.replace(',', '.')) * 100) || 0}&target_bp=${Math.round(Number(targetPct.replace(',', '.')) * 100) || 0}`;

	function blank() {
		return {
			category_id: null as string | null, name: '', description: '', price_type: 'fixed' as Service['price_type'], price_cents: 0 as number | null,
			additional_cost_cents: 0 as number | null, duration_min: 30, processing_min: 0, processing_offset_min: 0,
			commission_kind: 'percent' as Service['commission_kind'], commission_bp: 0, commission_cents: 0 as number | null,
			commission_deducts_cost: false, bookable_online: true, pre_care: '', post_care: '', return_days: null as number | null,
			return_message: '', fiscal: {} as Record<string, string | number | null | undefined>, active: true, sort_order: 0
		};
	}
	async function loadProducts() {
		if (!products.length && canEdit) products = await get<Product[]>('/catalog/products');
	}
	function fromDetail(d: ServiceDetail) {
		detail = d;
		f = {
			category_id: d.category_id, name: d.name, description: d.description, price_type: d.price_type, price_cents: d.price_cents,
			additional_cost_cents: d.additional_cost_cents, duration_min: d.duration_min, processing_min: d.processing_min,
			processing_offset_min: d.processing_offset_min, commission_kind: d.commission_kind, commission_bp: d.commission_bp,
			commission_cents: d.commission_cents, commission_deducts_cost: d.commission_deducts_cost, bookable_online: d.bookable_online,
			pre_care: d.pre_care, post_care: d.post_care, return_days: d.return_days, return_message: d.return_message,
			fiscal: { ...d.fiscal }, active: d.active, sort_order: d.sort_order
		};
		pros = d.professionals.map((p) => ({ ...p }));
		uses = d.products.map((p) => ({ product_id: p.product_id, name: p.name, measure: p.measure, qty: qty(p.qty_milli) }));
		resIds = [...d.resource_ids];
	}
	function openNew() {
		detail = null;
		f = blank();
		f.category_id = cat || null;
		pros = []; uses = []; resIds = [];
		tab = 'dados';
		open = true;
		loadProducts();
	}
	async function openEdit(s: Service) {
		const d = await get<ServiceDetail>(`/catalog/services/${s.id}?${marginQs()}`);
		fromDetail(d);
		tab = 'dados';
		open = true;
		loadProducts();
	}
	async function refreshMargin() {
		if (!detail) return;
		const d = await get<ServiceDetail>(`/catalog/services/${detail.id}?${marginQs()}`);
		detail.margin = d.margin;
		detail.min_price_cents = d.min_price_cents;
	}

	async function save(e?: Event) {
		e?.preventDefault();
		const productsBody = uses.map((u) => ({ product_id: u.product_id, qty_milli: parseQty(u.qty) ?? 0 }));
		const body = {
			...f, price_cents: f.price_cents ?? 0, additional_cost_cents: f.additional_cost_cents ?? 0, commission_cents: f.commission_cents ?? 0,
			products: productsBody, resource_ids: resIds,
			professionals: detail ? pros.map(({ effective: _e, professional_name: _n, ...p }) => p) : undefined
		};
		const r = await form.run(
			() => (detail ? put<ServiceDetail>(`/catalog/services/${detail.id}`, { ...body, version: detail.version }) : post<ServiceDetail>('/catalog/services', { ...body, id: uuid7() })),
			detail ? 'Serviço salvo' : 'Serviço cadastrado'
		);
		if (r) {
			if (!detail) { fromDetail(r); } else { fromDetail(r); open = false; }
			await load();
			reloadMeta();
			if (form.errors.products) tab = 'produtos';
		} else if (form.errors.service_code || form.errors.cnae || form.errors.nbs || form.errors.approx_tax_bp) tab = 'fiscal';
	}
	async function remove() {
		if (!detail) return;
		if (!(await dialog.confirm(`Excluir ${detail.name}?`, 'O serviço sai do catálogo e da agenda online. O histórico de vendas continua.', 'Excluir'))) return;
		const r = await form.run(() => del(`/catalog/services/${detail!.id}`), 'Serviço excluído');
		if (r !== undefined) { open = false; load(); }
	}
	let photoInput = $state<HTMLInputElement>();
	async function photo(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!file || !detail) return;
		const fd = new FormData();
		fd.append('file', file);
		const r = await form.run(() => api<ServiceDetail>(`/catalog/services/${detail!.id}/photo`, { method: 'POST', body: fd }), 'Foto enviada');
		if (r) { fromDetail(r); load(); }
	}

	// produtos consumidos
	let pick = $state('');
	function addUse() {
		const p = products.find((x) => x.id === pick);
		if (!p || uses.some((u) => u.product_id === p.id)) return;
		uses.push({ product_id: p.id, name: p.name, measure: p.measure, qty: '' });
		pick = '';
	}
	const useCost = (u: { product_id: string; qty: string }) => {
		const p = products.find((x) => x.id === u.product_id);
		const m = parseQty(u.qty);
		return p && m ? Math.round((p.cost_cents * m) / p.content_milli) : 0;
	};

	// ---- massa ----
	let bulkCat = $state('');
	let bulkPct = $state('');
	let bulkCom = $state('');
	async function bulk(extra: Record<string, unknown>, msg: string) {
		const r = await form.run(() => post<{ updated: number }>('/catalog/services/bulk', { ids: [...selected], ...extra }));
		if (r) { toasts.show(`${msg}: ${r.updated} serviço(s)`); selected = new Set(); load(); reloadMeta(); }
	}
	function toggle(id: string) {
		const s = new Set(selected);
		if (s.has(id)) s.delete(id); else s.add(id);
		selected = s;
	}

	// ---- importação e exportação ----
	let fileInput = $state<HTMLInputElement>();
	let importing = $state<{ rows: ReturnType<typeof mapCatalogRows>; report: ImportReport } | null>(null);
	async function pickFile(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!file) return;
		const rows = mapCatalogRows(parseCsv(await file.text()));
		if (fileInput) fileInput.value = '';
		if (!rows.length) { toasts.error('Não encontrei a coluna Nome na planilha.'); return; }
		const report = await form.run(() => post<ImportReport>('/catalog/import', { kind: 'services', rows, dry_run: true }));
		if (report) importing = { rows, report };
	}
	async function confirmImport() {
		if (!importing) return;
		const r = await form.run(() => post<ImportReport>('/catalog/import', { kind: 'services', rows: importing!.rows }));
		if (r) { toasts.show(`${r.created} serviços importados`); importing = null; load(); reloadMeta(); }
	}
	function exportCsv() {
		downloadCsv('servicos.csv', [
			['Nome', 'Categoria', 'Preço', 'Duração (min)', 'Comissão (%)', 'Agenda online', 'Ativo'],
			...list.map((s) => [s.name, catName(s.category_id), (s.price_cents / 100).toFixed(2).replace('.', ','), s.duration_min,
				s.commission_kind === 'percent' ? (s.commission_bp / 100).toString().replace('.', ',') : '', s.bookable_online ? 'sim' : 'não', s.active ? 'sim' : 'não'])
		]);
	}
	const priceLabel = (s: Service) => (s.price_type === 'on_request' ? 'Sob consulta' : `${s.price_type === 'from' ? 'a partir de ' : ''}${brl(s.price_cents)}`);
	const PRICE_TYPES: [Service['price_type'], string][] = [['fixed', 'Fixo'], ['from', 'A partir de'], ['on_request', 'Sob consulta']];
</script>

<div class="toolbar-list">
	<input class="inp" type="search" placeholder="Buscar serviço" aria-label="Buscar serviço" bind:value={q} style="max-width:240px" />
	<select class="inp" aria-label="Categoria" bind:value={cat} style="max-width:190px">
		<option value="">Todas as categorias</option>
		{#each cats as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
	</select>
	<label class="check"><input type="checkbox" bind:checked={showAll} />Mostrar inativos</label>
	<span class="sp"></span>
	{#if session.can('catalog', 'create')}
		<button class="btn" onclick={() => fileInput?.click()}><Icon name="up" />Importar</button>
		<input bind:this={fileInput} type="file" accept=".csv,text/csv" hidden onchange={pickFile} />
	{/if}
	<button class="btn" onclick={exportCsv} disabled={!list.length}><Icon name="down" />Exportar</button>
	{#if session.can('catalog', 'create')}<button class="btn pri" onclick={openNew}><Icon name="plus" />Novo serviço</button>{/if}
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
		<button class="btn" disabled={!bulkPct} onclick={() => bulk({ price_change_bp: Math.round(Number(bulkPct.replace('%', '').replace(',', '.')) * 100), round_to_cents: 100 }, 'Preços reajustados')}>Reajustar</button>
		<input class="inp" style="width:90px" placeholder="40%" aria-label="Comissão em %" bind:value={bulkCom} />
		<button class="btn" disabled={!bulkCom} onclick={() => bulk({ commission_bp: Math.round(Number(bulkCom.replace('%', '').replace(',', '.')) * 100) }, 'Comissão alterada')}>Aplicar comissão</button>
		<button class="btn" onclick={() => bulk({ active: false }, 'Desativados')}>Desativar</button>
		<button class="btn ghost" onclick={() => (selected = new Set())}>Limpar</button>
	</div>
{/if}

{#if failed}
	<Empty text="Não foi possível carregar os serviços."><button class="btn" onclick={load}>Tentar de novo</button></Empty>
{:else if loaded && !list.length}
	<Empty text={q || cat ? 'Nenhum serviço com esse filtro.' : 'Cadastre os serviços do salão com preço, duração e comissão, ou importe a planilha do sistema anterior.'}>
		{#if !q && session.can('catalog', 'create')}<button class="btn pri" onclick={openNew}>Cadastrar o primeiro</button>{/if}
	</Empty>
{:else}
	{#each groups as [cid, items] (cid)}
		<div class="lh" style="margin-top:8px">{catName(cid || null)} <span class="sec">· {items.length}</span></div>
		<table class="tbl" style="margin-bottom:16px">
			<thead><tr>
				{#if canEdit}<th style="width:36px"><span class="sr">Selecionar</span></th>{/if}
				<th>Serviço</th><th class="num" style="width:90px">Duração</th><th class="num" style="width:150px">Preço</th>{#if canEdit}<th class="num opt" style="width:90px">Comissão</th>{/if}<th class="opt" style="width:130px">Agenda online</th>
			</tr></thead>
			<tbody>
				{#each items as s (s.id)}
					<tr onclick={() => openEdit(s)} aria-selected={detail?.id === s.id && open}>
						{#if canEdit}<td onclick={(e) => e.stopPropagation()}><input type="checkbox" aria-label="Selecionar {s.name}" checked={selected.has(s.id)} onchange={() => toggle(s.id)} /></td>{/if}
						<td><b>{s.name}</b>{#if !s.active}<span class="pill" style="margin-left:6px">Inativo</span>{/if}
							{#if s.processing_min}<div class="sec">Pausa de {s.processing_min} min</div>{/if}</td>
						<td class="num">{duration(s.duration_min)}</td>
						<td class="num">{priceLabel(s)}</td>
						{#if canEdit}<td class="num opt">{s.commission_kind === 'fixed' ? brl(s.commission_cents) : pct(s.commission_bp)}</td>{/if}
						<td class="opt">{#if s.bookable_online}<span class="tag"><i style="background:var(--st-conf)"></i>Sim</span>{:else}<span class="sec">Só recepção</span>{/if}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/each}
{/if}

<Inspector bind:open title={detail ? detail.name : 'Novo serviço'} subtitle={detail ? detail.public_price : 'Preço, duração e comissão'}>
	{#snippet tabs()}
		<Seg label="Seções" bind:value={tab} options={[['dados', 'Dados'], ['pros', 'Equipe'], ['produtos', 'Produtos'], ['cuidados', 'Cuidados'], ['fiscal', 'Fiscal']]} />
	{/snippet}
	<form id="fSvc" onsubmit={save} style="display:grid;gap:14px" novalidate>
		{#if tab === 'dados'}
			<Field label="Nome" id="s_name" error={form.errors.name}><input class="inp" id="s_name" maxlength="120" bind:value={f.name} /></Field>
			<Field label="Categoria" id="s_cat" error={form.errors.category_id}>
				<select class="inp" id="s_cat" bind:value={f.category_id}>
					<option value={null}>Sem categoria</option>
					{#each cats as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
				</select>
			</Field>
			<Seg label="Tipo de preço" bind:value={f.price_type} options={PRICE_TYPES} />
			<div class="grid2">
				<Field label={f.price_type === 'from' ? 'Preço a partir de (R$)' : 'Preço (R$)'} id="s_price" error={form.errors.price_cents}
					help={f.price_type === 'on_request' ? 'Valor de referência; o cliente vê "sob consulta".' : ''}>
					<Money id="s_price" bind:value={f.price_cents} />
				</Field>
				<Field label="Duração (min)" id="s_dur" error={form.errors.duration_min}><input class="inp" id="s_dur" type="number" min="5" max="720" step="5" bind:value={f.duration_min} /></Field>
			</div>
			<div class="grid2">
				<Field label="Pausa (min)" id="s_proc" error={form.errors.processing_min} help="Tempo de ação da química: a profissional fica livre.">
					<input class="inp" id="s_proc" type="number" min="0" step="5" bind:value={f.processing_min} />
				</Field>
				<Field label="Começa após (min)" id="s_off"><input class="inp" id="s_off" type="number" min="0" step="5" bind:value={f.processing_offset_min} disabled={!f.processing_min} /></Field>
			</div>
			{#if canEdit}
				<div class="grid2">
					<Field label="Comissão" id="s_ck">
						<select class="inp" id="s_ck" bind:value={f.commission_kind}><option value="percent">Percentual</option><option value="fixed">Valor fixo</option></select>
					</Field>
					{#if f.commission_kind === 'percent'}
						<Field label="Percentual (%)" id="s_cbp" error={form.errors.commission_bp}>
							<input class="inp" id="s_cbp" type="number" min="0" max="100" step="0.5" value={f.commission_bp / 100} oninput={(e) => (f.commission_bp = Math.round(Number(e.currentTarget.value) * 100))} />
						</Field>
					{:else}
						<Field label="Valor (R$)" id="s_cc"><Money id="s_cc" bind:value={f.commission_cents} /></Field>
					{/if}
				</div>
				<Field label="Custo adicional (R$)" id="s_add" help="Taxa de equipamento, descartáveis ou outro custo por execução.">
					<Money id="s_add" bind:value={f.additional_cost_cents} />
				</Field>
				<div class="list">
					<label class="li sw-row"><span class="grow">Comissão sobre o valor menos custos<small>Desconta produtos e custo adicional antes de calcular</small></span><input type="checkbox" class="sw" bind:checked={f.commission_deducts_cost} /></label>
					<label class="li sw-row"><span class="grow">Aparece no agendamento online</span><input type="checkbox" class="sw" bind:checked={f.bookable_online} /></label>
					<label class="li sw-row"><span class="grow">Ativo</span><input type="checkbox" class="sw" bind:checked={f.active} /></label>
				</div>
			{/if}
			<Field label="Descrição na página do salão" id="s_desc"><textarea class="inp" id="s_desc" bind:value={f.description}></textarea></Field>
			{#if resources.length}
				<div class="lh" style="margin:0">Recursos necessários</div>
				<div class="list">
					{#each resources as r (r.id)}
						<label class="li sw-row"><span class="grow">{r.name}</span>
							<input type="checkbox" class="sw" checked={resIds.includes(r.id)} onchange={(e) => (resIds = e.currentTarget.checked ? [...resIds, r.id] : resIds.filter((x) => x !== r.id))} /></label>
					{/each}
				</div>
			{/if}
			{#if detail}
				<div class="row-flex">
					{#if detail.photo_file_id}<img src="/api/files/{detail.photo_file_id}" alt="Foto de {detail.name}" style="width:72px;height:72px;object-fit:cover;border-radius:12px" />{/if}
					<button type="button" class="btn" onclick={() => photoInput?.click()}><Icon name="up" />{detail.photo_file_id ? 'Trocar foto' : 'Enviar foto'}</button>
					<input bind:this={photoInput} type="file" accept="image/*" hidden onchange={photo} />
				</div>
			{/if}
			{#if detail?.margin}
				<div class="card" style="padding:14px;background:var(--fill2);box-shadow:none">
					<div class="row-flex"><b class="grow">Margem estimada</b>
						<label class="sec" for="fee">Taxa do cartão</label><input id="fee" class="inp" style="width:64px" bind:value={feePct} onchange={refreshMargin} />%</div>
					<div class="list sum" style="margin-top:8px">
						<div class="li"><span class="grow">Preço</span><span class="v money">{brl(detail.margin.price_cents)}</span></div>
						<div class="li"><span class="grow">Produtos</span><span class="v money">− {brl(detail.margin.products_cents)}</span></div>
						<div class="li"><span class="grow">Custo adicional</span><span class="v money">− {brl(detail.margin.additional_cost_cents)}</span></div>
						<div class="li"><span class="grow">Comissão</span><span class="v money">− {brl(detail.margin.commission_cents)}</span></div>
						<div class="li"><span class="grow">Taxa</span><span class="v money">− {brl(detail.margin.fee_cents)}</span></div>
						<div class="li tot"><span class="grow">Sobra para o salão</span><span class="v money">{brl(detail.margin.margin_cents)} · {pct(detail.margin.margin_bp)}</span></div>
					</div>
					<div class="row-flex" style="margin-top:10px;gap:6px;align-items:center">
						<span class="grow sec">Preço mínimo para sobrar</span>
						<input id="target" class="inp" style="width:56px" aria-label="Margem desejada em %" bind:value={targetPct} onchange={refreshMargin} />%
						<b class="money" style="min-width:90px;text-align:right">{detail.min_price_cents != null ? brl(detail.min_price_cents) : '—'}</b>
					</div>
					{#if detail.min_price_cents != null && detail.margin.price_cents < detail.min_price_cents}
						<p class="help" style="margin:6px 0 0;color:var(--danger)">O preço atual está abaixo do mínimo sugerido. Reveja o preço, os produtos ou a comissão.</p>
					{:else if detail.min_price_cents == null}
						<p class="help" style="margin:6px 0 0">Com essa comissão e taxa, a margem desejada não é possível.</p>
					{/if}
				</div>
			{/if}
		{:else if tab === 'pros'}
			{#if !detail}
				<p class="sec">Salve o serviço para personalizar preço e duração por profissional.</p>
			{:else if !pros.length}
				<Empty text="Cadastre profissionais que atendem pela agenda para personalizar." />
			{:else}
				<p class="help" style="margin:0">Deixe em branco para usar o padrão do serviço ({brl(f.price_cents ?? 0)}, {duration(f.duration_min)}).</p>
				{#each pros as p (p.professional_id)}
					<div class="card" style="padding:12px;display:grid;gap:10px;box-shadow:none;border:1px solid var(--sep)">
						<label class="row-flex sw-row"><b class="grow">{p.professional_name}</b><span class="sec">Faz este serviço</span><input type="checkbox" class="sw" bind:checked={p.enabled} /></label>
						{#if p.enabled}
							<div class="grid2">
								<Field label="Preço (R$)" id="pp_{p.professional_id}"><Money id="pp_{p.professional_id}" nullable placeholder={(f.price_cents ?? 0) / 100 + ''} bind:value={p.price_cents} /></Field>
								<Field label="Duração (min)" id="pd_{p.professional_id}"><input class="inp" id="pd_{p.professional_id}" type="number" min="5" step="5" placeholder={String(f.duration_min)}
									value={p.duration_min ?? ''} oninput={(e) => (p.duration_min = e.currentTarget.value ? Number(e.currentTarget.value) : null)} /></Field>
							</div>
							{#if canEdit}
								<div class="grid2">
									<Field label="Comissão (%)" id="pc_{p.professional_id}"><input class="inp" id="pc_{p.professional_id}" type="number" min="0" max="100" step="0.5" placeholder={String(f.commission_bp / 100)}
										value={p.commission_bp == null ? '' : p.commission_bp / 100} oninput={(e) => (p.commission_bp = e.currentTarget.value ? Math.round(Number(e.currentTarget.value) * 100) : null)} /></Field>
									<Field label="Agenda online" id="po_{p.professional_id}">
										<select class="inp" id="po_{p.professional_id}" value={p.bookable_online == null ? '' : String(p.bookable_online)} onchange={(e) => (p.bookable_online = e.currentTarget.value === '' ? null : e.currentTarget.value === 'true')}>
											<option value="">Padrão</option><option value="true">Sim</option><option value="false">Não</option>
										</select>
									</Field>
								</div>
							{/if}
						{/if}
					</div>
				{/each}
				{#if form.errors.professionals}<span class="err" role="alert">{form.errors.professionals}</span>{/if}
			{/if}
		{:else if tab === 'produtos'}
			<p class="help" style="margin:0">Produtos usados em cada execução. Saem do estoque automaticamente quando a comanda é fechada.</p>
			{#each uses as u, i (u.product_id)}
				<div class="row-flex" style="flex-wrap:nowrap">
					<span class="grow">{u.name}</span>
					<input class="inp" style="width:90px;text-align:right" inputmode="decimal" aria-label="Quantidade de {u.name}" placeholder="0" bind:value={u.qty} />
					<span class="sec" style="width:24px">{u.measure}</span>
					{#if canEdit}<span class="sec money" style="width:72px;text-align:right">{brl(useCost(u))}</span>{/if}
					<button type="button" class="btn icon ghost" aria-label="Remover {u.name}" onclick={() => uses.splice(i, 1)}><Icon name="x" /></button>
				</div>
			{/each}
			{#if form.errors.products}<span class="err" role="alert">{form.errors.products}</span>{/if}
			{#if products.length}
				<div class="row-flex">
					<select class="inp grow" aria-label="Produto para adicionar" bind:value={pick}>
						<option value="">Escolha um produto…</option>
						{#each products.filter((p) => !uses.some((u) => u.product_id === p.id)) as p (p.id)}<option value={p.id}>{p.name}{p.brand_name ? ` · ${p.brand_name}` : ''} ({p.measure})</option>{/each}
					</select>
					<button type="button" class="btn" disabled={!pick} onclick={addUse}>Adicionar</button>
				</div>
			{:else}
				<p class="sec">Cadastre produtos de uso interno na aba Produtos para ligar aqui.</p>
			{/if}
		{:else if tab === 'cuidados'}
			<Field label="Cuidados antes" id="s_pre" help="Enviado na confirmação do agendamento."><textarea class="inp" id="s_pre" bind:value={f.pre_care}></textarea></Field>
			<Field label="Cuidados depois" id="s_post" help="Enviado junto com o recibo."><textarea class="inp" id="s_post" bind:value={f.post_care}></textarea></Field>
			<Field label="Lembrar de voltar em (dias)" id="s_ret" error={form.errors.return_days}>
				<input class="inp" id="s_ret" type="number" min="1" max="730" value={f.return_days ?? ''} oninput={(e) => (f.return_days = e.currentTarget.value ? Number(e.currentTarget.value) : null)} />
			</Field>
			<Field label="Mensagem de retorno" id="s_rmsg" help="Use {'{nome}'} para o primeiro nome do cliente."><textarea class="inp" id="s_rmsg" placeholder="Oi {'{nome}'}, já faz um mês da sua coloração. Vamos retocar a raiz?" bind:value={f.return_message}></textarea></Field>
		{:else}
			<p class="help" style="margin:0">Usados na emissão da NFS-e. Confira com a contabilidade do salão.</p>
			<div class="grid2">
				<Field label="Item da LC 116" id="f_sc" error={form.errors.service_code} help="Ex.: 06.01"><input class="inp" id="f_sc" bind:value={f.fiscal.service_code} /></Field>
				<Field label="Código municipal" id="f_mc"><input class="inp" id="f_mc" bind:value={f.fiscal.municipal_code} /></Field>
			</div>
			<div class="grid2">
				<Field label="CNAE" id="f_cnae" error={form.errors.cnae}><input class="inp" id="f_cnae" placeholder="9602-5/01" bind:value={f.fiscal.cnae} /></Field>
				<Field label="NBS" id="f_nbs" error={form.errors.nbs}><input class="inp" id="f_nbs" bind:value={f.fiscal.nbs} /></Field>
			</div>
			<Field label="Tributos aproximados (%)" id="f_tax" error={form.errors.approx_tax_bp} help="Lei 12.741: aparece no recibo.">
				<input class="inp" id="f_tax" type="number" min="0" max="100" step="0.01" value={f.fiscal.approx_tax_bp == null ? '' : Number(f.fiscal.approx_tax_bp) / 100}
					oninput={(e) => (f.fiscal.approx_tax_bp = e.currentTarget.value ? Math.round(Number(e.currentTarget.value) * 100) : null)} />
			</Field>
		{/if}
		{#if form.message}<div class="note" role="alert" style="color:var(--danger)">{form.message}</div>{/if}
	</form>
	{#snippet footer()}
		{#if detail && session.can('catalog', 'delete')}<button class="btn danger" onclick={remove}>Excluir</button>{/if}
		{#if canEdit || !detail}<button class="btn pri" type="submit" form="fSvc" disabled={form.busy}>{form.busy ? 'Salvando…' : detail ? 'Salvar' : 'Cadastrar'}</button>{/if}
	{/snippet}
</Inspector>

<Inspector open={!!importing} title="Importar serviços" subtitle="Prévia antes de gravar" onclose={() => (importing = null)}>
	{#if importing}
		<div class="list">
			<div class="li"><span class="grow">Serão cadastrados</span><b>{importing.report.created}</b></div>
			<div class="li"><span class="grow">Já existem (mesmo nome)</span><b>{importing.report.skipped_duplicates}</b></div>
			<div class="li"><span class="grow">Linhas com erro</span><b>{importing.report.errors.length}</b></div>
		</div>
		{#each importing.report.errors.slice(0, 50) as er (er.row)}<div class="li"><span class="grow">Linha {er.row}<small>{er.message}</small></span></div>{/each}
		<p class="sec">Colunas reconhecidas: Nome, Categoria, Preço, Duração, Comissão, Descrição. Categorias novas são criadas.</p>
	{/if}
	{#snippet footer()}
		<button class="btn" onclick={() => (importing = null)}>Cancelar</button>
		<button class="btn pri" onclick={confirmImport} disabled={form.busy || !importing?.report.created}>Importar {importing?.report.created ?? 0}</button>
	{/snippet}
</Inspector>

<style>
	.bulk { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 10px 14px; margin-bottom: 12px; }
</style>
