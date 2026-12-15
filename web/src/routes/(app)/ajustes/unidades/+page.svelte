<script lang="ts">
	// Multiunidade (PL-04): cadastro das unidades do salão.
	import { get, post, put, del, ApiError } from '#lib/api/client.ts';
	import type { UnitRow, UnitsView } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let view = $state<UnitsView | null>(null);
	let failed = $state('');
	let open = $state(false);
	let editing = $state<UnitRow | null>(null);
	let f = $state(blank());
	const form = new FormState();

	function blank() {
		return { name: '', phone: '', street: '', number: '', district: '', city: '', state: '', zip: '' };
	}

	async function load() {
		failed = '';
		try {
			view = await get<UnitsView>('/units');
		} catch (e) {
			failed = e instanceof ApiError ? e.message : 'Não foi possível carregar as unidades.';
		}
	}
	$effect(() => { load(); });

	const atLimit = $derived(!!view && view.max_units !== null && view.units.length >= view.max_units);

	function edit(u: UnitRow | null) {
		editing = u;
		const a = u?.address ?? {};
		f = u
			? { name: u.name, phone: u.phone ?? '', street: a.street ?? '', number: a.number ?? '', district: a.district ?? '', city: a.city ?? '', state: a.state ?? '', zip: a.zip ?? '' }
			: blank();
		open = true;
	}

	async function save(e: Event) {
		e.preventDefault();
		const body = {
			name: f.name, phone: f.phone || null,
			address: { street: f.street, number: f.number, district: f.district, city: f.city, state: f.state, zip: f.zip }
		};
		const r = await form.run(
			() => (editing ? put(`/units/${editing.id}`, { ...body, version: editing.version }) : post('/units', body)),
			editing ? 'Unidade salva' : 'Unidade criada'
		);
		if (r) {
			open = false;
			await Promise.all([load(), session.load()]);
		}
	}

	async function archive() {
		if (!editing) return;
		if (!(await dialog.confirm(`Arquivar ${editing.name}?`, 'O histórico de comandas, caixa e estoque continua nos relatórios. A unidade some das escolhas.', 'Arquivar'))) return;
		const r = await form.run(() => del(`/units/${editing!.id}`).then(() => true), 'Unidade arquivada');
		if (r) {
			if (localStorage.getItem('unit') === editing.id) localStorage.removeItem('unit');
			open = false;
			await Promise.all([load(), session.load()]);
		}
	}

	const addr = (u: UnitRow) => [u.address.street && `${u.address.street}${u.address.number ? ', ' + u.address.number : ''}`, u.address.city].filter(Boolean).join(' · ');
</script>

<Page title="Unidades" subtitle="Cada unidade tem a própria agenda, caixa e estoque; os relatórios somam tudo">
	{#snippet actions()}
		<span class="sp"></span>
		{#if view?.can_manage}
			<button class="btn pri" onclick={() => edit(null)} disabled={atLimit} title={atLimit ? 'Disponível no plano Rede' : ''}><Icon name="plus" />Nova unidade</button>
		{/if}
	{/snippet}
	{#if failed}
		<Empty text={failed}><button class="btn" onclick={load}>Tentar de novo</button></Empty>
	{:else if view}
		{#if atLimit && view.can_manage}
			<div class="note" role="status" style="margin-bottom:14px">
				<b>Seu plano tem uma unidade.</b> Para abrir outras unidades com agenda, caixa e estoque separados e relatório consolidado, mude para o plano Rede.
				{#if session.me?.is_owner}<a href="/ajustes/assinatura">Ver planos</a>{/if}
			</div>
		{/if}
		<div class="list card">
			{#each view.units as u (u.id)}
				<button class="li" style="text-align:left;width:100%" onclick={() => view?.can_manage && edit(u)} disabled={!view.can_manage}>
					<span class="ico"><Icon name="home" /></span>
					<span class="grow"><b>{u.name}</b>{#if view.current === u.id}<span class="tag" style="margin-left:6px">em uso</span>{/if}
						<span class="sec" style="display:block">{addr(u) || 'Sem endereço'}{u.phone ? ' · ' + u.phone : ''}</span></span>
					<span class="sec">{u.professionals} {u.professionals === 1 ? 'profissional' : 'profissionais'}{u.open_cash ? ' · caixa aberto' : ''}</span>
					{#if view.can_manage}<Icon name="r" />{/if}
				</button>
			{/each}
		</div>
		<p class="sec" style="margin-top:12px">Escolha a unidade em uso no topo da barra lateral. Quem trabalha em uma só unidade é definido em <a href="/ajustes/acessos">Acessos ao sistema</a>; a unidade de cada profissional, em <a href="/equipe">Equipe</a>.</p>
	{:else}
		<div class="sec">Carregando…</div>
	{/if}
</Page>

<Inspector bind:open title={editing ? editing.name : 'Nova unidade'} subtitle={editing ? 'Dados da unidade' : 'Nasce sem profissionais, caixa ou estoque'}>
	<form id="fUnit" onsubmit={save} style="display:grid;gap:14px">
		<Field label="Nome" id="un_name" error={form.errors.name}><input class="inp" id="un_name" required maxlength="80" bind:value={f.name} placeholder="Ex.: Unidade Centro" /></Field>
		<Field label="Telefone" id="un_phone" error={form.errors.phone} help="Com DDD. Aparece nos recibos desta unidade."><input class="inp" id="un_phone" inputmode="tel" bind:value={f.phone} /></Field>
		<div class="grid2">
			<Field label="Rua" id="un_street"><input class="inp" id="un_street" bind:value={f.street} /></Field>
			<Field label="Número" id="un_num"><input class="inp" id="un_num" bind:value={f.number} /></Field>
		</div>
		<div class="grid2">
			<Field label="Bairro" id="un_dist"><input class="inp" id="un_dist" bind:value={f.district} /></Field>
			<Field label="CEP" id="un_zip"><input class="inp" id="un_zip" inputmode="numeric" bind:value={f.zip} /></Field>
		</div>
		<div class="grid2">
			<Field label="Cidade" id="un_city"><input class="inp" id="un_city" bind:value={f.city} /></Field>
			<Field label="UF" id="un_uf"><input class="inp" id="un_uf" maxlength="2" bind:value={f.state} /></Field>
		</div>
		{#if editing}
			<div class="note sec">Para arquivar, a unidade não pode ter profissionais ativas, caixa aberto nem produtos com saldo.</div>
		{/if}
	</form>
	{#snippet footer()}
		{#if editing && (view?.units.length ?? 0) > 1}<button class="btn danger" onclick={archive} disabled={form.busy}>Arquivar</button>{/if}
		<button class="btn pri" type="submit" form="fUnit" disabled={form.busy}>{form.busy ? 'Salvando…' : 'Salvar'}</button>
	{/snippet}
</Inspector>
