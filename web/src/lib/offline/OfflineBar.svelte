<script lang="ts">
	// Aviso fixo quando a internet cai e lista do que ficou guardado ou foi recusado na volta.
	import { queue } from './queue.svelte.ts';
	import { lastRefresh, start as startReplica } from './replica.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { brl } from '#lib/format.ts';

	let open = $state(false);
	let copyAt = $state<number | null>(null);
	$effect(() => { queue.init(); startReplica(); });
	$effect(() => { if (!queue.online) lastRefresh().then((t) => (copyAt = t)); });
	const show = $derived(!queue.online || queue.pending.length > 0 || queue.conflicts.length > 0);
	const when = (t: number) => new Date(t).toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' });
	void brl;
</script>

{#if show}
	<div class="ob" class:bad={queue.conflicts.length > 0 && queue.online} role="status" aria-live="polite">
		<Icon name={queue.online ? 'alert' : 'globe'} />
		<span class="grow">
			{#if !queue.online}
				<b>Sem internet.</b> A agenda e o caixa do dia seguem funcionando{copyAt ? ` (cópia das ${when(copyAt)})` : ''}{queue.pending.length ? `; ${queue.pending.length} ${queue.pending.length === 1 ? 'lançamento guardado' : 'lançamentos guardados'} neste computador` : ''}.
			{:else if queue.pending.length}
				Enviando {queue.pending.length} {queue.pending.length === 1 ? 'lançamento feito' : 'lançamentos feitos'} sem internet…
			{:else}
				<b>{queue.conflicts.length} {queue.conflicts.length === 1 ? 'lançamento precisa' : 'lançamentos precisam'} de conferência.</b> O sistema recusou depois que a internet voltou.
			{/if}
		</span>
		{#if queue.ops.length}<button class="btn sm" onclick={() => (open = !open)} aria-expanded={open}>{open ? 'Fechar' : 'Ver'}</button>{/if}
	</div>
	{#if open && queue.ops.length}
		<ul class="ol card">
			{#each queue.ops as o (o.id)}
				<li>
					<span class="grow"><b>{o.label}</b> <span class="sec">às {when(o.at)}</span>
						{#if o.state === 'conflict'}<span class="err" style="display:block;color:var(--danger)">{o.message}</span>{:else}<span class="sec" style="display:block">Guardado, aguardando a conexão</span>{/if}</span>
					{#if o.state === 'conflict'}<button class="btn sm" onclick={() => queue.dismiss(o.id)}>Conferi</button>{/if}
				</li>
			{/each}
		</ul>
	{/if}
{/if}

<style>
	.ob { display: flex; align-items: center; gap: 10px; padding: 9px 16px; background: #FFF4E0; color: #6B4A00; font-size: 14px; border-bottom: 1px solid var(--sep); }
	.ob.bad { background: #FDECEC; color: #8A1C1C; }
	:global([data-mode='dark']) .ob { background: #3A2E10; color: #FFD58A; }
	:global([data-mode='dark']) .ob.bad { background: #3D1B1B; color: #FFB4AE; }
	.ol { list-style: none; margin: 8px 16px; padding: 4px 14px; }
	.ol li { display: flex; align-items: center; gap: 10px; padding: 10px 0; border-bottom: 1px solid var(--sep); }
	.ol li:last-child { border: 0; }
</style>
