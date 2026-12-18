<script lang="ts">
	// Previsão de falta do agendamento (AG-15): risco, motivos e pedido de sinal.
	import { get, post } from '#lib/api/client.ts';
	import type { AppointmentRisk } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateTimeBR } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';

	let { id, onchanged }: { id: string; onchanged: () => void } = $props();

	let r = $state<AppointmentRisk | null>(null);
	let failed = $state(false);
	let busy = $state(false);

	async function load() {
		try {
			r = await get<AppointmentRisk>(`/agenda/appointments/${id}/risk`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void id;
		r = null;
		load();
	});

	async function ask(method: 'pix' | 'card') {
		busy = true;
		try {
			const x = await post<{ amount_cents: number }>(`/agenda/appointments/${id}/deposit`, { method });
			toasts.show(`Sinal de ${brl(x.amount_cents)} pedido pelo WhatsApp`);
			await load();
			onchanged();
		} catch (e) {
			toasts.error(e);
		} finally {
			busy = false;
		}
	}

	const BAND = { low: 'Baixo', medium: 'Médio', high: 'Alto' } as const;
	const COLOR = { low: 'var(--st-conf)', medium: 'var(--st-agu)', high: 'var(--danger)' } as const;
	const open = $derived(!r?.deposit || r.deposit.status === 'expired');
</script>

{#if failed}
	<p class="sec">Não foi possível calcular o risco de falta. <button class="btn ghost sm" onclick={load}>Tentar de novo</button></p>
{:else if r && r.enabled}
	<div class="rc card" aria-label="Previsão de falta">
		<div class="row-flex">
			<div class="grow">
				<div class="lh" style="margin:0">Risco de falta</div>
				<div class="big"><b>{Math.round(r.bp / 100)}%</b> <span class="tag"><i style="background:{COLOR[r.band]}"></i>{BAND[r.band]}</span></div>
			</div>
			<small class="sec" style="text-align:right">{r.history.attended} {r.history.attended === 1 ? 'veio' : 'vieram'} · {r.history.no_show} {r.history.no_show === 1 ? 'falta' : 'faltas'}<br />{r.history.late_cancel} cancel. em cima da hora</small>
		</div>
		{#if r.reasons.length}
			<ul class="why">{#each r.reasons as x, k (k)}<li>{x}</li>{/each}</ul>
		{/if}
		{#if r.deposit}
			<p class="dep" role="status">
				<Icon name={r.deposit.method === 'pix' ? 'pix' : 'card'} />
				{#if r.deposit.status === 'paid'}
					Sinal de {brl(r.deposit.amount_cents)} pago{r.deposit.paid_at ? ` em ${dateTimeBR(r.deposit.paid_at)}` : ''}. Vira crédito da cliente.
				{:else if r.deposit.status === 'pending'}
					Sinal de {brl(r.deposit.amount_cents)} aguardando pagamento até {dateTimeBR(r.deposit.expires_at)}.
				{:else}
					O sinal de {brl(r.deposit.amount_cents)} venceu sem pagamento. O horário continua marcado.
				{/if}
			</p>
		{/if}
		{#if open && session.can('agenda', 'edit') && r.deposit_cents > 0}
			<p class="sec" style="margin:0">{r.requires_deposit ? `Pelas regras do salão, este horário pede sinal de ${brl(r.deposit_cents)}.` : `Se quiser garantir o horário, peça um sinal de ${brl(r.deposit_cents)}.`} A cliente recebe o link pelo WhatsApp e o valor vira crédito.</p>
			<div class="row-flex">
				<button class="btn {r.requires_deposit ? 'pri' : ''}" disabled={busy || !r.pix_ready} onclick={() => ask('pix')}><Icon name="pix" />Pedir sinal por Pix</button>
				<button class="btn" disabled={busy || !r.card_ready} onclick={() => ask('card')}><Icon name="card" />Por cartão</button>
			</div>
			{#if !r.pix_ready && !r.card_ready}<p class="sec" style="margin:0">Para cobrar sinal, cadastre a chave Pix ou uma forma de cartão em <a href="/ajustes/financeiro">Ajustes &gt; Financeiro</a>.</p>{/if}
		{/if}
	</div>
{/if}

<style>
	.rc { padding: 12px 14px; display: grid; gap: 8px; }
	.big { display: flex; align-items: center; gap: 8px; font-size: 22px; }
	.big .tag { font-size: 12px; }
	.why { margin: 0; padding-left: 18px; font-size: 13px; color: var(--text2); display: grid; gap: 2px; }
	.dep { margin: 0; display: flex; gap: 8px; align-items: flex-start; font-size: 13px; }
	.dep :global(svg) { flex: none; width: 16px; height: 16px; margin-top: 1px; }
</style>
