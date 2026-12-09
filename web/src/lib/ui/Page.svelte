<script lang="ts">
	// Barra de ferramentas com título grande que encolhe ao rolar (seção 3.4).
	import type { Snippet } from 'svelte';

	let {
		title,
		subtitle = '',
		actions,
		hero,
		children
	}: { title: string; subtitle?: string; actions?: Snippet; hero?: Snippet; children: Snippet } = $props();

	let stuck = $state(false);
	let sentinel = $state<HTMLElement>();
	$effect(() => {
		if (!sentinel) return;
		const io = new IntersectionObserver(([e]) => (stuck = !e?.isIntersecting));
		io.observe(sentinel);
		return () => io.disconnect();
	});
</script>

<svelte:head><title>{title} · Mayas Control</title></svelte:head>

<header class="bar glass" class:stuck>
	<span class="mini">{title}</span>
	{#if !actions}<span class="sp"></span>{/if}
	{#if actions}{@render actions()}{/if}
</header>
<div class="hero">
	<div>
		<h1 class="tlg">{title}</h1>
		{#if subtitle}<div class="sec">{subtitle}</div>{/if}
	</div>
	{#if hero}{@render hero()}{/if}
</div>
<div bind:this={sentinel} style="height:1px;margin-top:-1px"></div>
<section class="view">
	{@render children()}
</section>
