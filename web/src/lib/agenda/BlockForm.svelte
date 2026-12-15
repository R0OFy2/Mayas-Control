<script lang="ts">
	// Bloqueio de horário de uma profissional ou do salão inteiro (AG-07).
	import { ApiError, del, post } from '#lib/api/client.ts';
	import type { AgendaBlock, AgendaPro } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { hm, parseHm } from '#lib/format.ts';
	import Field from '#lib/ui/Field.svelte';
	import { longDay } from './status.ts';

	let {
		preset,
		block,
		pros,
		onsaved
	}: {
		preset: { professional_id: string | null; date: string; start_min: number };
		block: AgendaBlock | null;
		pros: AgendaPro[];
		onsaved: () => void;
	} = $props();

	const own = $derived(!session.can('agenda', 'view_all') && session.me?.professional_id);
	// svelte-ignore state_referenced_locally
	let f = $state({
		professional_id: preset.professional_id ?? (own ? (session.me?.professional_id ?? '') : ''),
		date: preset.date,
		whole: false,
		start: hm(preset.start_min),
		end: hm(Math.min(preset.start_min + 60, 1440)),
		reason: '',
		repeat: false,
		count: 4
	});
	let errors = $state<Record<string, string>>({});
	let busy = $state(false);

	async function save(e: SubmitEvent) {
		e.preventDefault();
		const s = f.whole ? 0 : parseHm(f.start);
		const en = f.whole ? 1440 : parseHm(f.end);
		if (s == null || en == null) {
			errors = { end_min: 'Use o formato 00:00.' };
			return;
		}
		busy = true;
		errors = {};
		try {
			await post('/agenda/blocks', {
				professional_id: f.professional_id || null,
				date: f.date,
				start_min: s,
				end_min: en,
				reason: f.reason,
				recurrence: f.repeat ? { frequency: 'weekly', interval: 1, count: f.count } : null
			});
			toasts.show(f.repeat ? `Bloqueio criado para ${f.count} semanas` : 'Horário bloqueado');
			onsaved();
		} catch (e) {
			if (e instanceof ApiError && e.field) errors = { [e.field]: e.message };
			else toasts.error(e);
		} finally {
			busy = false;
		}
	}
	async function remove(series: boolean) {
		if (!block) return;
		if (!(await dialog.confirm('Remover bloqueio?', series ? 'Remove também as próximas repetições.' : 'O horário volta a ficar livre.', 'Remover'))) return;
		try {
			await del(`/agenda/blocks/${block.id}${series ? '?series=true' : ''}`);
			toasts.show('Bloqueio removido');
			onsaved();
		} catch (e) {
			toasts.error(e);
		}
	}
</script>

{#if block}
	<div class="stack">
		<div class="list card">
			<div class="li"><div class="grow">Motivo</div><span class="v">{block.reason}</span></div>
			<div class="li"><div class="grow">Quando</div><span class="v">{longDay(block.day)}, {hm(block.start_min)}–{hm(Math.min(block.end_min, 1440))}</span></div>
			<div class="li"><div class="grow">Quem</div><span class="v">{pros.find((p) => p.id === block.professional_id)?.display_name ?? 'Salão inteiro'}</span></div>
		</div>
		{#if session.can('agenda', 'edit')}
			<div class="row-flex">
				<button class="btn danger" onclick={() => remove(false)}>Remover bloqueio</button>
				{#if block.recurrence_id}<button class="btn" onclick={() => remove(true)}>Remover este e os próximos</button>{/if}
			</div>
		{/if}
	</div>
{:else}
	<form class="stack" onsubmit={save}>
		<Field label="Quem" id="bl-p">
			<select id="bl-p" class="inp" bind:value={f.professional_id}>
				{#if !own}<option value="">Salão inteiro (feriado, reforma)</option>{/if}
				{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
			</select>
		</Field>
		<Field label="Data" id="bl-d"><input id="bl-d" type="date" class="inp" bind:value={f.date} required /></Field>
		<label class="sw-row"><span>Dia inteiro</span><input type="checkbox" class="sw" bind:checked={f.whole} /></label>
		{#if !f.whole}
			<div class="grid2">
				<Field label="Das" id="bl-s"><input id="bl-s" class="inp" bind:value={f.start} /></Field>
				<Field label="Até" id="bl-e" error={errors.end_min}><input id="bl-e" class="inp" bind:value={f.end} /></Field>
			</div>
		{/if}
		<Field label="Motivo" id="bl-r" error={errors.reason}>
			<input id="bl-r" class="inp" bind:value={f.reason} placeholder="Ex.: curso, médico, feriado" />
		</Field>
		<label class="sw-row"><span>Repetir toda semana</span><input type="checkbox" class="sw" bind:checked={f.repeat} /></label>
		{#if f.repeat}
			<Field label="Quantas semanas" id="bl-c" error={errors.recurrence}><input id="bl-c" type="number" min="2" max="52" class="inp" bind:value={f.count} /></Field>
		{/if}
		<p class="help">Horário bloqueado não aparece no agendamento online e só aceita encaixe.</p>
		<button class="btn pri" disabled={busy}>Bloquear</button>
	</form>
{/if}
