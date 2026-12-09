<script lang="ts" generics="T extends string">
	let {
		value = $bindable(),
		options,
		label
	}: { value: T; options: [T, string][]; label: string } = $props();
</script>

<div class="seg" role="group" aria-label={label}>
	{#each options as [v, text] (v)}
		<button type="button" aria-pressed={value === v} onclick={() => (value = v)}>{text}</button>
	{/each}
</div>
