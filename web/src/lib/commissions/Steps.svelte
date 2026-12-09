<script lang="ts">
	// Conta da comissão linha a linha (CO-04).
	import type { CommissionStep } from '#lib/api/types.ts';
	import { brl } from '#lib/format.ts';

	let { steps }: { steps: CommissionStep[] } = $props();
	const bold = (l: string) => l.startsWith('Base da comissão') || l.startsWith('Comissão') || l.startsWith('Auxiliar') || l === 'Gorjeta';
</script>

<ol class="steps">
	{#each steps as s, ix (ix)}
		<li class:b={bold(s.label)}>
			<span>{s.label}</span>
			<span class="money" class:neg={s.cents < 0}>{s.cents < 0 ? '− ' : ''}{brl(Math.abs(s.cents))}</span>
		</li>
	{/each}
</ol>
