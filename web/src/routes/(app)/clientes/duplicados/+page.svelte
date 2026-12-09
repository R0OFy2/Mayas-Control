<script lang="ts">
	import { get, post } from '#lib/api/client.ts';
	import type { Client, DuplicatePair } from '#lib/api/types.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { dateBR, phoneBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let pairs = $state<DuplicatePair[]>([]);
	let loaded = $state(false);
	let ignored = $state<Set<string>>(new Set());
	const form = new FormState();
	const REASON: Record<string, string> = { same_phone: 'Mesmo celular', same_document: 'Mesmo CPF', same_email: 'Mesmo e-mail', similar_name: 'Nome igual' };

	async function load() {
		pairs = await get('/clients/duplicates');
		loaded = true;
	}
	$effect(() => { load(); });
	const key = (p: DuplicatePair) => `${p.a.id}:${p.b.id}`;
	const shown = $derived(pairs.filter((p) => !ignored.has(key(p))));

	async function merge(keep: Client, drop: Client) {
		if (!(await dialog.confirm(`Manter ${keep.full_name}?`, `O cadastro de ${drop.full_name} será absorvido: histórico, anotações, arquivos e saldos passam para ${keep.full_name}.`, 'Mesclar', false))) return;
		const r = await form.run(() => post(`/clients/${drop.id}/merge`, { into: keep.id }), 'Cadastros mesclados');
		if (r) load();
	}
</script>

<Page title="Clientes duplicados" subtitle="Cadastros que parecem a mesma pessoa">
	{#snippet actions()}<span class="sp"></span><a class="btn ghost" href="/clientes"><Icon name="l" />Clientes</a>{/snippet}
	{#if loaded && !shown.length}
		<Empty text="Nenhum duplicado encontrado. A busca compara celular, CPF, e-mail e nome completo." />
	{:else}
		<div style="display:grid;gap:14px">
			{#each shown as p (key(p))}
				<div class="card" style="padding:14px 16px">
					<div class="row-flex" style="margin-bottom:10px;gap:6px">{#each p.reasons as r (r)}<span class="tag">{REASON[r] ?? r}</span>{/each}<span class="sp"></span>
						<button class="btn ghost" onclick={() => (ignored = new Set([...ignored, key(p)]))}>Não são a mesma pessoa</button></div>
					<div class="grid2">
						{#each [[p.a, p.b], [p.b, p.a]] as [Client, Client][] as [keep, drop] (keep.id)}
							<div class="list">
								<div class="li"><div class="grow"><a href="/clientes/{keep.id}"><b>{keep.full_name}</b></a>
									<small>{phoneBR(keep.phone) || 'sem celular'} · {keep.email ?? 'sem e-mail'} · desde {dateBR(keep.created_at)}</small></div></div>
								<div class="li"><button class="btn" onclick={() => merge(keep, drop)} disabled={form.busy}><Icon name="merge" />Manter este</button></div>
							</div>
						{/each}
					</div>
				</div>
			{/each}
		</div>
	{/if}
</Page>
