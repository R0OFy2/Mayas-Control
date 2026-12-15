<script lang="ts">
	// Regras da previsão de falta e do sinal automático (AG-15).
	import { ApiError, get, put } from '#lib/api/client.ts';
	import type { NoShowSettings, NoShowView } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Field from '#lib/ui/Field.svelte';

	let v = $state<NoShowView | null>(null);
	let f = $state<NoShowSettings | null>(null);
	let errors = $state<Record<string, string>>({});
	let failed = $state(false);
	let busy = $state(false);

	async function load() {
		try {
			v = await get<NoShowView>('/agenda/noshow');
			f = { ...v.settings };
			failed = false;
		} catch {
			failed = true;
		}
	}
	load();

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (!f) return;
		busy = true;
		errors = {};
		try {
			v = await put<NoShowView>('/agenda/noshow', f);
			f = { ...v.settings };
			toasts.show(f.enabled ? 'Previsão de falta ligada' : 'Previsão de falta desligada');
		} catch (e) {
			if (e instanceof ApiError && e.field) errors = { [e.field]: e.message };
			else toasts.error(e);
		} finally {
			busy = false;
		}
	}

	const steps = (a: number, b: number) => Array.from({ length: (b - a) / 5 + 1 }, (_, k) => (a + k * 5) * 100);
	const canEdit = session.can('settings', 'edit');
</script>

<div class="lh">Previsão de falta</div>
{#if failed}
	<p class="sec">Não foi possível carregar. <button class="btn ghost sm" onclick={load}>Tentar de novo</button></p>
{:else if !v || !f}
	<div class="skeleton" style="height:120px"></div>
{:else}
	<form class="stack" onsubmit={save}>
		<p class="sec" style="margin:0">
			O sistema estima a chance de cada cliente faltar pelo histórico dela (faltas e cancelamentos em cima da hora) e marca na agenda quem tem risco alto.
			{#if v.salon_total > 0}Nos últimos 12 meses, o salão teve {(v.salon_bp / 100).toLocaleString('pt-BR', { maximumFractionDigits: 1 })}% de faltas em {v.salon_total} atendimentos.{/if}
		</p>
		<label class="sw-row"><span>Ligar previsão e sinal por risco</span><input type="checkbox" class="sw" bind:checked={f.enabled} disabled={!canEdit} /></label>
		{#if f.enabled}
			<div class="grid2">
				<Field label="Pedir sinal a partir de" id="ns-t" error={errors.threshold_bp} help="Chance de falta estimada">
					<select id="ns-t" class="inp" bind:value={f.threshold_bp} disabled={!canEdit}>
						{#each steps(10, 90) as bp (bp)}<option value={bp}>{bp / 100}%</option>{/each}
					</select>
				</Field>
				<Field label="Valor do sinal" id="ns-d" error={errors.deposit_bp} help="Do total do agendamento">
					<select id="ns-d" class="inp" bind:value={f.deposit_bp} disabled={!canEdit}>
						{#each steps(5, 100) as bp (bp)}<option value={bp}>{bp / 100}%</option>{/each}
					</select>
				</Field>
			</div>
			<Field label="Só para quem já tem pelo menos" id="ns-m" error={errors.min_visits} help="Agendamentos no histórico; quem é nova não paga sinal por causa da previsão">
				<input id="ns-m" type="number" min="0" max="20" class="inp" bind:value={f.min_visits} disabled={!canEdit} />
			</Field>
			<label class="sw-row"><span>Ao marcar pela recepção, já enviar a cobrança pelo WhatsApp</span><input type="checkbox" class="sw" bind:checked={f.auto_request} disabled={!canEdit} /></label>
			<p class="sec" style="margin:0">Na reserva online, quem passar do limite não pode escolher “pagar no salão”. Pela recepção, o sinal não pago no prazo não cancela o horário: a equipe recebe um aviso e decide.</p>
			{#if !v.pix_ready && !v.card_ready}
				<div class="banner warn" role="status" style="border-radius:10px">Para cobrar sinal, cadastre a chave Pix ou uma forma de cartão em Ajustes &gt; Financeiro. Sem isso, a agenda só mostra o risco.</div>
			{/if}
		{/if}
		{#if canEdit}<button class="btn" disabled={busy}>Salvar previsão de falta</button>{/if}
	</form>
{/if}
