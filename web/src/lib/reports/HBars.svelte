<script lang="ts">
	// Barras horizontais de uma série só: rótulo e valor em texto, barra fina
	// na cor de destaque com ponta arredondada. Sem legenda (uma série).
	type Row = { key: string; label: string; value: number; text: string; sub?: string };
	let { rows, title }: { rows: Row[]; title: string } = $props();
	const max = $derived(Math.max(1, ...rows.map((r) => r.value)));
</script>

<ul class="hb" aria-label={title}>
	{#each rows as r (r.key)}
		<li>
			<div class="hb-l"><span class="hb-n">{r.label}</span><span class="hb-v">{r.text}{#if r.sub}<small>{r.sub}</small>{/if}</span></div>
			<div class="hb-t"><div class="hb-b" style="width:{Math.max(1, (r.value / max) * 100)}%"></div></div>
		</li>
	{/each}
</ul>

<style>
	.hb { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; }
	.hb-l { display: flex; justify-content: space-between; gap: 12px; font-size: 14px; margin-bottom: 4px; }
	.hb-n { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.hb-v { font-variant-numeric: tabular-nums; white-space: nowrap; font-weight: 600; }
	.hb-v small { color: var(--text2); font-weight: 400; margin-left: 6px; }
	.hb-t { height: 8px; border-radius: 4px; background: var(--fill2); }
	.hb-b { height: 8px; border-radius: 4px; background: var(--accent); }
</style>
