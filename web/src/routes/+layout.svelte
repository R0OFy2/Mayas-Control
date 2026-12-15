<script lang="ts">
	import '#lib/styles/app.css';
	import Sprite from '#lib/ui/Sprite.svelte';
	import Overlays from '#lib/ui/Overlays.svelte';
	import type { Snippet } from 'svelte';

	let { children }: { children: Snippet } = $props();
</script>

<Sprite />
{@render children()}
<Overlays />
