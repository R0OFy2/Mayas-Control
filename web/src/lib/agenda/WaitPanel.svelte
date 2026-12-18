<script lang="ts">
	// Lista de espera (AG-12): quem quer um horário que ainda não existe.
	import { ApiError, get, post, qs, uuid7 } from '#lib/api/client.ts';
	import type { AgendaPro, Client, Service, WaitEntry } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dateTimeBR, phoneBR } from '#lib/format.ts';
	import Field from '#lib/ui/Field.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import { PERIOD, addDays, ddmm } from './status.ts';

	let { services, pros, today }: { services: Service[]; pros: AgendaPro[]; today: string } = $props();

	let list = $state<WaitEntry[]>([]);
	let loaded = $state(false);
	let adding = $state(false);
	async function load() {
		list = await get<WaitEntry[]>('/agenda/waitlist').catch(() => []);
		loaded = true;
	}
	$effect(() => {
		load();
	});

	// svelte-ignore state_referenced_locally
	let f = $state({ client: null as Client | null, service_id: '', professional_id: '', from_date: today, to_date: addDays(today, 14), period: 'any', notes: '' });
	let q = $state('');
	let found = $state<Client[]>([]);
	$effect(() => {
		const term = q.trim();
		if (term.length < 2) {
			found = [];
			return;
		}
		const t = setTimeout(async () => (found = await get<Client[]>(`/clients${qs({ q: term, limit: 6 })}`).catch(() => [])), 180);
		return () => clearTimeout(t);
	});
	let errors = $state<Record<string, string>>({});

	async function add(e: SubmitEvent) {
		e.preventDefault();
		if (!f.client) {
			errors = { client_id: 'Escolha o cliente.' };
			return;
		}
		try {
			list = await post<WaitEntry[]>('/agenda/waitlist', {
				id: uuid7(),
				client_id: f.client.id,
				service_id: f.service_id || services.find((s) => s.active)?.id,
				professional_id: f.professional_id || null,
				from_date: f.from_date,
				to_date: f.to_date,
				period: f.period,
				notes: f.notes
			});
			toasts.show(`${f.client.full_name.split(' ')[0]} entrou na lista de espera`);
			adding = false;
			f.client = null;
			errors = {};
		} catch (e) {
			if (e instanceof ApiError && e.field) errors = { [e.field]: e.message };
			else toasts.error(e);
		}
	}
	async function setStatus(w: WaitEntry, status: 'cancelled' | 'waiting') {
		try {
			list = await post<WaitEntry[]>(`/agenda/waitlist/${w.id}/status`, { status });
			toasts.show(status === 'cancelled' ? 'Removido da lista de espera' : 'Voltou para a fila');
		} catch (e) {
			toasts.error(e);
		}
	}
	const proName = (id: string | null) => pros.find((p) => p.id === id)?.display_name ?? 'Qualquer profissional';
</script>

<div class="stack">
	<p class="help" style="margin:0">
		Quando um horário que serve a alguém da lista abrir (cancelamento, falta ou remarcação), o sistema manda um link pelo WhatsApp. Quem confirmar primeiro leva.
	</p>
	{#if session.can('agenda', 'create')}
		{#if !adding}
			<button class="btn" onclick={() => (adding = true)}><Icon name="plus" />Adicionar à lista</button>
		{:else}
			<form class="stack card" style="padding:12px" onsubmit={add}>
				<Field label="Cliente" id="wl-c" error={errors.client_id}>
					{#if f.client}
						<div class="row-flex"><b style="flex:1">{f.client.full_name}</b><button type="button" class="btn ghost" onclick={() => (f.client = null)}>Trocar</button></div>
					{:else}
						<input id="wl-c" class="inp" bind:value={q} placeholder="Nome ou telefone" autocomplete="off" />
						{#each found as c (c.id)}
							<button type="button" class="li" onclick={() => { f.client = c; q = ''; }}><div class="grow">{c.full_name}<small>{phoneBR(c.phone)}</small></div></button>
						{/each}
					{/if}
				</Field>
				<Field label="Serviço" id="wl-s" error={errors.service_id}>
					<select id="wl-s" class="inp" bind:value={f.service_id}>
						{#each services.filter((s) => s.active) as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
					</select>
				</Field>
				<Field label="Profissional" id="wl-p">
					<select id="wl-p" class="inp" bind:value={f.professional_id}>
						<option value="">Qualquer uma</option>
						{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
					</select>
				</Field>
				<div class="grid2">
					<Field label="De" id="wl-f"><input id="wl-f" type="date" class="inp" bind:value={f.from_date} /></Field>
					<Field label="Até" id="wl-t" error={errors.to_date}><input id="wl-t" type="date" class="inp" bind:value={f.to_date} /></Field>
				</div>
				<Field label="Período" id="wl-pe">
					<select id="wl-pe" class="inp" bind:value={f.period}>
						{#each Object.entries(PERIOD) as [k, v] (k)}<option value={k}>{v}</option>{/each}
					</select>
				</Field>
				<div class="row-flex"><button type="button" class="btn" onclick={() => (adding = false)}>Cancelar</button><button class="btn pri">Adicionar</button></div>
			</form>
		{/if}
	{/if}

	{#if !loaded}
		<div class="skeleton" style="height:120px"></div>
	{:else if !list.length}
		<div class="empty">Ninguém na lista de espera.</div>
	{:else}
		<div class="list card">
			{#each list as w (w.id)}
				<div class="li">
					<div class="grow">
						{w.client_name} · {w.service_name}
						<small>
							{proName(w.professional_id)} · {ddmm(w.from_date)} a {ddmm(w.to_date)} · {PERIOD[w.period]}
							{#if w.status === 'offered'}<br />Oferta enviada {dateTimeBR(w.offered_at)} para {dateTimeBR(w.offer_starts_at)}{/if}
						</small>
					</div>
					<span class="tag"><i style="background:{w.status === 'offered' ? 'var(--st-agu)' : 'var(--st-nc)'}"></i>{w.status === 'offered' ? 'Oferta enviada' : 'Aguardando'}</span>
					{#if session.can('agenda', 'edit')}
						{#if w.status === 'offered'}
							<button class="btn icon ghost" aria-label="Devolver {w.client_name} para a fila" onclick={() => setStatus(w, 'waiting')}><Icon name="undo" /></button>
						{/if}
						<button class="btn icon ghost" aria-label="Remover {w.client_name}" onclick={() => setStatus(w, 'cancelled')}><Icon name="x" /></button>
					{/if}
				</div>
			{/each}
		</div>
	{/if}
</div>
