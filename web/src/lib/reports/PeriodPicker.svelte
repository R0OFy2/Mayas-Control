<script lang="ts">
	// Período dos relatórios: atalhos + datas livres (até 1 ano).
	import { PRESETS, range, type Preset } from './period.ts';

	let { from = $bindable(), to = $bindable(), today, preset = $bindable('mes') }: { from: string; to: string; today: string; preset?: Preset } = $props();
	function pick(p: Preset) {
		preset = p;
		if (p !== 'custom' && today) ({ from, to } = range(p, today));
	}
</script>

<div class="pp-period">
	<select class="inp" aria-label="Período" value={preset} onchange={(e) => pick(e.currentTarget.value as Preset)}>
		{#each PRESETS as [k, l] (k)}<option value={k}>{l}</option>{/each}
	</select>
	{#if preset === 'custom'}
		<input class="inp" type="date" aria-label="De" bind:value={from} max={to} />
		<input class="inp" type="date" aria-label="Até" bind:value={to} min={from} />
	{/if}
</div>

<style>
	.pp-period { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
	.pp-period .inp { height: 32px; width: auto; padding: 0 10px; font-size: 13px; }
</style>
