<script lang="ts">
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { get } from '#lib/api/client.ts';
	import type { Brand, Category, Resource } from '#lib/api/types.ts';
	import Page from '#lib/ui/Page.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import ServicesTab from '#lib/catalog/ServicesTab.svelte';
	import ProductsTab from '#lib/catalog/ProductsTab.svelte';
	import SetupTab from '#lib/catalog/SetupTab.svelte';

	type Tab = 'servicos' | 'produtos' | 'organizar';
	let tab = $state<Tab>((page.url.searchParams.get('aba') as Tab) || 'servicos');
	$effect(() => {
		if (page.url.searchParams.get('aba') !== tab) {
			const u = new URL(page.url.href);
			u.searchParams.set('aba', tab);
			goto(u.pathname + u.search, { replace: true, shallow: true });
		}
	});

	let categories = $state<Category[]>([]);
	let brands = $state<Brand[]>([]);
	let resources = $state<Resource[]>([]);
	async function reloadMeta() {
		[categories, brands, resources] = await Promise.all([
			get<Category[]>('/catalog/categories'), get<Brand[]>('/catalog/brands'), get<Resource[]>('/catalog/resources')
		]);
	}
	$effect(() => { reloadMeta(); });
</script>

<Page title="Serviços e produtos" subtitle="Preços, durações, comissões e consumo">
	{#snippet hero()}
		<Seg label="Catálogo" bind:value={tab} options={[['servicos', 'Serviços'], ['produtos', 'Produtos'], ['organizar', 'Categorias e recursos']]} />
	{/snippet}
	{#if tab === 'servicos'}
		<ServicesTab {categories} {resources} {reloadMeta} />
	{:else if tab === 'produtos'}
		<ProductsTab {categories} {brands} {reloadMeta} />
	{:else}
		<SetupTab {categories} {brands} {resources} {reloadMeta} />
	{/if}
</Page>
