<script lang="ts">
	import { get, post, put, del, uuid7 } from '#lib/api/client.ts';
	import type { Professional, User } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { initials, phoneBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import ScheduleEditor from '#lib/ui/ScheduleEditor.svelte';
	import PixKeyForm from '#lib/team/PixKeyForm.svelte';
	import ContractsView from '#lib/team/ContractsView.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let list = $state<Professional[]>([]);
	let users = $state<User[]>([]);
	let loaded = $state(false);
	let q = $state('');
	let showInactive = $state(false);
	// Contratos: quem vê a equipe toda, ou a própria parceira.
	let view = $state<'pros' | 'contratos'>('pros');
	const showContracts = $derived(session.can('team', 'view_all') || list.some((p) => p.is_partner && p.id === session.me?.professional_id));
	let open = $state(false);
	let tab = $state<'dados' | 'expediente' | 'pix'>('dados');
	let editing = $state<Professional | null>(null);
	let f = $state(blank());
	const form = new FormState();

	function blank() {
		const day = [{ start: 540, end: 720 }, { start: 780, end: 1140 }];
		return {
			unit_id: (localStorage.getItem('unit') || session.me?.units[0]?.id || null) as string | null,
			display_name: '', user_id: null as string | null, phone: '', email: '', document: '', bio: '',
			color: '#8E3B8A', takes_appointments: true, bookable_online: true, is_partner: false,
			receives_commission: true, is_stockist: false, active: true, sort_order: 0,
			schedule: { days: [[], day, day.map((x) => ({ ...x })), day.map((x) => ({ ...x })), day.map((x) => ({ ...x })), day.map((x) => ({ ...x })), [{ start: 540, end: 840 }]] }
		};
	}

	async function load() {
		list = await get<Professional[]>('/team/professionals');
		if (session.can('team', 'view_all')) users = await get<User[]>('/team/users');
		loaded = true;
	}
	$effect(() => { load(); });

	const shown = $derived(
		list.filter((p) => (showInactive || p.active) && p.display_name.toLowerCase().includes(q.toLowerCase()))
	);

	function openNew() {
		editing = null;
		f = blank();
		tab = 'dados';
		open = true;
	}
	function openEdit(p: Professional) {
		editing = p;
		f = {
			unit_id: p.unit_id,
			display_name: p.display_name, user_id: p.user_id, phone: p.phone ?? '', email: p.email ?? '',
			document: p.document ?? '', bio: p.bio, color: p.color, takes_appointments: p.takes_appointments,
			bookable_online: p.bookable_online, is_partner: p.is_partner, receives_commission: p.receives_commission,
			is_stockist: p.is_stockist, active: p.active, sort_order: p.sort_order,
			schedule: structuredClone($state.snapshot(p.schedule))
		};
		tab = 'dados';
		open = true;
	}

	async function save(e?: Event) {
		e?.preventDefault();
		const body = { ...f, phone: f.phone || null, email: f.email || null, document: f.document || null };
		const r = await form.run(() =>
			editing
				? put<Professional>(`/team/professionals/${editing.id}`, { ...body, version: editing.version })
				: post<Professional>('/team/professionals', { ...body, id: uuid7() }),
			editing ? 'Cadastro salvo' : 'Profissional cadastrada'
		);
		if (r) {
			open = false;
			await load();
		}
	}

	async function remove() {
		if (!editing) return;
		if (!(await dialog.confirm(`Excluir ${editing.display_name}?`, 'O histórico de atendimentos e comissões continua guardado.', 'Excluir'))) return;
		await form.run(() => del(`/team/professionals/${editing!.id}`), 'Profissional excluída');
		open = false;
		await load();
	}

	const weekly = (p: Professional) =>
		Math.round(p.schedule.days.flat().reduce((s, i) => s + (i.end - i.start), 0) / 60);
	const canEdit = $derived(session.can('team', 'edit'));
	const userName = (id: string | null) => users.find((u) => u.id === id)?.full_name;
	const multi = $derived((session.me?.units.length ?? 0) > 1);
	const unitName = (id: string) => session.me?.units.find((u) => u.id === id)?.name ?? '';
</script>

<Page title={view === 'pros' ? 'Profissionais' : 'Contratos de parceria'} subtitle={view === 'pros' ? `${list.filter((p) => p.active).length} ativos` : 'Lei do Salão Parceiro'}>
	{#snippet actions()}
		{#if showContracts}<Seg label="Visão" bind:value={view} options={[['pros', 'Profissionais'], ['contratos', 'Contratos de parceria']]} />{/if}
		<span class="sp"></span>
		{#if view === 'pros'}
		{#if session.can('team', 'view_all')}<a class="btn" href="/ajustes/acessos"><Icon name="lock" />Acessos ao sistema</a>{/if}
		{#if session.can('team', 'create')}<button class="btn pri" onclick={openNew}><Icon name="plus" />Nova profissional</button>{/if}
		{/if}
	{/snippet}

	{#if view === 'contratos'}
		<ContractsView pros={list} />
	{:else}

	<div class="toolbar-list">
		<input class="inp" type="search" placeholder="Buscar pelo nome" aria-label="Buscar profissional" bind:value={q} />
		<label class="check"><input type="checkbox" bind:checked={showInactive} />Mostrar inativas</label>
	</div>

	{#if loaded && !shown.length}
		<Empty text={q ? 'Ninguém com esse nome.' : 'Cadastre quem atende no salão para montar a agenda.'}>
			{#if !q && session.can('team', 'create')}<button class="btn pri" onclick={openNew}>Cadastrar a primeira</button>{/if}
		</Empty>
	{:else}
		<table class="tbl">
			<thead><tr><th>Nome</th><th>Contato</th><th>Agenda</th><th class="num">Horas/semana</th><th>Acesso</th></tr></thead>
			<tbody>
				{#each shown as p (p.id)}
					<tr onclick={() => openEdit(p)} aria-selected={editing?.id === p.id && open}>
						<td>
							<div class="row-flex">
								<span class="av" style="box-shadow:inset 0 0 0 2px {p.color}">{initials(p.display_name)}</span>
								<div><b>{p.display_name}</b>{#if !p.active}<span class="pill" style="margin-left:6px">Inativa</span>{/if}
									{#if p.is_partner}<div class="sec">Salão parceiro</div>{/if}{#if multi}<div class="sec">{unitName(p.unit_id)}</div>{/if}</div>
							</div>
						</td>
						<td class="sec">{phoneBR(p.phone) || p.email || '—'}</td>
						<td>{#if p.takes_appointments}<span class="tag"><i style="background:var(--st-conf)"></i>{p.bookable_online ? 'Online e recepção' : 'Só recepção'}</span>{:else}<span class="sec">Não atende</span>{/if}</td>
						<td class="num">{weekly(p)} h</td>
						<td class="sec">{userName(p.user_id) ?? (p.user_id ? 'Com acesso' : 'Sem acesso')}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
	{/if}
</Page>

<Inspector bind:open title={editing ? editing.display_name : 'Nova profissional'} subtitle={editing ? 'Cadastro e expediente' : 'Cadastro rápido'}>
	{#snippet tabs()}
		<Seg label="Seções" bind:value={tab} options={editing && (canEdit || editing.id === session.me?.professional_id) ? [['dados', 'Cadastro'], ['expediente', 'Expediente'], ['pix', 'Pix']] : [['dados', 'Cadastro'], ['expediente', 'Expediente']]} />
	{/snippet}
	<form id="fPro" onsubmit={save} style="display:grid;gap:14px">
		{#if tab === 'dados'}
			<Field label="Nome de exibição" id="p_name" error={form.errors.display_name}>
				<input class="inp" id="p_name" required maxlength="80" bind:value={f.display_name} />
			</Field>
			<div class="grid2">
				<Field label="Celular" id="p_phone"><input class="inp" id="p_phone" inputmode="tel" bind:value={f.phone} /></Field>
				<Field label="E-mail" id="p_email"><input class="inp" id="p_email" type="email" bind:value={f.email} /></Field>
			</div>
			<Field label="CPF ou CNPJ" id="p_doc" error={form.errors.document} help="Usado no contrato de parceria e nos recibos.">
				<input class="inp" id="p_doc" inputmode="numeric" bind:value={f.document} />
			</Field>
			<Field label="Apresentação na página do salão" id="p_bio"><textarea class="inp" id="p_bio" bind:value={f.bio}></textarea></Field>
			{#if multi && canEdit}
				<Field label="Unidade" id="p_unit" help="Agenda, comandas e caixa dela entram nesta unidade.">
					<select class="inp" id="p_unit" bind:value={f.unit_id}>
						{#each session.me?.units ?? [] as u (u.id)}<option value={u.id}>{u.name}</option>{/each}
					</select>
				</Field>
			{/if}
			<Field label="Cor na agenda" id="p_color" error={form.errors.color}><input class="inp" id="p_color" type="color" bind:value={f.color} style="height:40px;padding:4px" /></Field>
			{#if canEdit}
				<div class="list">
					<label class="li sw-row"><span class="grow">Atende pela agenda</span><input type="checkbox" class="sw" bind:checked={f.takes_appointments} /></label>
					<label class="li sw-row"><span class="grow">Aparece no agendamento online</span><input type="checkbox" class="sw" bind:checked={f.bookable_online} /></label>
					<label class="li sw-row"><span class="grow">Recebe comissão</span><input type="checkbox" class="sw" bind:checked={f.receives_commission} /></label>
					<label class="li sw-row"><span class="grow">Salão parceiro<small>Lei 13.352/2016: cota-parte em vez de comissão CLT</small></span><input type="checkbox" class="sw" bind:checked={f.is_partner} /></label>
					<label class="li sw-row"><span class="grow">Estoquista</span><input type="checkbox" class="sw" bind:checked={f.is_stockist} /></label>
					<label class="li sw-row"><span class="grow">Ativa</span><input type="checkbox" class="sw" bind:checked={f.active} /></label>
				</div>
				{#if users.length}
					<Field label="Acesso ao sistema" id="p_user" help="Liga a profissional a um login para ela ver a própria agenda e comissões.">
						<select class="inp" id="p_user" bind:value={f.user_id}>
							<option value={null}>Sem acesso</option>
							{#each users as u (u.id)}<option value={u.id}>{u.full_name} · {u.email}</option>{/each}
						</select>
					</Field>
				{/if}
			{/if}
		{:else if tab === 'pix' && editing}
			<PixKeyForm professionalId={editing.id} self={editing.id === session.me?.professional_id} />
		{:else}
			{#if form.errors.schedule}<div class="note" role="alert" style="color:var(--danger)">{form.errors.schedule}</div>{/if}
			<ScheduleEditor bind:days={f.schedule.days} />
		{/if}
	</form>
	{#snippet footer()}
		{#if tab !== 'pix'}
			{#if editing && session.can('team', 'delete')}<button class="btn danger" onclick={remove}>Excluir</button>{/if}
			<button class="btn pri" type="submit" form="fPro" disabled={form.busy}>{form.busy ? 'Salvando…' : 'Salvar'}</button>
		{/if}
	{/snippet}
</Inspector>
