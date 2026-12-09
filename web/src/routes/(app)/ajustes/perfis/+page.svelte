<script lang="ts">
	import { get, post, put, del, uuid7 } from '#lib/api/client.ts';
	import type { AccessProfile, Action, Matrix, Module } from '#lib/api/types.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	type Catalog = { modules: { id: Module; label: string; special: string }[]; actions: { id: Action; label: string }[]; roles: { id: string; label: string }[] };
	let catalog = $state<Catalog | null>(null);
	let profiles = $state<AccessProfile[]>([]);
	let open = $state(false);
	let editing = $state<AccessProfile | null>(null);
	let name = $state('');
	let baseRole = $state('reception');
	let matrix = $state<Matrix>({});
	const form = new FormState();

	async function load() {
		[catalog, profiles] = await Promise.all([get<Catalog>('/settings/permissions'), get<AccessProfile[]>('/settings/profiles')]);
	}
	$effect(() => { load(); });

	function edit(p: AccessProfile | null) {
		editing = p;
		name = p?.name ?? '';
		baseRole = p?.base_role ?? 'reception';
		matrix = structuredClone(p ? $state.snapshot(p.matrix) : {});
		open = true;
	}
	function has(m: Module, a: Action) { return matrix[m]?.includes(a) ?? false; }
	function toggle(m: Module, a: Action) {
		const cur = new Set(matrix[m] ?? []);
		if (cur.has(a)) {
			cur.delete(a);
			if (a === 'access') cur.clear();
		} else {
			cur.add(a);
			cur.add('access');
		}
		matrix[m] = [...cur];
	}

	async function save(e: Event) {
		e.preventDefault();
		const r = await form.run(() =>
			editing
				? put(`/settings/profiles/${editing.id}`, { name, base_role: baseRole, matrix, version: editing.version })
				: post('/settings/profiles', { id: uuid7(), name, base_role: baseRole, matrix }),
			'Perfil salvo'
		);
		if (r) { open = false; await load(); }
	}
	async function remove() {
		if (!editing || !(await dialog.confirm(`Excluir o perfil ${editing.name}?`))) return;
		const r = await form.run(() => del(`/settings/profiles/${editing!.id}`), 'Perfil excluído');
		if (r !== undefined || !form.message) { open = false; await load(); }
	}
	const roleLabel = (id: string) => catalog?.roles.find((r) => r.id === id)?.label ?? id;
</script>

<Page title="Perfis de acesso" subtitle="Matriz por módulo e ação; sem “Ver todos”, a pessoa vê somente os seus registros">
	{#snippet actions()}<span class="sp"></span><button class="btn pri" onclick={() => edit(null)}><Icon name="plus" />Novo perfil</button>{/snippet}
	<div class="list card" style="max-width:760px">
		{#each profiles as p (p.id)}
			<button class="li nav" style="min-height:var(--row)" onclick={() => edit(p)}>
				<span class="grow">{p.name}<small>Base: {roleLabel(p.base_role)}{p.is_system ? ' · padrão' : ''} · {Object.keys(p.matrix).length} módulos</small></span>
				<Icon name="r" />
			</button>
		{/each}
	</div>
	<p class="help-box" style="max-width:760px;margin-top:16px">O proprietário sempre tem acesso a tudo e é o único que altera perfis, permissões e a assinatura. Cada pessoa também pode ter ajustes próprios em Acessos ao sistema.</p>
</Page>

<Inspector bind:open title={editing ? editing.name : 'Novo perfil'} subtitle="Marque o que este perfil pode fazer">
	<form id="fProf" onsubmit={save} style="display:grid;gap:14px">
		<Field label="Nome" id="pf_name" error={form.errors.name}><input class="inp" id="pf_name" required bind:value={name} /></Field>
		{#if !editing}
			<Field label="Papel base" id="pf_role"><select class="inp" id="pf_role" bind:value={baseRole}>
				{#each catalog?.roles.filter((r) => r.id !== 'owner') ?? [] as r (r.id)}<option value={r.id}>{r.label}</option>{/each}
			</select></Field>
		{/if}
		{#if catalog}
			<table class="matrix">
				<thead><tr><th>Módulo</th>{#each catalog.actions as a (a.id)}<th title={a.label} style="font-size:11px">{a.label}</th>{/each}</tr></thead>
				<tbody>
					{#each catalog.modules as m (m.id)}
						<tr>
							<td>{m.label}</td>
							{#each catalog.actions as a (a.id)}
								<td><input type="checkbox" checked={has(m.id, a.id)} onchange={() => toggle(m.id, a.id)}
									aria-label="{m.label}: {a.label}" title={a.id === 'special' ? m.special : a.label} /></td>
							{/each}
						</tr>
					{/each}
				</tbody>
			</table>
			<p class="sec">Passe o mouse sobre “Especial” para ver o que ele libera em cada módulo.</p>
		{/if}
	</form>
	{#snippet footer()}
		{#if editing && !editing.is_system}<button class="btn danger" onclick={remove}>Excluir</button>{/if}
		<button class="btn pri" type="submit" form="fProf" disabled={form.busy}>Salvar</button>
	{/snippet}
</Inspector>
