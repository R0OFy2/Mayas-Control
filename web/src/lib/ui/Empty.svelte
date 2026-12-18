<script lang="ts">
	import type { Snippet } from 'svelte';
	let { text, children }: { text: string; children?: Snippet } = $props();
</script>

<div class="empty card">
	<p>{text}</p>
	{#if children}<div style="margin-top:12px">{@render children()}</div>{/if}
</div>
