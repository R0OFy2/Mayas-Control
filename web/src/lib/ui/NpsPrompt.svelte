<script lang="ts">
	// Pesquisa de NPS com o dono do salão (métricas do negócio). Cartão no
	// canto, sem bloquear a tela; aparece no máximo uma vez a cada 90 dias.
	import { ApiError, get, post } from '#lib/api/client.ts';
	import { session } from '#lib/stores/session.svelte.ts';

	let show = $state(false);
	let score = $state<number | null>(null);
	let comment = $state('');
	let done = $state(false);
	let err = $state('');
	let busy = $state(false);
	let asked = false;
	$effect(() => {
		if (asked || !session.me?.is_owner || session.me.support_staff) return;
		asked = true;
		// Espera a pessoa começar a usar a tela antes de perguntar.
		const t = setTimeout(async () => {
			try {
				show = (await get<{ ask: boolean }>('/me/nps')).ask;
			} catch {
				show = false;
			}
		}, 4000);
		return () => clearTimeout(t);
	});
	async function send(s: number | null) {
		busy = true;
		err = '';
		try {
			await post('/me/nps', { score: s, comment: s === null ? '' : comment });
			if (s === null) show = false;
			else done = true;
		} catch (x) {
			if (x instanceof ApiError && x.status === 409) show = false;
			else err = x instanceof ApiError ? x.message : 'Não foi possível enviar.';
		} finally {
			busy = false;
		}
	}
	const ask = $derived(score === null ? '' : score >= 9 ? 'O que você mais gosta?' : score >= 7 ? 'O que faltou para dar 10?' : 'O que mais atrapalha no dia a dia?');
</script>

{#if show}
	<aside class="nps card" aria-labelledby="nps-t">
		{#if done}
			<p class="nps-ok"><b>Obrigado pela resposta!</b> Ela vai direto para a equipe do Mayas Control.</p>
			<div class="nps-act"><button class="btn" onclick={() => (show = false)}>Fechar</button></div>
		{:else}
			<h2 id="nps-t">De 0 a 10, quanto você recomendaria o Mayas Control para outro salão?</h2>
			<div class="nps-scale" role="radiogroup" aria-label="Nota de 0 a 10">
				{#each Array.from({ length: 11 }, (_, i) => i) as n (n)}
					<button type="button" role="radio" aria-checked={score === n} class:on={score === n} onclick={() => (score = n)}>{n}</button>
				{/each}
			</div>
			<div class="nps-leg"><span>Nada provável</span><span>Muito provável</span></div>
			{#if score !== null}
				<label for="nps-c" class="cap">{ask} <span class="sec">(opcional)</span></label>
				<textarea id="nps-c" class="inp" rows="2" maxlength="1000" bind:value={comment}></textarea>
			{/if}
			{#if err}<p class="err" role="alert">{err}</p>{/if}
			<div class="nps-act">
				<button class="btn ghost" disabled={busy} onclick={() => send(null)}>Agora não</button>
				<button class="btn pri" disabled={busy || score === null} onclick={() => send(score)}>Enviar</button>
			</div>
		{/if}
	</aside>
{/if}

<style>
	.nps { position: fixed; right: 20px; bottom: 20px; z-index: 40; width: min(420px, calc(100vw - 32px)); padding: 16px; display: grid; gap: 10px; box-shadow: var(--shadow), 0 0 0 1px var(--sep); }
	.nps h2 { font-size: 15px; margin: 0; line-height: 1.35; }
	.nps-scale { display: grid; grid-template-columns: repeat(11, 1fr); gap: 4px; }
	.nps-scale button { height: 34px; border: 0; border-radius: 8px; background: var(--fill2); color: var(--text); font: inherit; font-size: 14px; font-variant-numeric: tabular-nums; cursor: pointer; }
	.nps-scale button:hover { background: color-mix(in srgb, var(--accent) 18%, var(--surface)); }
	.nps-scale button.on { background: var(--accent); color: var(--on-accent, #fff); font-weight: 600; }
	.nps-leg { display: flex; justify-content: space-between; font-size: 12px; color: var(--text2); margin-top: -4px; }
	.nps textarea { margin: 0; }
	.nps-act { display: flex; justify-content: flex-end; gap: 8px; }
	.nps-ok { margin: 0; line-height: 1.45; }
	.err { margin: 0; font-size: 13px; color: var(--danger); }
	@media (max-width: 720px) { .nps { right: 16px; bottom: 76px; } }
</style>
