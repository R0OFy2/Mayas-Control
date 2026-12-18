<script lang="ts">
	import type { Snippet } from 'svelte';
	let {
		label,
		id,
		error = '',
		help = '',
		children
	}: { label: string; id: string; error?: string; help?: string; children: Snippet } = $props();
</script>

<div class="field">
	<label for={id}>{label}</label>
	{@render children()}
	{#if error}<span class="err" id="{id}-err" role="alert">{error}</span>{:else if help}<span class="help">{help}</span>{/if}
</div>
