<script lang="ts" module>
	// Vários inspetores na mesma tela: a classe só sai quando nenhum está aberto.
	let openCount = 0;
</script>

<script lang="ts">
	// Inspetor lateral de 420 px, não bloqueante (seção 3.2): a tela de fundo
	// continua usável. Esc fecha.
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';

	let {
		open = $bindable(false),
		title,
		subtitle = '',
		tabs,
		children,
		footer,
		onclose
	}: {
		open?: boolean;
		title: string;
		subtitle?: string;
		tabs?: Snippet;
		children: Snippet;
		footer?: Snippet;
		onclose?: () => void;
	} = $props();

	function close() {
		open = false;
		onclose?.();
	}

	$effect(() => {
		if (!open) return;
		openCount++;
		document.documentElement.classList.add('insp-open');
		return () => {
			openCount--;
			if (openCount <= 0) {
				openCount = 0;
				document.documentElement.classList.remove('insp-open');
			}
		};
	});

	function onkey(e: KeyboardEvent) {
		if (open && e.key === 'Escape' && !(e.target as HTMLElement)?.closest('.pal,.dlg')) close();
	}
</script>

<svelte:window onkeydown={onkey} />

<aside class="insp" class:open aria-label={title} aria-hidden={!open} inert={!open}>
	<div class="insp-h">
		<div class="ttl">
			<span class="hl">{title}</span>
			{#if subtitle}<span class="sec">{subtitle}</span>{/if}
		</div>
		<button class="btn icon ghost" onclick={close} aria-label="Fechar inspetor"><Icon name="x" /></button>
	</div>
	{#if tabs}<div class="tabs">{@render tabs()}</div>{/if}
	<div class="insp-b">{@render children()}</div>
	{#if footer}<div class="insp-f">{@render footer()}</div>{/if}
</aside>
