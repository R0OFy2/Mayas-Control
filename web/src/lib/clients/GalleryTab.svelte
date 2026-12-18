<script lang="ts">
	// Galeria de antes e depois (CL-04). Fotos só entram com o termo de uso
	// de imagem assinado pela cliente; revogar bloqueia fotos novas.
	import { get, post, put, del, api, uuid7 } from '#lib/api/client.ts';
	import type { Gallery, GalleryPhoto, TermLink } from '#lib/api/types.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dateBR, dateTimeBR } from '#lib/format.ts';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let { clientId, canEdit, hasPhone, onchange }: { clientId: string; canEdit: boolean; hasPhone: boolean; onchange?: () => void } = $props();
	let g = $state<Gallery | null>(null);
	let failed = $state(false);
	let link = $state<TermLink | null>(null);
	let termOpen = $state(false);
	const form = new FormState();

	async function load() {
		try {
			g = await get<Gallery>(`/clients/${clientId}/gallery`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => { void clientId; load(); });

	type Card = { pair: string | null; before: GalleryPhoto | null; after: GalleryPhoto | null; at: string };
	const cards = $derived.by<Card[]>(() => {
		if (!g) return [];
		const out: Card[] = [];
		const byPair = new Map<string, Card>();
		for (const p of g.photos) {
			if (p.pair_id) {
				let c = byPair.get(p.pair_id);
				if (!c) { c = { pair: p.pair_id, before: null, after: null, at: p.created_at }; byPair.set(p.pair_id, c); out.push(c); }
				c[p.kind] = p;
			} else out.push({ pair: null, before: p.kind === 'before' ? p : null, after: p.kind === 'after' ? p : null, at: p.created_at });
		}
		return out;
	});
	const loose = $derived((kind: 'before' | 'after') => (g?.photos ?? []).filter((p) => p.kind === kind && !p.pair_id));

	async function requestLink(send: boolean) {
		// Abre a aba antes da espera, senão o navegador bloqueia o pop-up.
		const tab = send ? null : window.open('about:blank', '_blank');
		const r = await form.run(() => post<TermLink>(`/clients/${clientId}/image-term/link`, { send }));
		if (!r) { tab?.close(); return; }
		link = r;
		if (send) toasts.show('Link enviado por WhatsApp');
		else if (tab) tab.location.href = new URL(r.url).pathname;
	}
	async function copyLink() {
		if (!link) return;
		await navigator.clipboard.writeText(link.url).catch(() => {});
		toasts.show('Link copiado');
	}
	async function revoke() {
		if (!(await dialog.confirm('Revogar o termo de imagem?', 'Fotos novas ficam bloqueadas e as já tiradas deixam de poder ser divulgadas. O termo assinado continua no histórico.', 'Revogar'))) return;
		const r = await form.run(() => del(`/clients/${clientId}/image-term`), 'Termo revogado');
		if (r !== undefined) { await load(); onchange?.(); }
	}

	// Envio: "antes" cria um par novo; "depois" completa o par escolhido.
	let upKind = $state<'before' | 'after'>('before');
	let upPair = $state<string | null>(null);
	let upInput = $state<HTMLInputElement>();
	function pick(kind: 'before' | 'after', pair: string | null) {
		upKind = kind;
		upPair = pair;
		upInput?.click();
	}
	async function upload(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!file) return;
		const fd = new FormData();
		fd.append('kind', upKind);
		fd.append('pair_id', upPair ?? uuid7());
		fd.append('file', file);
		const r = await form.run(() => api(`/clients/${clientId}/files`, { method: 'POST', body: fd }), upKind === 'before' ? 'Foto de antes guardada' : 'Foto de depois guardada');
		if (upInput) upInput.value = '';
		if (r) await load();
	}

	// Edição de legenda e par.
	let editing = $state<GalleryPhoto | null>(null);
	let caption = $state('');
	let pairWith = $state('');
	function edit(p: GalleryPhoto) {
		editing = p;
		caption = p.caption;
		const mate = g?.photos.find((x) => x.pair_id && x.pair_id === p.pair_id && x.id !== p.id);
		pairWith = mate?.id ?? '';
	}
	async function saveEdit(e: Event) {
		e.preventDefault();
		if (!editing) return;
		const r = await form.run(() => put<GalleryPhoto[]>(`/clients/${clientId}/gallery/${editing!.id}`, { caption, pair_with: pairWith || null }), 'Foto atualizada');
		if (r && g) { g.photos = r; editing = null; }
	}
	async function removePhoto(p: GalleryPhoto) {
		if (!(await dialog.confirm('Apagar foto?', 'A foto sai da galeria da cliente.', 'Apagar'))) return;
		const r = await form.run(() => del(`/files/${p.id}`), 'Foto apagada');
		if (r !== undefined) { editing = null; await load(); }
	}
	const mates = $derived(editing && g ? g.photos.filter((p) => p.kind !== editing!.kind) : []);
	const term = $derived(g?.term ?? null);
</script>

<!-- Volta da aba de assinatura: atualiza o termo sem recarregar a página. -->
<svelte:window onfocus={() => { if (link && !g?.term) load(); }} />

{#if failed}
	<Empty text="Não foi possível carregar a galeria."><button class="btn" onclick={load}>Tentar de novo</button></Empty>
{:else if !g}
	<div class="skeleton" style="height:160px"></div>
{:else}
	<div class="card term-card" class:ok={!!term}>
		<div class="grow">
			{#if term}
				<b><Icon name="check" /> Termo de imagem assinado</b>
				<div class="sec">{term.scope === 'social' ? 'Pode usar no histórico e na divulgação do salão' : 'Só no histórico de atendimento, sem divulgação'} · assinado por {term.signer_name} em {dateTimeBR(term.signed_at)}</div>
			{:else}
				<b>Falta o termo de uso de imagem</b>
				<div class="sec">A cliente assina no celular dela ou no tablet do salão. Sem o termo, fotos de antes e depois não entram.</div>
			{/if}
		</div>
		<div class="row-flex" style="gap:8px">
			{#if g.history.length}<button class="btn ghost" onclick={() => (termOpen = true)}>Ver termo{g.history.length > 1 ? 's' : ''}</button>{/if}
			{#if canEdit}
				{#if hasPhone}<button class="btn" onclick={() => requestLink(true)} disabled={form.busy}><Icon name="msg" />{term ? 'Pedir novo termo' : 'Enviar por WhatsApp'}</button>{/if}
				<button class="btn" onclick={() => requestLink(false)} disabled={form.busy}><Icon name="pen" />Assinar aqui</button>
				{#if term}<button class="btn danger" onclick={revoke} disabled={form.busy}>Revogar</button>{/if}
			{/if}
		</div>
	</div>
	{#if link}
		<div class="note row-flex" role="status" style="gap:8px;margin-bottom:12px">
			<span class="grow">{link.queued ? 'Link enviado por WhatsApp.' : 'Link aberto em outra aba.'} Vale até {dateBR(link.expires_at)} e só pode ser usado uma vez.</span>
			<button class="btn ghost" onclick={copyLink}><Icon name="copy" />Copiar link</button>
		</div>
	{/if}
	{#if form.message}<div class="banner err" role="alert" style="margin-bottom:12px">{form.message}</div>{/if}

	{#if canEdit && term}
		<div class="row-flex" style="margin-bottom:14px;gap:8px">
			<button class="btn pri" onclick={() => pick('before', null)} disabled={form.busy}><Icon name="plus" />Nova foto de antes</button>
			<input bind:this={upInput} type="file" hidden accept="image/*" capture="environment" onchange={upload} />
		</div>
	{/if}

	{#if !cards.length}
		<Empty text={term ? 'Nenhuma foto ainda. Tire a foto de antes no começo do atendimento e complete com a de depois no final.' : 'A galeria aparece aqui depois que a cliente assinar o termo.'} />
	{:else}
		<div class="pairs">
			{#each cards as c (c.pair ?? c.before?.id ?? c.after?.id)}
				<figure class="card pair">
					<div class="ba">
						{#each ['before', 'after'] as const as k (k)}
							{@const p = c[k]}
							<div class="half">
								{#if p}
									<button class="ph" onclick={() => canEdit && edit(p)} aria-label="{k === 'before' ? 'Antes' : 'Depois'}: {p.caption || p.name}">
										<img src="/api/files/{p.id}" alt="{k === 'before' ? 'Antes' : 'Depois'}{p.caption ? ': ' + p.caption : ''}" loading="lazy" />
									</button>
								{:else if canEdit && term}
									<button class="ph empty" onclick={() => pick(k, c.pair)} disabled={form.busy}><Icon name="plus" />{k === 'before' ? 'Foto de antes' : 'Foto de depois'}</button>
								{:else}
									<div class="ph empty">Sem foto</div>
								{/if}
								<span class="lbl">{k === 'before' ? 'Antes' : 'Depois'}</span>
							</div>
						{/each}
					</div>
					<figcaption><span class="grow ell">{c.after?.caption || c.before?.caption || 'Sem legenda'}</span><small class="sec">{dateBR(c.at)}</small></figcaption>
				</figure>
			{/each}
		</div>
		{#if term?.scope === 'internal'}<p class="help">Este termo não autoriza divulgação: as fotos ficam só no histórico.</p>{/if}
	{/if}
{/if}

<Inspector open={!!editing} title={editing?.kind === 'before' ? 'Foto de antes' : 'Foto de depois'} subtitle={editing ? dateBR(editing.created_at) : ''} onclose={() => (editing = null)}>
	{#if editing}
		<form id="fPhoto" onsubmit={saveEdit} style="display:grid;gap:14px">
			<img src="/api/files/{editing.id}" alt="" style="width:100%;border-radius:var(--r-card)" />
			<label class="fld"><span>Legenda</span><input class="inp" maxlength="160" placeholder="Mechas, 1ª sessão" bind:value={caption} /></label>
			<label class="fld"><span>Par de {editing.kind === 'before' ? 'depois' : 'antes'}</span>
				<select class="inp" bind:value={pairWith}>
					<option value="">Sem par</option>
					{#each mates as m (m.id)}<option value={m.id}>{m.caption || m.name} · {dateBR(m.created_at)}</option>{/each}
				</select>
			</label>
			{#if !loose(editing.kind === 'before' ? 'after' : 'before').length && !pairWith}<p class="help" style="margin:0">Todas as fotos do outro tipo já têm par. Escolher uma delas desfaz o par antigo.</p>{/if}
		</form>
	{/if}
	{#snippet footer()}
		{#if editing}<button class="btn danger" onclick={() => removePhoto(editing!)}>Apagar</button>{/if}
		<span class="sp"></span>
		<button class="btn pri" type="submit" form="fPhoto" disabled={form.busy}>Salvar</button>
	{/snippet}
</Inspector>

<Inspector bind:open={termOpen} title="Termos de uso de imagem" subtitle="Texto exato assinado pela cliente">
	{#each g?.history ?? [] as t (t.id)}
		<div class="card" style="padding:12px 14px;margin-bottom:12px">
			<div class="row-flex" style="gap:6px;margin-bottom:6px"><b class="grow">{t.scope === 'social' ? 'Histórico e divulgação' : 'Só no histórico'}</b>
				<span class="tag"><i style="background:{t.revoked_at ? 'var(--text2)' : 'var(--st-conf)'}"></i>{t.revoked_at ? `Revogado em ${dateBR(t.revoked_at)}` : 'Em vigor'}</span></div>
			<p style="margin:0 0 8px;font-size:14px">{t.term_text}</p>
			<svg class="sig-view" viewBox="0 0 600 200" aria-label="Assinatura de {t.signer_name}"><path d={t.signature_svg} /></svg>
			<p class="sec" style="margin:4px 0">Assinado por <b>{t.signer_name}</b> em {dateTimeBR(t.signed_at)}</p>
			<p class="hash">Código do documento: {t.term_hash}</p>
		</div>
	{/each}
</Inspector>

<style>
	.term-card { display: flex; gap: 12px; align-items: center; flex-wrap: wrap; padding: 12px 16px; margin-bottom: 12px; border-left: 3px solid var(--st-agu); }
	.term-card.ok { border-left-color: var(--st-conf); }
	.pairs { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: 14px; }
	.pair { overflow: hidden; margin: 0; }
	.ba { display: grid; grid-template-columns: 1fr 1fr; gap: 2px; background: var(--sep); }
	.half { position: relative; background: var(--surface); }
	.ph { display: block; width: 100%; padding: 0; border: 0; background: none; cursor: pointer; aspect-ratio: 3/4; }
	.ph img { width: 100%; height: 100%; object-fit: cover; display: block; }
	.ph.empty { display: grid; place-items: center; align-content: center; gap: 4px; background: var(--fill2); color: var(--text2); font-size: 13px; }
	.lbl { position: absolute; left: 8px; top: 8px; padding: 2px 8px; border-radius: var(--r-tag); background: var(--glass); backdrop-filter: blur(var(--blur)); font-size: 12px; font-weight: 600; }
	figcaption { display: flex; gap: 8px; align-items: baseline; padding: 8px 12px; font-size: 13px; }
	.ell { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
	.fld { display: grid; gap: 6px; font-size: 13px; font-weight: 600; }
</style>
