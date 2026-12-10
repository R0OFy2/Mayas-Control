<script lang="ts">
	// Colunas de uma série só (sem legenda): uma cor, topo arredondado de 4 px,
	// vão de 2 px entre colunas, grade discreta e dica ao passar o mouse/tocar.
	type Bar = { key: string; label: string; value: number; tip: string };
	let { bars, fmt, height = 180, title }: { bars: Bar[]; fmt: (v: number) => string; height?: number; title: string } = $props();

	let w = $state(600);
	let hover = $state<number | null>(null);
	const padL = 0;
	const padR = 56;
	const padB = 22;
	const padT = 8;
	const max = $derived(Math.max(1, ...bars.map((b) => b.value)));
	// Linha de grade "redonda" mais próxima abaixo do máximo.
	const step = $derived.by(() => {
		const raw = max / 4;
		const p = 10 ** Math.floor(Math.log10(raw));
		const n = raw / p;
		return (n > 5 ? 10 : n > 2 ? 5 : n > 1 ? 2 : 1) * p;
	});
	const grid = $derived([1, 2, 3, 4].map((i) => i * step).filter((v) => v <= max));
	const plotH = $derived(height - padB - padT);
	const bw = $derived(Math.max(2, (w - padL - padR) / Math.max(1, bars.length)));
	const hb = $derived(hover === null ? undefined : bars[hover]);
	const y = (v: number) => padT + plotH - (v / max) * plotH;
	// Rótulos do eixo: no máximo ~8, igualmente espaçados.
	const every = $derived(Math.max(1, Math.ceil(bars.length / Math.max(2, Math.floor(w / 70)))));
	function path(i: number, v: number) {
		const bwid = Math.max(1, Math.min(bw - 2, 40));
		const x = padL + i * bw + (bw - bwid) / 2;
		const top = y(v);
		const base = padT + plotH;
		const r = Math.min(4, bwid / 2, base - top);
		if (v <= 0) return '';
		return `M${x},${base}V${top + r}Q${x},${top} ${x + r},${top}H${x + bwid - r}Q${x + bwid},${top} ${x + bwid},${top + r}V${base}Z`;
	}
</script>

<figure class="bars" bind:clientWidth={w} aria-label={title}>
	<svg width={w} {height} role="img" aria-label="{title}: {bars.map((b) => `${b.label} ${fmt(b.value)}`).join('; ')}">
		{#each grid as g (g)}
			<line x1="0" x2={w - padR + 6} y1={y(g)} y2={y(g)} class="grid" />
			<text x={w} y={y(g) + 4} class="gl" text-anchor="end">{fmt(g)}</text>
		{/each}
		<line x1="0" x2={w - padR + 6} y1={padT + plotH} y2={padT + plotH} class="base" />
		{#each bars as b, i (b.key)}
			<path d={path(i, b.value)} class="bar" class:dim={hover !== null && hover !== i} />
			{#if i % every === 0}<text x={padL + i * bw + bw / 2} y={height - 6} class="xl" text-anchor="middle">{b.label}</text>{/if}
			<!-- Alvo maior que a coluna, para o mouse e o dedo. -->
			<rect role="presentation" x={padL + i * bw} y={padT} width={bw} height={plotH} fill="transparent"
				onpointerenter={() => (hover = i)} onpointerleave={() => (hover = null)} />
		{/each}
	</svg>
	{#if hover !== null && hb}
		{@const b = hb}
		<div class="tip" style="left:{Math.min(Math.max(padL + (hover ?? 0) * bw + bw / 2, 70), w - 70)}px;top:{Math.max(y(b.value) - 8, 0)}px" role="status">
			<b>{fmt(b.value)}</b><span>{b.tip}</span>
		</div>
	{/if}
</figure>

<style>
	.bars { position: relative; margin: 0; width: 100%; }
	svg { display: block; overflow: visible; }
	.bar { fill: var(--accent); transition: opacity 0.12s; }
	.bar.dim { opacity: 0.45; }
	.grid { stroke: var(--sep); stroke-width: 1; stroke-dasharray: 2 3; }
	.base { stroke: var(--sep); stroke-width: 1; }
	.gl, .xl { fill: var(--text2); font-size: 11px; font-variant-numeric: tabular-nums; }
	.tip { position: absolute; transform: translate(-50%, -100%); background: var(--surface); box-shadow: var(--shadow), 0 0 0 1px var(--sep); border-radius: 8px; padding: 6px 10px; font-size: 12px; display: grid; gap: 1px; pointer-events: none; white-space: nowrap; }
	.tip b { font-size: 13px; font-variant-numeric: tabular-nums; }
	.tip span { color: var(--text2); }
</style>
