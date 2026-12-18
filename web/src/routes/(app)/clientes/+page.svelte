<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { get, post, qs, uuid7 } from '#lib/api/client.ts';
	import type { Client, ImportReport, Segment, Segments } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, dateTimeBR, downloadCsv, initials, phoneBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import ClientForm, { blankClient, toBody } from '#lib/clients/ClientForm.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import { parseCsv, mapImportRows } from '#lib/clients/csv.ts';

	type Filter = '' | 'birthday' | 'inactive' | 'debt';
	let list = $state<Client[]>([]);
	let tags = $state<{ tag: string; count: number }[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let q = $state('');
	let filter = $state<Filter>('');
	let tag = $state('');
	let segment = $state<Segment | ''>((page.url.searchParams.get('segmento') as Segment) ?? '');
	let segs = $state<Segments | null>(null);
	let segsBusy = $state(false);
	let selected = $state<Set<string>>(new Set());
	let open = $state(false);
	let f = $state(blankClient());
	let consents = $state<Record<string, boolean>>({ marketing: false, whatsapp: true, image: false });
	const form = new FormState();
	const month = new Date().getMonth() + 1;

	let seq = 0;
	async function load() {
		const my = ++seq;
		try {
			const params = {
				q, tag, limit: 200,
				birthday_month: filter === 'birthday' ? month : null,
				inactive_days: filter === 'inactive' ? 60 : null,
				with_debt: filter === 'debt' ? true : null,
				segment: segment || null
			};
			const r = await get<Client[]>(`/clients${qs(params)}`);
			if (my !== seq) return;
			list = r;
			failed = false;
		} catch {
			failed = true;
		}
		loaded = true;
	}
	async function loadTags() {
		tags = await get('/clients/tags');
	}
	let timer: ReturnType<typeof setTimeout>;
	async function loadSegments(recompute = false) {
		segsBusy = true;
		try {
			segs = recompute ? await post<Segments>('/clients/segments') : await get<Segments>('/clients/segments');
			if (recompute) toasts.show('Segmentos recalculados');
		} catch {
			segs = null; // perfil "só os seus" não vê segmentos
		}
		segsBusy = false;
	}
	$effect(() => { loadSegments(); });
	function pickSegment(s: Segment) {
		segment = segment === s ? '' : s;
		history.replaceState(history.state, '', segment ? `?segmento=${segment}` : location.pathname);
	}
	const segLabel = $derived(segs?.segments.find((x) => x.segment === segment)?.label ?? '');
	$effect(() => {
		void q; void filter; void tag; void segment;
		clearTimeout(timer);
		timer = setTimeout(load, q ? 200 : 0);
	});
	$effect(() => { loadTags(); });

	function openNew() {
		f = blankClient();
		f.full_name = q && !/\d/.test(q) ? q : '';
		f.phone = /\d{8,}/.test(q.replace(/\D/g, '')) ? q : '';
		consents = { marketing: false, whatsapp: true, image: false };
		open = true;
	}
	async function save(e: Event) {
		e.preventDefault();
		const id = uuid7();
		const body = {
			...toBody(f), id,
			consents: Object.entries(consents).filter(([k]) => k !== 'image').map(([purpose, granted]) => ({ purpose, granted }))
		};
		const r = await form.run(() => post<Client>('/clients', body), 'Cliente cadastrado');
		if (r) {
			open = false;
			goto(`/clientes/${r.id}`);
		}
	}

	function toggle(id: string) {
		const s = new Set(selected);
		if (s.has(id)) s.delete(id);
		else s.add(id);
		selected = s;
	}
	const allSel = $derived(list.length > 0 && list.every((c) => selected.has(c.id)));
	function toggleAll() {
		selected = allSel ? new Set() : new Set(list.map((c) => c.id));
	}
	let bulkTag = $state('');
	async function applyTag(add: boolean) {
		if (!bulkTag.trim()) return;
		const n = await form.run(() => post<number>('/clients/bulk-tag', { ids: [...selected], tag: bulkTag, add }));
		if (n !== undefined) {
			toasts.show(`${add ? 'Etiqueta aplicada em' : 'Etiqueta removida de'} ${n} cliente(s)`);
			selected = new Set();
			bulkTag = '';
			load();
			loadTags();
		}
	}

	function exportCsv() {
		const rows = list.filter((c) => !selected.size || selected.has(c.id));
		downloadCsv('clientes.csv', [
			['Nome', 'Celular', 'E-mail', 'Aniversário', 'CPF', 'Etiquetas', 'Cliente desde'],
			...rows.map((c) => [c.full_name, phoneBR(c.phone), c.email, dateBR(c.birthday), c.document, c.tags.join(', '), dateBR(c.created_at)])
		]);
	}

	// Importação de planilha (CF-06): prévia sem gravar, depois confirma.
	let importing = $state<{ rows: ReturnType<typeof mapImportRows>; report: ImportReport } | null>(null);
	let fileInput = $state<HTMLInputElement>();
	async function pickFile(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!file) return;
		const text = await file.text();
		const rows = mapImportRows(parseCsv(text));
		if (!rows.length) {
			toasts.error('Não encontrei a coluna de nome na planilha. Use a primeira linha como cabeçalho (Nome, Celular, E-mail, Aniversário, CPF).');
			return;
		}
		const report = await form.run(() => post<ImportReport>('/clients/import', { rows, dry_run: true }));
		if (report) importing = { rows, report };
		if (fileInput) fileInput.value = '';
	}
	async function confirmImport() {
		if (!importing) return;
		const r = await form.run(() => post<ImportReport>('/clients/import', { rows: importing!.rows }));
		if (r) {
			toasts.show(`${r.created} clientes importados`);
			importing = null;
			load();
			loadTags();
		}
	}

	const age = (b: string | null) => {
		if (!b) return '';
		const d = new Date(b + 'T12:00:00');
		return `${String(d.getDate()).padStart(2, '0')}/${String(d.getMonth() + 1).padStart(2, '0')}`;
	};
	const chips: [Filter, string][] = [['', 'Todos'], ['birthday', 'Aniversariantes do mês'], ['inactive', 'Sumidos há 60 dias'], ['debt', 'Com débito']];
</script>

<Page title="Clientes" subtitle={loaded ? `${list.length}${list.length === 200 ? '+' : ''} ${filter || q || tag || segment ? 'encontrados' : 'cadastrados'}` : ''}>
	{#snippet actions()}
		<span class="sp"></span>
		{#if session.can('clients', 'special')}<a class="btn" href="/clientes/duplicados"><Icon name="merge" />Duplicados</a>{/if}
		{#if session.can('clients', 'create')}
			<button class="btn" onclick={() => fileInput?.click()}><Icon name="up" />Importar</button>
			<input bind:this={fileInput} type="file" accept=".csv,text/csv" hidden onchange={pickFile} />
		{/if}
		<button class="btn" onclick={exportCsv} disabled={!list.length}><Icon name="down" />Exportar</button>
		{#if session.can('clients', 'create')}<button class="btn pri" onclick={openNew}><Icon name="plus" />Novo cliente</button>{/if}
	{/snippet}

	<div class="toolbar-list">
		<input class="inp" type="search" placeholder="Nome, celular, e-mail ou CPF" aria-label="Buscar cliente" bind:value={q} style="max-width:360px" />
		{#if tags.length}
			<select class="inp" aria-label="Filtrar por etiqueta" bind:value={tag} style="max-width:200px">
				<option value="">Todas as etiquetas</option>
				{#each tags as t (t.tag)}<option value={t.tag}>{t.tag} ({t.count})</option>{/each}
			</select>
		{/if}
	</div>
	{#if segs && segs.segments.some((x) => x.clients)}
		<section class="segs" aria-label="Segmentos de clientes">
			<div class="row-flex" style="margin-bottom:8px;gap:8px">
				<span class="lh" style="margin:0">Segmentos</span>
				<span class="sec grow" style="font-size:12px">Recência, frequência e valor das comandas dos últimos 12 meses{segs.computed_at ? ` · calculado em ${dateTimeBR(segs.computed_at)}` : ''}</span>
				<button class="btn ghost" onclick={() => loadSegments(true)} disabled={segsBusy}><Icon name="refresh" />Recalcular</button>
			</div>
			<div class="seg-row">
				{#each segs.segments as x (x.segment)}
					<button class="card seg" aria-pressed={segment === x.segment} onclick={() => pickSegment(x.segment)} title={x.advice}>
						<span class="cap">{x.label}</span>
						<b>{x.clients}</b>
						<span class="sec">{brl(x.revenue_cents)}</span>
					</button>
				{/each}
			</div>
			{#if segment}{@const cur = segs.segments.find((x) => x.segment === segment)}{#if cur}<p class="help" style="margin:8px 0 0">{cur.advice}</p>{/if}{/if}
		</section>
	{/if}
	<div class="stats">
		{#if segment}<button class="chip" aria-pressed="true" onclick={() => pickSegment(segment as Segment)}>{segLabel} <Icon name="x" /></button>{/if}
		{#each chips as [v, label] (v)}
			<button class="chip" aria-pressed={filter === v} onclick={() => (filter = v)}>{label}</button>
		{/each}
	</div>

	{#if selected.size}
		<div class="card bulk" role="region" aria-label="Ações em massa">
			<b>{selected.size} selecionado(s)</b>
			<input class="inp" placeholder="Etiqueta" aria-label="Etiqueta para aplicar" bind:value={bulkTag} style="max-width:180px" list="tagopts" />
			<datalist id="tagopts">{#each tags as t (t.tag)}<option value={t.tag}></option>{/each}</datalist>
			<button class="btn" onclick={() => applyTag(true)} disabled={!bulkTag.trim()}>Aplicar etiqueta</button>
			<button class="btn" onclick={() => applyTag(false)} disabled={!bulkTag.trim()}>Remover etiqueta</button>
			<span class="sp"></span>
			<button class="btn ghost" onclick={() => (selected = new Set())}>Limpar seleção</button>
		</div>
	{/if}

	{#if failed}
		<Empty text="Não foi possível carregar os clientes. Verifique a conexão."><button class="btn" onclick={load}>Tentar de novo</button></Empty>
	{:else if loaded && !list.length}
		<Empty text={q || filter || tag || segment ? 'Nenhum cliente com esse filtro.' : 'Cadastre o primeiro cliente ou importe a planilha do sistema anterior.'}>
			{#if session.can('clients', 'create')}<button class="btn pri" onclick={openNew}>{q ? `Cadastrar "${q}"` : 'Novo cliente'}</button>{/if}
		</Empty>
	{:else}
		<table class="tbl">
			<thead><tr>
				<th style="width:36px"><input type="checkbox" aria-label="Selecionar todos" checked={allSel} onchange={toggleAll} /></th>
				<th>Nome</th><th>Celular</th><th>Aniversário</th><th>Etiquetas</th><th>Desde</th>
			</tr></thead>
			<tbody>
				{#each list as c (c.id)}
					<tr onclick={() => goto(`/clientes/${c.id}`)}>
						<td onclick={(e) => e.stopPropagation()}><input type="checkbox" aria-label="Selecionar {c.full_name}" checked={selected.has(c.id)} onchange={() => toggle(c.id)} /></td>
						<td><div class="row-flex" style="flex-wrap:nowrap"><span class="av">{initials(c.full_name)}</span>
							<div><a href="/clientes/{c.id}" onclick={(e) => e.stopPropagation()}><b>{c.full_name}</b></a>
								{#if c.blocked}<span class="pill" style="margin-left:6px">Bloqueado</span>{/if}
								{#if c.nickname}<div class="sec">{c.nickname}</div>{/if}</div></div></td>
						<td class="sec" style="white-space:nowrap">{phoneBR(c.phone) || '—'}</td>
						<td class="sec">{age(c.birthday) || '—'}</td>
						<td><div class="tags" style="margin:0">{#each c.tags.slice(0, 3) as t (t)}<span class="tag">{t}</span>{/each}{#if c.tags.length > 3}<span class="sec">+{c.tags.length - 3}</span>{/if}</div></td>
						<td class="sec">{dateBR(c.created_at)}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
</Page>

<Inspector bind:open title="Novo cliente" subtitle="Só o nome é obrigatório">
	<ClientForm bind:f {form} bind:consents isNew onsubmit={save} />
	{#snippet footer()}
		<button class="btn pri" type="submit" form="fCli" disabled={form.busy}>{form.busy ? 'Salvando…' : 'Cadastrar'}</button>
	{/snippet}
</Inspector>

<Inspector open={!!importing} title="Importar clientes" subtitle="Prévia antes de gravar" onclose={() => (importing = null)}>
	{#if importing}
		<div class="list">
			<div class="li"><span class="grow">Serão cadastrados</span><b>{importing.report.created}</b></div>
			<div class="li"><span class="grow">Já existem (mesmo celular ou CPF)<small>Ficam como estão</small></span><b>{importing.report.skipped_duplicates}</b></div>
			<div class="li"><span class="grow">Linhas com erro</span><b>{importing.report.errors.length}</b></div>
		</div>
		{#if importing.report.errors.length}
			<div class="lh" style="margin-top:16px">Erros</div>
			<div class="list">
				{#each importing.report.errors.slice(0, 50) as er (er.row)}<div class="li"><span class="grow">Linha {er.row}<small>{er.message}</small></span></div>{/each}
			</div>
		{/if}
		<p class="sec">Saldos de crédito e débito da planilha (colunas Crédito e Débito) entram na carteira do cliente com o motivo "importado".</p>
	{/if}
	{#snippet footer()}
		<button class="btn" onclick={() => (importing = null)}>Cancelar</button>
		<button class="btn pri" onclick={confirmImport} disabled={form.busy || !importing?.report.created}>Importar {importing?.report.created ?? 0}</button>
	{/snippet}
</Inspector>

<style>
	.segs { margin: 4px 0 14px; }
	.seg-row { display: grid; grid-template-columns: repeat(6, minmax(120px, 1fr)); gap: 10px; overflow-x: auto; padding: 2px 2px 8px; margin: -2px -2px 0; }
	.seg { display: grid; gap: 2px; padding: 10px 12px; text-align: left; border: 1.5px solid transparent; cursor: pointer; font: inherit; color: inherit; }
	.seg b { font-size: 22px; font-variant-numeric: tabular-nums; }
	.seg .sec { font-size: 12px; font-variant-numeric: tabular-nums; }
	.seg[aria-pressed='true'] { border-color: var(--accent); }
	.bulk { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; padding: 10px 14px; margin-bottom: 12px; }
</style>
