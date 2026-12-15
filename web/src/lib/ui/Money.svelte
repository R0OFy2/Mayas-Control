<script lang="ts">
	// Campo de dinheiro em reais ligado a centavos. Vazio vira null quando `nullable`.
	import { moneyInput, parseMoney } from '#lib/format.ts';
	let {
		value = $bindable(),
		id,
		nullable = false,
		placeholder = '0,00',
		label
	}: { value: number | null; id: string; nullable?: boolean; placeholder?: string; label?: string } = $props();
	let text = $state(moneyInput(value));
	let focused = $state(false);
	$effect(() => {
		if (!focused) text = moneyInput(value);
	});
	function commit() {
		focused = false;
		const c = parseMoney(text);
		value = c === null ? (nullable ? null : 0) : Math.max(0, c);
		text = moneyInput(value);
	}
</script>

<input class="inp money" {id} inputmode="decimal" {placeholder} aria-label={label} bind:value={text}
	onfocus={() => (focused = true)} onblur={commit} oninput={() => { const c = parseMoney(text); if (c !== null) value = Math.max(0, c); else if (nullable && !text.trim()) value = null; }} />
