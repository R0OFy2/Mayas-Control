<script lang="ts" module>
	export type Draft = {
		id?: string;
		version?: number;
		client: { id: string; name: string; phone?: string | null } | null;
		notes: string;
		status: 'unconfirmed' | 'confirmed';
		origin: string;
		items: { id?: string; service_id: string; professional_id: string; date: string; start_min: number; duration_min: number; price_cents: number | null }[];
		repeat: boolean;
		recurrence: { frequency: 'weekly' | 'monthly'; interval: number; count: number };
	};
</script>

<script lang="ts">
	import { ApiError, get, post, put, qs, uuid7 } from '#lib/api/client.ts';
	import { isQueued, postQueued } from '#lib/offline/queue.svelte.ts';
	import { busyOf } from '#lib/offline/replica.ts';
	import { slotClash } from '#lib/offline/sync.ts';
	import type { AgendaPro, AppointmentDetail, Client, ProSlots, Service } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { brl, hm, parseHm, phoneBR } from '#lib/format.ts';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import { ddmm } from './status.ts';

	let {
		draft = $bindable(),
		services,
		pros,
		onsaved,
		onqueued,
		formId = 'appt-form'
	}: {
		draft: Draft;
		services: Service[];
		pros: AgendaPro[];
		onsaved: (d: AppointmentDetail, ids: string[], deposit?: number | null) => void;
		/** Sem internet: o agendamento ficou guardado no aparelho. */
		onqueued?: () => void;
		formId?: string;
	} = $props();

	const active = $derived(services.filter((s) => s.active));
	const svc = (id: string) => services.find((s) => s.id === id);

	// ---- cliente ----
	let q = $state('');
	let found = $state<Client[]>([]);
	let searching = 0;
	$effect(() => {
		const term = q.trim();
		if (term.length < 2) {
			found = [];
			return;
		}
		const my = ++searching;
		const t = setTimeout(async () => {
			const r = await get<Client[]>(`/clients${qs({ q: term, limit: 6 })}`).catch(() => []);
			if (my === searching) found = r;
		}, 180);
		return () => clearTimeout(t);
	});

	// ---- itens ----
	function addItem() {
		const last = draft.items.at(-1);
		const s = active[0];
		draft.items.push({
			service_id: s?.id ?? '',
			professional_id: last?.professional_id ?? pros[0]?.id ?? '',
			date: last?.date ?? new Date().toISOString().slice(0, 10),
			start_min: last ? last.start_min + last.duration_min : 600,
			duration_min: s?.duration_min ?? 60,
			price_cents: null
		});
	}
	function pickService(i: number, id: string) {
		const it = draft.items[i]!;
		it.service_id = id;
		it.duration_min = svc(id)?.duration_min ?? it.duration_min;
		it.price_cents = null;
	}

	// ---- horários livres do primeiro serviço ----
	let slots = $state<ProSlots | null>(null);
	$effect(() => {
		const it = draft.items[0];
		if (!it?.service_id || !it.professional_id || !it.date) return;
		const p = qs({ date: it.date, service_id: it.service_id, professional_id: it.professional_id });
		let live = true;
		get<ProSlots[]>(`/agenda/availability${p}`)
			.then((r) => live && (slots = r[0] ?? null))
			.catch(() => live && (slots = null));
		return () => (live = false);
	});

	// ---- recorrência ----
	let preview = $state<{ date: string; clash: string | null }[]>([]);
	async function runPreview() {
		preview = await post('/agenda/recurrence/preview', { items: body(false).items, recurrence: draft.recurrence, except: draft.id ?? null });
	}

	// ---- envio ----
	let busy = $state(false);
	let errors = $state<Record<string, string>>({});
	let clash = $state('');
	const canFit = $derived(session.can('agenda', 'special'));

	function body(fit: boolean) {
		return {
			id: draft.id ?? uuid7(),
			version: draft.version,
			client_id: draft.client?.id ?? null,
			notes: draft.notes,
			status: draft.status,
			origin: draft.origin,
			fit_in: fit,
			recurrence: draft.repeat && !draft.id ? draft.recurrence : null,
			items: draft.items.map((i) => ({
				id: i.id,
				service_id: i.service_id,
				professional_id: i.professional_id,
				date: i.date,
				start_min: i.start_min,
				duration_min: i.duration_min,
				price_cents: i.price_cents
			}))
		};
	}

	export async function submit(fit = false) {
		busy = true;
		errors = {};
		clash = '';
		try {
			if (draft.id) {
				const d = await put<AppointmentDetail>(`/agenda/appointments/${draft.id}`, body(fit));
				onsaved(d, [d.id]);
			} else {
				const b = body(fit);
				// Sem internet: confere o horário na cópia local, com a mesma conta do servidor.
				if (!fit && typeof navigator !== 'undefined' && !navigator.onLine) {
					for (const it of draft.items) {
						const busy = await busyOf(it.professional_id, it.date);
						const dur = it.duration_min ?? svc(it.service_id)?.duration_min ?? 30;
						if (await slotClash(busy, it.start_min, dur)) {
							clash = 'Este horário já está ocupado na cópia da agenda deste aparelho. Escolha outro ou encaixe.';
							return;
						}
					}
				}
				const r = await postQueued<{ ids: string[]; appointment: AppointmentDetail; deposit_requested_cents: number | null }>('/agenda/appointments', b, `Agendamento · ${draft.client?.name ?? 'sem cliente'} · ${ddmm(draft.items[0]?.date ?? '')} ${hm(draft.items[0]?.start_min ?? 0)}`);
				if (isQueued(r)) onqueued?.();
				else onsaved(r.appointment, r.ids, r.deposit_requested_cents);
			}
		} catch (e) {
			if (e instanceof ApiError && e.code === 'clash') clash = e.message;
			else if (e instanceof ApiError && e.field) errors = { [e.field]: e.message };
			else errors = { form: e instanceof Error ? e.message : 'Não foi possível salvar.' };
		} finally {
			busy = false;
		}
	}

	const total = $derived(draft.items.reduce((s, i) => s + (i.price_cents ?? svc(i.service_id)?.price_cents ?? 0), 0));
</script>

<form
	id={formId}
	class="stack"
	onsubmit={(e) => {
		e.preventDefault();
		submit(false);
	}}
>
	<div class="field">
		<label for="ap-cli">Cliente</label>
		{#if draft.client}
			<div class="row-flex">
				<span class="av" aria-hidden="true">{draft.client.name.slice(0, 1)}</span>
				<div style="flex:1"><b>{draft.client.name}</b>{#if draft.client.phone}<div class="sec">{phoneBR(draft.client.phone)}</div>{/if}</div>
				<button type="button" class="btn ghost" onclick={() => (draft.client = null)}>Trocar</button>
			</div>
		{:else}
			<input id="ap-cli" class="inp" placeholder="Nome, telefone ou CPF" bind:value={q} autocomplete="off" />
			{#if found.length}
				<div class="list" role="listbox" aria-label="Clientes encontrados">
					{#each found as c (c.id)}
						<button
							type="button"
							class="li"
							role="option"
							aria-selected="false"
							onclick={() => {
								draft.client = { id: c.id, name: c.full_name, phone: c.phone };
								q = '';
							}}
						>
							<div class="grow">{c.full_name}<small>{phoneBR(c.phone)}</small></div>
						</button>
					{/each}
				</div>
			{:else if q.trim().length >= 2}
				<span class="help">Nenhum cliente com esse termo. Cadastre em Clientes ou agende sem cliente.</span>
			{/if}
		{/if}
		{#if errors.client_id}<span class="err" role="alert">{errors.client_id}</span>{/if}
	</div>

	<div>
		<div class="lh">Serviços</div>
		{#each draft.items as it, i (i)}
			<fieldset class="card" style="padding:12px;margin:0 0 8px;border:1px solid var(--sep)">
				<legend class="sr">Serviço {i + 1}</legend>
				<Field label="Serviço" id="ap-s{i}" error={i === 0 ? errors.service_id : ''}>
					<select id="ap-s{i}" class="inp" value={it.service_id} onchange={(e) => pickService(i, e.currentTarget.value)}>
						{#each active as s (s.id)}<option value={s.id}>{s.name} · {s.duration_min} min · {brl(s.price_cents)}</option>{/each}
					</select>
				</Field>
				<Field label="Profissional" id="ap-p{i}" error={i === 0 ? errors.professional_id : ''}>
					<select id="ap-p{i}" class="inp" bind:value={it.professional_id}>
						{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
					</select>
				</Field>
				<div style="display:grid;grid-template-columns:1.3fr 1fr 1fr;gap:8px">
					<Field label="Data" id="ap-d{i}" error={i === 0 ? errors.date : ''}>
						<input id="ap-d{i}" type="date" class="inp" bind:value={it.date} required />
					</Field>
					<Field label="Início" id="ap-h{i}" error={i === 0 ? errors.start_min : ''}>
						<input
							id="ap-h{i}"
							class="inp"
							inputmode="numeric"
							value={hm(it.start_min)}
							onchange={(e) => {
								const v = parseHm(e.currentTarget.value);
								if (v != null) it.start_min = v;
								e.currentTarget.value = hm(it.start_min);
							}}
						/>
					</Field>
					<Field label="Duração" id="ap-m{i}" error={i === 0 ? errors.duration_min : ''}>
						<input id="ap-m{i}" type="number" min="5" step="5" class="inp" bind:value={it.duration_min} />
					</Field>
				</div>
				<div class="row-flex" style="align-items:flex-end">
					<div style="flex:1">
						<Field label="Preço" id="ap-v{i}" help="Vazio usa o preço do serviço">
							<Money id="ap-v{i}" bind:value={it.price_cents} nullable placeholder={brl(svc(it.service_id)?.price_cents ?? 0)} />
						</Field>
					</div>
					{#if draft.items.length > 1}
						<button type="button" class="btn ghost" onclick={() => draft.items.splice(i, 1)} aria-label="Remover serviço {i + 1}">
							<Icon name="trash" />
						</button>
					{/if}
				</div>
				{#if i === 0 && slots}
					<div class="sec" style="margin-top:4px">Livres neste dia com {slots.display_name}:</div>
					{#if slots.starts.length}
						<div class="tags" style="margin-top:6px">
							{#each slots.starts.slice(0, 16) as s (s)}
								<button type="button" class="chip" aria-pressed={it.start_min === s} onclick={() => (it.start_min = s)}>{hm(s)}</button>
							{/each}
						</div>
					{:else}
						<div class="sec">Nenhum horário livre. Tente outro dia ou profissional, ou a lista de espera.</div>
					{/if}
				{/if}
			</fieldset>
		{/each}
		<button type="button" class="btn" onclick={addItem}><Icon name="plus" />Adicionar serviço</button>
	</div>

	{#if !draft.id}
		<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
			<Field label="Status" id="ap-st">
				<select id="ap-st" class="inp" bind:value={draft.status}>
					<option value="unconfirmed">Não confirmado</option>
					<option value="confirmed">Confirmado</option>
				</select>
			</Field>
			<Field label="Origem" id="ap-or">
				<select id="ap-or" class="inp" bind:value={draft.origin}>
					<option value="reception">Recepção</option>
					<option value="whatsapp">WhatsApp</option>
					<option value="phone">Telefone</option>
				</select>
			</Field>
		</div>
		<label class="sw-row"><span>Repetir (recorrência)</span><input type="checkbox" class="sw" bind:checked={draft.repeat} /></label>
		{#if draft.repeat}
			<div style="display:grid;grid-template-columns:1.2fr 1fr 1fr;gap:8px">
				<Field label="Frequência" id="ap-rf">
					<select id="ap-rf" class="inp" bind:value={draft.recurrence.frequency}>
						<option value="weekly">Semanal</option>
						<option value="monthly">Mensal</option>
					</select>
				</Field>
				<Field label="A cada" id="ap-ri" help={draft.recurrence.frequency === 'weekly' ? 'semanas' : 'meses'}>
					<input id="ap-ri" type="number" min="1" max="12" class="inp" bind:value={draft.recurrence.interval} />
				</Field>
				<Field label="Vezes" id="ap-rc" error={errors.recurrence}>
					<input id="ap-rc" type="number" min="2" max="52" class="inp" bind:value={draft.recurrence.count} />
				</Field>
			</div>
			<button type="button" class="btn" onclick={runPreview}><Icon name="repeat" />Ver datas</button>
			{#if preview.length}
				<div class="list">
					{#each preview as p (p.date)}
						<div class="li"><div class="grow">{ddmm(p.date)}{#if p.clash}<small>{p.clash}</small>{/if}</div><span class="tag"><i style="background:{p.clash ? 'var(--st-agu)' : 'var(--st-conf)'}"></i>{p.clash ? 'Conflito' : 'Livre'}</span></div>
					{/each}
				</div>
			{/if}
		{/if}
	{/if}

	<Field label="Observações" id="ap-no">
		<textarea id="ap-no" class="inp" rows="2" bind:value={draft.notes} placeholder="Ex.: traz foto de referência"></textarea>
	</Field>

	<div class="row-flex"><span class="sec" style="flex:1">Total previsto</span><b class="money">{brl(total)}</b></div>

	{#if clash}
		<div class="banner warn" role="alert" style="flex-direction:column;align-items:flex-start">
			<p style="margin:0 0 8px">{clash}</p>
			{#if canFit}
				<button type="button" class="btn" disabled={busy} onclick={() => submit(true)}>Agendar como encaixe</button>
			{:else}
				<p class="sec" style="margin:0">Seu perfil não permite encaixe. Escolha outro horário.</p>
			{/if}
		</div>
	{/if}
	{#if errors.form || errors.items}<div class="banner err" role="alert">{errors.form || errors.items}</div>{/if}
	<input type="submit" hidden disabled={busy} />
</form>
