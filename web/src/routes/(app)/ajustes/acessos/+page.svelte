<script lang="ts">
	import { get, post, put, uuid7 } from '#lib/api/client.ts';
	import type { AccessProfile, User } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	const ROLES: [string, string][] = [['manager', 'Gerente'], ['reception', 'Recepção'], ['professional', 'Profissional'], ['stock', 'Estoquista'], ['accountant', 'Contador'], ['owner', 'Proprietário']];
	let users = $state<User[]>([]);
	let profiles = $state<AccessProfile[]>([]);
	let open = $state(false);
	let editing = $state<User | null>(null);
	let f = $state({ email: '', full_name: '', role: 'reception', access_profile_id: null as string | null, password: '', phone: '', active: true });
	let newPass = $state('');
	// Multiunidade: unidades de cada pessoa (vazio = todas).
	const multi = $derived((session.me?.units.length ?? 0) > 1);
	let userUnits = $state<Record<string, string[]>>({});
	let picked = $state<string[]>([]);
	const unitName = (id: string) => session.me?.units.find((u) => u.id === id)?.name ?? '';
	const form = new FormState();

	async function load() {
		users = await get<User[]>('/team/users');
		if (session.me?.is_owner) profiles = await get<AccessProfile[]>('/settings/profiles');
		if (multi) {
			const uu = await get<{ user_id: string; unit_ids: string[] }[]>('/team/user-units');
			userUnits = Object.fromEntries(uu.map((x) => [x.user_id, x.unit_ids]));
		}
	}
	$effect(() => { load(); });

	function edit(u: User | null) {
		editing = u;
		f = u
			? { email: u.email, full_name: u.full_name, role: u.role, access_profile_id: u.access_profile_id, password: '', phone: u.phone ?? '', active: u.active }
			: { email: '', full_name: '', role: 'reception', access_profile_id: null, password: '', phone: '', active: true };
		newPass = '';
		picked = u ? [...(userUnits[u.id] ?? [])] : [];
		open = true;
	}

	async function save(e: Event) {
		e.preventDefault();
		const r = await form.run(() =>
			editing
				? put(`/team/users/${editing.id}`, { full_name: f.full_name, phone: f.phone || null, role: f.role, access_profile_id: f.access_profile_id, permissions_override: editing.permissions_override, active: f.active, version: editing.version })
				: post('/team/users', { id: uuid7(), email: f.email, full_name: f.full_name, role: f.role, access_profile_id: f.access_profile_id, password: f.password, phone: f.phone || null }),
			editing ? 'Acesso atualizado' : 'Acesso criado. Envie o e-mail e a senha inicial para a pessoa.'
		);
		if (r && multi && f.role !== 'owner') {
			const id = editing ? editing.id : (r as User).id;
			const before = editing ? (userUnits[editing.id] ?? []) : [];
			if (picked.slice().sort().join() !== before.slice().sort().join()) {
				await form.run(() => put(`/team/users/${id}/units`, { unit_ids: picked }), 'Unidades atualizadas');
			}
		}
		if (r) { open = false; await load(); }
	}
	async function resetPass() {
		if (!editing) return;
		await form.run(() => post(`/team/users/${editing!.id}/password`, { password: newPass }), 'Senha redefinida; a pessoa precisa entrar de novo.');
		newPass = '';
	}
	const label = (r: string) => ROLES.find(([v]) => v === r)?.[1] ?? r;
	const profileName = (id: string | null) => profiles.find((p) => p.id === id)?.name;
	const roleProfiles = $derived(profiles.filter((p) => p.base_role === f.role));
</script>

<Page title="Acessos ao sistema" subtitle="Quem entra no Mayas Control e com qual perfil">
	{#snippet actions()}<span class="sp"></span>{#if session.can('team', 'create')}<button class="btn pri" onclick={() => edit(null)}><Icon name="plus" />Novo acesso</button>{/if}{/snippet}
	<table class="tbl">
		<thead><tr><th>Pessoa</th><th>Perfil</th>{#if multi}<th>Unidades</th>{/if}<th>Último acesso</th><th>Situação</th></tr></thead>
		<tbody>
			{#each users as u (u.id)}
				<tr onclick={() => edit(u)}>
					<td><b>{u.full_name}</b><div class="sec">{u.email}</div></td>
					<td>{label(u.role)}{#if profileName(u.access_profile_id) && profileName(u.access_profile_id) !== label(u.role)}<div class="sec">{profileName(u.access_profile_id)}</div>{/if}{#if u.permissions_override}<div class="sec">com ajustes próprios</div>{/if}</td>
					{#if multi}<td class="sec">{userUnits[u.id]?.length ? userUnits[u.id]!.map(unitName).join(', ') : 'Todas'}</td>{/if}
					<td class="sec">{dateTimeBR(u.last_login_at) || 'Nunca entrou'}</td>
					<td>{#if u.active}<span class="tag"><i style="background:var(--st-conf)"></i>Ativo</span>{:else}<span class="tag"><i style="background:var(--st-fat)"></i>Desativado</span>{/if}</td>
				</tr>
			{/each}
		</tbody>
	</table>
</Page>

<Inspector bind:open title={editing ? editing.full_name : 'Novo acesso'} subtitle={editing?.email ?? 'A pessoa troca a senha no primeiro acesso'}>
	<form id="fUser" onsubmit={save} style="display:grid;gap:14px">
		<Field label="Nome" id="u_name" error={form.errors.full_name}><input class="inp" id="u_name" required bind:value={f.full_name} /></Field>
		{#if !editing}
			<Field label="E-mail" id="u_email" error={form.errors.email}><input class="inp" id="u_email" type="email" required bind:value={f.email} /></Field>
			<Field label="Senha inicial" id="u_pass" error={form.errors.password} help="Pelo menos 8 caracteres."><input class="inp" id="u_pass" type="text" required bind:value={f.password} /></Field>
		{/if}
		<Field label="Celular" id="u_phone"><input class="inp" id="u_phone" inputmode="tel" bind:value={f.phone} /></Field>
		<Field label="Papel" id="u_role" error={form.errors.role}>
			<select class="inp" id="u_role" bind:value={f.role} disabled={!session.me?.is_owner && !!editing}>
				{#each ROLES.filter(([v]) => v !== 'owner' || session.me?.is_owner) as [v, l] (v)}<option value={v}>{l}</option>{/each}
			</select>
		</Field>
		{#if session.me?.is_owner && f.role !== 'owner'}
			<Field label="Perfil de acesso" id="u_prof" help="Vazio usa o padrão do papel.">
				<select class="inp" id="u_prof" bind:value={f.access_profile_id}>
					<option value={null}>Padrão do papel</option>
					{#each roleProfiles as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
				</select>
			</Field>
		{/if}
		{#if multi && f.role !== 'owner' && session.can('team', 'edit')}
			<fieldset class="list" style="border:0;padding:0;margin:0">
				<legend class="lh">Unidades em que trabalha</legend>
				{#each session.me?.units ?? [] as un (un.id)}
					<label class="li sw-row"><span class="grow">{un.name}</span><input type="checkbox" class="sw" value={un.id} bind:group={picked} /></label>
				{/each}
				<div class="sec" style="padding:6px 2px">Nenhuma marcada = todas. A pessoa só vê e lança na unidade marcada.</div>
			</fieldset>
		{/if}
		{#if editing}
			<label class="sw-row"><span>Acesso ativo</span><input type="checkbox" class="sw" bind:checked={f.active} /></label>
			{#if session.can('team', 'special')}
				<div class="note" style="display:grid;gap:8px">
					<b>Redefinir senha</b>
					<div class="row-flex"><input class="inp" style="flex:1" placeholder="Nova senha" aria-label="Nova senha" bind:value={newPass} /><button type="button" class="btn" disabled={newPass.length < 8} onclick={resetPass}>Redefinir</button></div>
				</div>
			{/if}
		{/if}
	</form>
	{#snippet footer()}<button class="btn pri" type="submit" form="fUser" disabled={form.busy}>Salvar</button>{/snippet}
</Inspector>
