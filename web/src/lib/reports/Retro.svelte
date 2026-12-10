<script lang="ts">
	// Retrospectiva anual (RL-08): um cartão por vez, como stories, com
	// setas e pontos; Enter/espaço e setas do teclado também passam.
	import type { RetroView } from '#lib/api/types.ts';
	import Icon from '#lib/ui/Icon.svelte';

	let { data }: { data: RetroView } = $props();
	let i = $state(0);
	$effect(() => {
		void data;
		i = 0;
	});
	const n = $derived(data.cards.length);
	const c = $derived(data.cards[Math.min(i, n - 1)]!);
	const MONTHS = ['J', 'F', 'M', 'A', 'M', 'J', 'J', 'A', 'S', 'O', 'N', 'D'];
	const max = $derived(Math.max(1, ...data.by_month));
	function key(e: KeyboardEvent) {
		const t = e.target as HTMLElement | null;
		if (t && /^(INPUT|SELECT|TEXTAREA)$/.test(t.tagName)) return;
		if (e.key === 'ArrowRight') { e.preventDefault(); i = Math.min(n - 1, i + 1); }
		if (e.key === 'ArrowLeft') { e.preventDefault(); i = Math.max(0, i - 1); }
	}
</script>

<svelte:window onkeydown={key} />
<div class="rt" style="--rt:{data.accent_color}">
	<div class="rt-dots" aria-hidden="true">{#each data.cards as _, k (k)}<span class:on={k <= i}></span>{/each}</div>
	<section class="rt-card" aria-roledescription="cartão" aria-label="{i + 1} de {n}: {c.title}" aria-live="polite">
		<span class="rt-title">{c.title}</span>
		<b class="rt-value">{c.value}</b>
		<span class="rt-cap">{c.caption}</span>
		{#if c.items.length}
			<ol class="rt-items" start="2">{#each c.items as it, k (k)}<li>{it}</li>{/each}</ol>
		{/if}
		{#if c.key === 'month' && data.by_month.length}
			<svg class="rt-bars" viewBox="0 0 240 64" role="img" aria-label="Faturamento por mês">
				{#each data.by_month as v, m (m)}
					{@const h = Math.max(2, (v / max) * 48)}
					<rect x={m * 20 + 3} y={52 - h} width="14" height={h} rx="3" opacity={v === max ? 1 : 0.45} />
					<text x={m * 20 + 10} y="63" text-anchor="middle">{MONTHS[m]}</text>
				{/each}
			</svg>
		{/if}
		<span class="rt-foot">{data.salon} · {data.year}{data.partial ? ' até agora' : ''}</span>
		<button class="rt-hit l" aria-label="Cartão anterior" disabled={i === 0} onclick={() => (i = Math.max(0, i - 1))}></button>
		<button class="rt-hit r" aria-label="Próximo cartão" disabled={i === n - 1} onclick={() => (i = Math.min(n - 1, i + 1))}></button>
	</section>
	<div class="rt-nav">
		<button class="btn icon" aria-label="Anterior" disabled={i === 0} onclick={() => (i = Math.max(0, i - 1))}><Icon name="l" /></button>
		<span class="sec">{i + 1} de {n}</span>
		<button class="btn icon" aria-label="Próximo" disabled={i === n - 1} onclick={() => (i = Math.min(n - 1, i + 1))}><Icon name="r" /></button>
	</div>
</div>

<style>
	.rt { width: min(420px, 100%); margin: 0 auto; display: grid; gap: 12px; }
	.rt-dots { display: flex; gap: 4px; }
	.rt-dots span { flex: 1; height: 3px; border-radius: 2px; background: color-mix(in srgb, var(--rt) 25%, var(--sep)); }
	.rt-dots span.on { background: var(--rt); }
	.rt-card { position: relative; aspect-ratio: 4 / 5; border-radius: 24px; padding: 32px 28px; display: flex; flex-direction: column; justify-content: center; gap: 10px; color: #fff; overflow: hidden;
		background: radial-gradient(120% 90% at 0% 0%, color-mix(in srgb, var(--rt) 70%, #fff) 0%, var(--rt) 45%, color-mix(in srgb, var(--rt) 60%, #000) 100%); box-shadow: 0 12px 40px color-mix(in srgb, var(--rt) 35%, transparent); outline-offset: 4px; }
	.rt-title { font-size: 17px; font-weight: 600; opacity: 0.9; }
	.rt-value { font-size: clamp(40px, 12vw, 64px); line-height: 1.02; letter-spacing: -0.02em; overflow-wrap: anywhere; }
	.rt-cap { font-size: 17px; line-height: 1.4; opacity: 0.92; }
	.rt-items { margin: 8px 0 0; padding-left: 22px; font-size: 15px; line-height: 1.7; opacity: 0.9; }
	.rt-bars { width: 100%; margin-top: 12px; fill: #fff; }
	.rt-bars text { font-size: 9px; fill: #fff; opacity: 0.8; }
	.rt-foot { position: absolute; left: 28px; right: 28px; bottom: 22px; font-size: 13px; opacity: 0.75; }
	.rt-hit { position: absolute; top: 0; bottom: 0; width: 35%; background: none; border: 0; cursor: pointer; }
	.rt-hit:disabled { cursor: default; }
	.rt-hit.l { left: 0; }
	.rt-hit.r { right: 0; }
	.rt-nav { display: flex; align-items: center; justify-content: center; gap: 16px; }
</style>
