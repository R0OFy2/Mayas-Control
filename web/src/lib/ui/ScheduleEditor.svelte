<script lang="ts">
	import type { Interval } from '#lib/api/types.ts';
	import { hm, parseHm } from '#lib/format.ts';
	import Icon from './Icon.svelte';

	let { days = $bindable() }: { days: Interval[][] } = $props();
	const names = ['Domingo', 'Segunda', 'Terça', 'Quarta', 'Quinta', 'Sexta', 'Sábado'];

	function setTime(d: number, i: number, k: 'start' | 'end', v: string) {
		const m = parseHm(v);
		const s = days[d]?.[i];
		if (m !== null && s) s[k] = m;
	}
	function add(d: number) {
		const day = days[d];
		if (!day) return;
		const last = day.at(-1);
		day.push(last ? { start: Math.min(last.end + 60, 1380), end: Math.min(last.end + 240, 1440) } : { start: 540, end: 1080 });
	}
	function copyToWeekdays(d: number) {
		for (let k = 1; k <= 5; k++) if (k !== d) days[k] = (days[d] ?? []).map((s) => ({ ...s }));
	}
</script>

<div class="days">
	{#each days as shifts, d (d)}
		<div class="day">
			<b style="font-size:14px">{names[d]}</b>
			<div class="shift">
				{#if !shifts.length}<span class="sec">Folga</span>{/if}
				{#each shifts as s, i (i)}
					<span class="one">
					<input class="inp" type="time" aria-label="{names[d]} início do turno {i + 1}" value={hm(s.start)} onchange={(e) => setTime(d, i, 'start', e.currentTarget.value)} />
					<span class="sec">às</span>
					<input class="inp" type="time" aria-label="{names[d]} fim do turno {i + 1}" value={hm(Math.min(s.end, 1439))} onchange={(e) => setTime(d, i, 'end', e.currentTarget.value)} />
					<button type="button" class="btn icon ghost" aria-label="Remover turno" onclick={() => days[d]?.splice(i, 1)}><Icon name="x" /></button>
					</span>
				{/each}
			</div>
			<div class="row-flex">
				<button type="button" class="btn icon ghost" aria-label="Adicionar turno em {names[d]}" onclick={() => add(d)}><Icon name="plus" /></button>
				{#if d >= 1 && d <= 5 && shifts.length}
					<button type="button" class="btn icon ghost" title="Copiar para seg–sex" aria-label="Copiar {names[d]} para segunda a sexta" onclick={() => copyToWeekdays(d)}><Icon name="copy" /></button>
				{/if}
			</div>
		</div>
	{/each}
	<p class="sec">O intervalo de almoço é o espaço entre dois turnos.</p>
</div>
