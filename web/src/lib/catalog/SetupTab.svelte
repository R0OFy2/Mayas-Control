<script lang="ts">
	// Categorias, marcas e recursos (cadeiras, salas, equipamentos).
	import { post, put, del, uuid7 } from '#lib/api/client.ts';
	import type { Brand, Category, Resource } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let { categories, brands, resources, reloadMeta }: { categories: Category[]; brands: Brand[]; resources: Resource[]; reloadMeta: () => void } = $props();
	const form = new FormState();
	const canEdit = $derived(session.can('catalog', 'edit'));
	const canDel = $derived(session.can('catalog', 'delete'));

	let newCat = $state({ service: '', product: '' });
	async function addCat(kind: 'service' | 'product', e: Event) {
		e.preventDefault();
		const r = await form.run(() => post('/catalog/categories', { id: uuid7(), kind, name: newCat[kind] }), 'Categoria criada');
		if (r) { newCat[kind] = ''; reloadMeta(); }
	}
	let renaming = $state<{ id: string; name: string } | null>(null);
	async function renameCat(c: Category, e: Event) {
		e.preventDefault();
		if (!renaming || renaming.name.trim() === c.name) { renaming = null; return; }
		const r = await form.run(() => put(`/catalog/categories/${c.id}`, { name: renaming!.name, color: c.color, sort_order: c.sort_order }), 'Categoria renomeada');
		if (r) { renaming = null; reloadMeta(); }
	}
	async function removeCat(c: Category) {
		if (!(await dialog.confirm(`Excluir a categoria ${c.name}?`, c.items ? `Os ${c.items} itens dela ficam sem categoria.` : '', 'Excluir'))) return;
		await form.run(() => del(`/catalog/categories/${c.id}`), 'Categoria excluída');
		reloadMeta();
	}
	async function removeBrand(b: Brand) {
		if (!(await dialog.confirm(`Excluir a marca ${b.name}?`, b.products ? `Os ${b.products} produtos dela ficam sem marca.` : '', 'Excluir'))) return;
		await form.run(() => del(`/catalog/brands/${b.id}`), 'Marca excluída');
		reloadMeta();
	}
	let newRes = $state({ name: '', kind: 'station', quantity: 1 });
	async function addRes(e: Event) {
		e.preventDefault();
		const r = await form.run(() => post('/catalog/resources', { id: uuid7(), ...newRes }), 'Recurso criado');
		if (r) { newRes = { name: '', kind: 'station', quantity: 1 }; reloadMeta(); }
	}
	async function toggleRes(r: Resource) {
		await form.run(() => put(`/catalog/resources/${r.id}`, { name: r.name, kind: r.kind, quantity: r.quantity, active: !r.active }));
		reloadMeta();
	}
	async function removeRes(r: Resource) {
		if (!(await dialog.confirm(`Excluir ${r.name}?`, 'Os serviços deixam de exigir este recurso.', 'Excluir'))) return;
		await form.run(() => del(`/catalog/resources/${r.id}`), 'Recurso excluído');
		reloadMeta();
	}
	const KIND: Record<string, string> = { station: 'Posto (cadeira, maca)', room: 'Sala', equipment: 'Equipamento' };
</script>

<div class="setup">
	{#each [['service', 'Categorias de serviço'], ['product', 'Categorias de produto']] as [kind, title] (kind)}
		<section>
			<div class="lh">{title}</div>
			<div class="list">
				{#each categories.filter((c) => c.kind === kind) as c (c.id)}
					<div class="li">
						{#if renaming?.id === c.id}
							<form class="grow row-flex" style="flex-wrap:nowrap" onsubmit={(e) => renameCat(c, e)}>
								<!-- svelte-ignore a11y_autofocus -->
								<input class="inp" aria-label="Novo nome de {c.name}" bind:value={renaming.name} autofocus onkeydown={(e) => e.key === 'Escape' && (renaming = null)} />
								<button class="btn">Salvar</button>
							</form>
						{:else}
							<span class="grow">{c.name}<small>{c.items} {c.items === 1 ? 'item' : 'itens'}</small></span>
							{#if canEdit}<button class="btn icon ghost" aria-label="Renomear {c.name}" onclick={() => (renaming = { id: c.id, name: c.name })}><Icon name="edit" /></button>{/if}
						{/if}
						{#if canDel}<button class="btn icon ghost" aria-label="Excluir {c.name}" onclick={() => removeCat(c)}><Icon name="trash" /></button>{/if}</div>
				{:else}
					<div class="li sec">Nenhuma categoria.</div>
				{/each}
			</div>
			{#if session.can('catalog', 'create')}
				<form class="row-flex" style="margin-top:8px;flex-wrap:nowrap" onsubmit={(e) => addCat(kind as 'service' | 'product', e)}>
					<input class="inp" placeholder="Nova categoria" aria-label="Nova categoria" bind:value={newCat[kind as 'service' | 'product']} />
					<button class="btn" disabled={!newCat[kind as 'service' | 'product'].trim()}>Adicionar</button>
				</form>
			{/if}
		</section>
	{/each}
	<section>
		<div class="lh">Recursos</div>
		<p class="sec" style="margin:0 0 8px">Cadeiras, lavatórios, salas e aparelhos que a agenda reserva junto com a profissional.</p>
		<div class="list">
			{#each resources as r (r.id)}
				<div class="li"><span class="grow">{r.name}<small>{KIND[r.kind]}{r.quantity > 1 ? ` · ${r.quantity} unidades` : ''}</small></span>
					{#if canEdit}<input type="checkbox" class="sw" aria-label="{r.name} ativo" checked={r.active} onchange={() => toggleRes(r)} />{/if}
					{#if canDel}<button class="btn icon ghost" aria-label="Excluir {r.name}" onclick={() => removeRes(r)}><Icon name="trash" /></button>{/if}</div>
			{:else}
				<div class="li sec">Nenhum recurso.</div>
			{/each}
		</div>
		{#if session.can('catalog', 'create')}
			<form style="display:grid;gap:8px;margin-top:8px" onsubmit={addRes}>
				<input class="inp" placeholder="Nome (ex.: Lavatório)" aria-label="Nome do recurso" bind:value={newRes.name} />
				<div class="row-flex" style="flex-wrap:nowrap">
					<select class="inp" aria-label="Tipo do recurso" bind:value={newRes.kind}>{#each Object.entries(KIND) as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
					<input class="inp" type="number" min="1" max="100" style="width:80px" aria-label="Quantidade" bind:value={newRes.quantity} />
					<button class="btn" disabled={!newRes.name.trim()}>Adicionar</button>
				</div>
				{#if form.errors.name}<span class="err" role="alert">{form.errors.name}</span>{/if}
			</form>
		{/if}
	</section>
	<section>
		<div class="lh">Marcas</div>
		<div class="list">
			{#each brands as b (b.id)}
				<div class="li"><span class="grow">{b.name}<small>{b.products} produto(s)</small></span>
					{#if canDel}<button class="btn icon ghost" aria-label="Excluir {b.name}" onclick={() => removeBrand(b)}><Icon name="trash" /></button>{/if}</div>
			{:else}
				<div class="li sec">As marcas são criadas ao cadastrar produtos.</div>
			{/each}
		</div>
	</section>
</div>

<style>
	.setup { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: 24px; align-items: start; }
</style>
