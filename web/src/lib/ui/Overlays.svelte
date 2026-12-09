<script lang="ts">
	// Toasts e diálogo de confirmação, montados uma vez no layout.
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';

	let okBtn = $state<HTMLButtonElement>();
	$effect(() => {
		if (dialog.pending && !dialog.pending.ask) okBtn?.focus();
	});
</script>

<div class="toasts" aria-live="polite">
	{#each toasts.list as t (t.id)}
		<div class="toast glass" role={t.kind === 'err' ? 'alert' : 'status'}>
			<span>{t.text}</span>
			{#if t.undo}
				<button class="btn" onclick={() => { t.undo?.(); toasts.dismiss(t.id); }}>Desfazer</button>
			{:else}
				<button class="btn ghost icon" aria-label="Fechar aviso" onclick={() => toasts.dismiss(t.id)}>×</button>
			{/if}
		</div>
	{/each}
</div>

{#if dialog.pending}
	<div class="scrim on" role="presentation" onclick={() => dialog.answer(false)}></div>
	<div class="dlg on" role="alertdialog" aria-modal="true" aria-labelledby="dlgT"
		tabindex="-1" onkeydown={(e) => e.key === 'Escape' && dialog.answer(false)}>
		<div class="hl" id="dlgT">{dialog.pending.title}</div>
		{#if dialog.pending.text}<p class="sec">{dialog.pending.text}</p>{/if}
		{#if dialog.pending.ask}
			<!-- svelte-ignore a11y_autofocus -->
			<input class="inp" aria-label="Motivo" placeholder="Motivo (obrigatório)" bind:value={dialog.pending.value} autofocus
				onkeydown={(e) => e.key === 'Enter' && dialog.answer(true)} style="margin-top:10px;width:100%" />
		{/if}
		<div class="acts">
			<button class="btn" onclick={() => dialog.answer(false)}>Voltar</button>
			<button bind:this={okBtn} class="btn {dialog.pending.danger ? 'danger' : 'pri'}" disabled={dialog.pending.ask && !dialog.pending.value.trim()} onclick={() => dialog.answer(true)}>
				{dialog.pending.ok}
			</button>
		</div>
	</div>
{/if}
