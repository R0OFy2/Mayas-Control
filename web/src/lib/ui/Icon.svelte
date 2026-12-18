<script lang="ts">
	let { name, class: cls = '' }: { name: string; class?: string } = $props();
</script>

<svg class="i {cls}" viewBox="0 0 24 24" aria-hidden="true"><use href="#i-{name}" /></svg>
