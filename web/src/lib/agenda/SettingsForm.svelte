<script lang="ts">
	// Configurações da grade, cores de status e regras do agendamento online.
	import { ApiError, put } from '#lib/api/client.ts';
	import type { AgendaSettings, ApptStatus } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { hm, parseHm } from '#lib/format.ts';
	import Field from '#lib/ui/Field.svelte';
	import { STATUS } from './status.ts';

	let { value, onsaved }: { value: AgendaSettings; onsaved: () => void } = $props();
	// svelte-ignore state_referenced_locally
	let f = $state({ ...value, status_colors: { ...value.status_colors }, open: hm(value.day_start_min), close: hm(Math.min(value.day_end_min, 1439)) });
	let errors = $state<Record<string, string>>({});
	const defaults: Record<ApptStatus, string> = {
		unconfirmed: '#0A84FF', confirmed: '#34C759', waiting: '#FF9F0A', in_service: '#AF52DE', billed: '#8E8E93', cancelled: '#FF3B30', no_show: '#FF3B30'
	};

	async function save(e: SubmitEvent) {
		e.preventDefault();
		const s = parseHm(f.open);
		const en = parseHm(f.close);
		if (s == null || en == null) {
			errors = { day_end_min: 'Use o formato 00:00.' };
			return;
		}
		const { open: _o, close: _c, ...rest } = f;
		try {
			await put('/agenda/settings', { ...rest, day_start_min: s, day_end_min: en });
			toasts.show('Agenda configurada');
			onsaved();
		} catch (e) {
			if (e instanceof ApiError && e.field) errors = { [e.field]: e.message };
			else toasts.error(e);
		}
	}
</script>

<form class="stack" onsubmit={save}>
	<div class="grid2">
		<Field label="Abre às" id="cf-o"><input id="cf-o" class="inp" bind:value={f.open} /></Field>
		<Field label="Fecha às" id="cf-c" error={errors.day_end_min}><input id="cf-c" class="inp" bind:value={f.close} /></Field>
	</div>
	<Field label="Intervalo dos horários" id="cf-s" error={errors.slot_min} help="Passo dos horários livres e do agendamento online">
		<select id="cf-s" class="inp" bind:value={f.slot_min}>
			{#each [5, 10, 15, 20, 30, 60] as m (m)}<option value={m}>{m} minutos</option>{/each}
		</select>
	</Field>
	<div>
		<div class="lh">Cores dos status</div>
		<div class="list card">
			{#each Object.keys(STATUS) as k (k)}
				{@const key = k as ApptStatus}
				<label class="li"><span class="grow">{STATUS[key].label}</span>
					<input type="color" value={f.status_colors[key] ?? defaults[key]} oninput={(e) => (f.status_colors[key] = e.currentTarget.value.toUpperCase())} aria-label="Cor de {STATUS[key].label}" />
				</label>
			{/each}
		</div>
		{#if errors.status_colors}<span class="err" role="alert">{errors.status_colors}</span>{/if}
	</div>
	<div>
		<div class="lh">Agendamento online</div>
		<Field label="Antecedência mínima (minutos)" id="cf-n" error={errors.online_min_notice_min}>
			<input id="cf-n" type="number" min="0" class="inp" bind:value={f.online_min_notice_min} />
		</Field>
		<Field label="Até quantos dias à frente" id="cf-m"><input id="cf-m" type="number" min="1" max="365" class="inp" bind:value={f.online_max_days} /></Field>
		<Field label="Cancelamento pelo cliente até (horas antes)" id="cf-h"><input id="cf-h" type="number" min="0" max="168" class="inp" bind:value={f.online_cancel_hours} /></Field>
	</div>
	<button class="btn pri">Salvar</button>
</form>
