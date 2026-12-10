<script lang="ts">
	// Notas da comanda (FN-09): situação das notas já emitidas e emissão na
	// mão da NFS-e (serviços e pacotes) ou NFC-e (produtos).
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type { FiscalDoc, OrderItem } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';

	let { orderId, items }: { orderId: string; items: OrderItem[] } = $props();
	let docs = $state<FiscalDoc[] | null>(null);
	let busy = $state(false);
	const canIssue = $derived(session.can('sales', 'edit') || session.can('finance', 'create'));

	async function load() {
		try {
			docs = await get<FiscalDoc[]>(`/fiscal/documents${qs({ order_id: orderId })}`);
		} catch {
			docs = [];
		}
	}
	$effect(() => {
		void orderId;
		load();
	});

	const KIND = { nfse: 'NFS-e', nfce: 'NFC-e', nfe: 'NF-e' } as const;
	const STATUS: Record<string, string> = { processing: 'Enviando', authorized: 'Autorizada', rejected: 'Recusada', cancelled: 'Cancelada' };
	const live = (k: string) => (docs ?? []).some((d) => d.kind === k && (d.status === 'authorized' || d.status === 'processing'));
	const can = $derived({
		nfse: items.some((i) => i.kind !== 'product') && !live('nfse'),
		nfce: items.some((i) => i.kind === 'product') && !live('nfce')
	});

	async function issue(kind: 'nfse' | 'nfce', document?: string) {
		busy = true;
		try {
			const d = await post<FiscalDoc>(`/orders/${orderId}/invoices`, { kind, document: document ?? null });
			await load();
			toasts.show(d.status === 'authorized' ? `${KIND[kind]} nº ${d.number} autorizada` : d.status === 'rejected' ? `${KIND[kind]} recusada: ${d.error ?? 'veja o motivo'}` : `${KIND[kind]} enviada; o retorno chega em instantes.`);
		} catch (e) {
			if (e instanceof ApiError && e.field === 'document') {
				const doc = await dialog.reason('CPF ou CNPJ do cliente', e.message, 'Emitir', false);
				if (doc) return issue(kind, doc);
			} else toasts.error(e);
		} finally {
			busy = false;
		}
	}
</script>

{#if docs && (docs.length || (canIssue && (can.nfse || can.nfce)))}
	<div class="inv">
		<div class="lh">Notas fiscais</div>
		{#if docs.length}
			<div class="list">
				{#each docs as d (d.id)}
					<a class="li" href="/financeiro?visao=notas" style="color:inherit;text-decoration:none">
						<i class="dot st-{d.status}"></i>
						<div class="grow">{KIND[d.kind]} {d.number ? `nº ${d.number}` : ''}<small>{STATUS[d.status]}{d.status === 'rejected' && d.error ? `: ${d.error}` : ''}</small></div>
						<span class="v money">{brl(d.amount_cents)}</span>
					</a>
				{/each}
			</div>
		{/if}
		{#if canIssue && (can.nfse || can.nfce)}
			<div class="row-flex" style="gap:8px;flex-wrap:wrap;margin-top:8px">
				{#if can.nfse}<button class="btn sm" disabled={busy} onclick={() => issue('nfse')}><Icon name="rec" />Emitir NFS-e</button>{/if}
				{#if can.nfce}<button class="btn sm" disabled={busy} onclick={() => issue('nfce')}><Icon name="rec" />Emitir NFC-e</button>{/if}
			</div>
		{/if}
	</div>
{/if}

<style>
	.dot { width: 8px; height: 8px; border-radius: 50%; background: var(--st-fat); flex: none; margin-right: 10px; }
	.dot.st-authorized { background: var(--st-conf); }
	.dot.st-processing { background: var(--st-agu); }
	.dot.st-rejected { background: var(--st-canc); }
</style>
