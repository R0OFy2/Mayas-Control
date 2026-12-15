<script lang="ts">
	// Quadro de assinatura: guarda o traço como o atributo `d` de um path SVG
	// (viewBox 600 × 200), que o servidor valida e o recibo redesenha.
	let { value = $bindable(''), disabled = false }: { value?: string; disabled?: boolean } = $props();

	let svg = $state<SVGSVGElement>();
	let drawing = false;

	function pt(e: PointerEvent): string {
		const r = svg!.getBoundingClientRect();
		const x = ((e.clientX - r.left) / r.width) * 600;
		const y = ((e.clientY - r.top) / r.height) * 200;
		return `${x.toFixed(1)} ${y.toFixed(1)}`;
	}
	function down(e: PointerEvent) {
		if (disabled) return;
		drawing = true;
		svg!.setPointerCapture(e.pointerId);
		value = `${value ? value + ' ' : ''}M${pt(e)}`;
	}
	function move(e: PointerEvent) {
		if (!drawing) return;
		value += ` L${pt(e)}`;
	}
	function up() {
		drawing = false;
	}
</script>

<div class="sigpad" class:off={disabled}>
	<svg bind:this={svg} viewBox="0 0 600 200" role="img" aria-label="Quadro de assinatura: desenhe com o dedo ou o mouse"
		onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
		<line x1="40" y1="160" x2="560" y2="160" class="base" />
		{#if value}<path d={value} />{/if}
	</svg>
	<div class="row-flex" style="justify-content:space-between">
		<small class="sec">{value ? 'Assinatura feita' : 'Assine acima da linha'}</small>
		<button type="button" class="btn ghost" onclick={() => (value = '')} disabled={!value || disabled}>Limpar</button>
	</div>
</div>
