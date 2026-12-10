<script lang="ts">
	// Página do salão (MK-01) e regras da reserva online (MK-02/03).
	import { ApiError, api, del, get, put } from '#lib/api/client.ts';
	import type { PageSettings } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import { phoneBR } from '#lib/format.ts';

	const canEdit = $derived(session.can('marketing', 'edit'));
	let data = $state<PageSettings | null>(null);
	let failed = $state(false);
	let f = $state<{ page: PageSettings['page']; booking: PageSettings['booking']; notice_h: number; max_days: number; cancel_h: number; deposit_pct: number } | null>(null);
	let err = $state('');
	let errField = $state('');
	let busy = $state(false);
	let fileInput = $state<HTMLInputElement>();

	function fill(d: PageSettings) {
		data = d;
		f = {
			page: { ...structuredClone($state.snapshot(d.page)), whatsapp: d.page.whatsapp ? phoneBR(d.page.whatsapp) : '' },
			booking: structuredClone($state.snapshot(d.booking)),
			notice_h: Math.round(d.online_min_notice_min / 60),
			max_days: d.online_max_days,
			cancel_h: d.online_cancel_hours,
			deposit_pct: d.booking.deposit_bp / 100
		};
	}
	async function load() {
		try {
			fill(await get<PageSettings>('/public-page'));
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		load();
	});

	async function save() {
		if (!f) return;
		busy = true;
		err = '';
		errField = '';
		try {
			const body = {
				page: f.page,
				booking: { ...f.booking, deposit_bp: Math.round((Number(f.deposit_pct) || 0) * 100) },
				online_min_notice_min: Math.round((Number(f.notice_h) || 0) * 60),
				online_max_days: Number(f.max_days) || 0,
				online_cancel_hours: Number(f.cancel_h) || 0
			};
			fill(await put<PageSettings>('/public-page', body));
			toasts.show('Página salva');
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
			errField = x instanceof ApiError ? (x.field ?? '') : '';
			if (!errField) toasts.error(x);
		} finally {
			busy = false;
		}
	}
	const fe = (k: string) => (errField === k ? err : '');

	function toggleAmenity(a: string) {
		if (!f) return;
		f.page.amenities = f.page.amenities.includes(a) ? f.page.amenities.filter((x) => x !== a) : [...f.page.amenities, a];
	}
	async function upload(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!file) return;
		const fd = new FormData();
		fd.append('file', file);
		try {
			const d = await api<PageSettings>('/public-page/photos', { method: 'POST', body: fd });
			// Mantém o que já foi digitado; só troca as fotos.
			if (f) f.page.photos = d.page.photos;
			if (data) data.photos = d.photos;
			toasts.show('Foto enviada');
		} catch (x) {
			toasts.error(x);
		} finally {
			if (fileInput) fileInput.value = '';
		}
	}
	async function removePhoto(id: string) {
		if (!f || !(await dialog.confirm('Tirar esta foto?', 'Ela sai da página e é apagada.', 'Tirar foto'))) return;
		try {
			await del(`/files/${id}`);
			f.page.photos = f.page.photos.filter((x) => x !== id);
			if (data) data.photos = data.photos.filter((x) => x.id !== id);
			toasts.show('Foto removida. Salve para publicar.');
		} catch (x) {
			toasts.error(x);
		}
	}
	function first(id: string) {
		if (!f) return;
		f.page.photos = [id, ...f.page.photos.filter((x) => x !== id)];
	}
	async function copy() {
		if (!data) return;
		try {
			await navigator.clipboard.writeText(data.url);
			toasts.show('Link copiado');
		} catch {
			toasts.show(data.url);
		}
	}
	const photoUrl = (id: string) => `/api/public/salon/${data?.slug}/photos/${id}`;
	const live = $derived(!!f && (f.page.enabled || f.booking.enabled));
</script>

{#if failed}
	<Empty text="Não foi possível carregar a página do salão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data || !f}
	<div class="skeleton" style="height:420px"></div>
{:else}
	<div class="pp-link card">
		<div class="grow">
			<span class="cap">{live ? 'Página no ar' : 'Página fora do ar'}</span>
			<a class="pp-url" href="/s/{data.slug}" target="_blank" rel="noopener">{data.url}</a>
			<small class="sec">Coloque na bio do Instagram e no Google. As mensagens automáticas já usam este link.</small>
		</div>
		<button class="btn" onclick={copy}><Icon name="copy" />Copiar link</button>
		<a class="btn" href="/s/{data.slug}" target="_blank" rel="noopener">Ver página</a>
	</div>

	{#if f.booking.enabled && (data.online_services === 0 || data.online_professionals === 0)}
		<div class="banner warn card pp-b" role="status">
			<Icon name="alert" />Nenhum {data.online_services === 0 ? 'serviço' : 'profissional'} está liberado para agendamento online. Marque em Catálogo e em Equipe ("Agenda online").
		</div>
	{/if}
	{#if f.booking.deposit_bp > 0 || f.deposit_pct > 0}
		{#if (f.booking.pay_pix && !data.pix_ready) || (f.booking.pay_card && !data.card_ready)}
			<div class="banner warn card pp-b" role="status">
				<Icon name="alert" />{f.booking.pay_pix && !data.pix_ready ? 'Cadastre a chave Pix e ative a forma Pix em Financeiro.' : 'Ative uma forma de pagamento de crédito em Financeiro.'}
			</div>
		{/if}
		{#if data.pix_simulated || data.card_simulated}
			<p class="sec pp-p">Pagamentos em modo de teste: a cliente vê um botão "Pagar (simulado)" até o salão conectar um banco ou maquininha online.</p>
		{/if}
	{/if}

	<form class="pp-grid" onsubmit={(e) => { e.preventDefault(); save(); }}>
		<section class="card pp-sec">
			<h2 class="cap">Página do salão</h2>
			<label class="sw-row"><span>Página no ar<small class="sec">Mostra fotos, serviços com preço, equipe, horários e avaliações.</small></span><input type="checkbox" class="sw" bind:checked={f.page.enabled} disabled={!canEdit} /></label>
			<Field label="Sobre o salão" id="pp-about" error={fe('about')} help="Até 1.500 caracteres. Conte o que faz o salão especial.">
				<textarea id="pp-about" class="inp" rows="4" maxlength="1500" bind:value={f.page.about} disabled={!canEdit}></textarea>
			</Field>
			<div class="grid2">
				<Field label="Instagram" id="pp-ig" error={fe('instagram')} help="Só o usuário, sem @.">
					<input id="pp-ig" class="inp" bind:value={f.page.instagram} disabled={!canEdit} placeholder="seusalao" />
				</Field>
				<Field label="WhatsApp de contato" id="pp-wa" error={fe('whatsapp')} help="Com DDD.">
					<input id="pp-wa" class="inp" inputmode="tel" bind:value={f.page.whatsapp} disabled={!canEdit} placeholder="(11) 99999-9999" />
				</Field>
			</div>
			<fieldset class="pp-fs">
				<legend class="lbl">Comodidades</legend>
				<div class="pp-chips">
					{#each data.amenity_suggestions as a (a)}
						<button type="button" class="chip" aria-pressed={f.page.amenities.includes(a)} disabled={!canEdit} onclick={() => toggleAmenity(a)}>{a}</button>
					{/each}
				</div>
				{#if fe('amenities')}<span class="err" role="alert">{fe('amenities')}</span>{/if}
			</fieldset>
			<label class="sw-row"><span>Mostrar avaliações<small class="sec">Só notas 7 ou mais, com permissão da cliente e o primeiro nome.</small></span><input type="checkbox" class="sw" bind:checked={f.page.show_reviews} disabled={!canEdit} /></label>
			<div class="pp-fs">
				<span class="lbl">Fotos <small class="sec">({f.page.photos.length} de 8; a primeira é a capa)</small></span>
				{#if f.page.photos.length === 0}
					<p class="sec" style="margin:4px 0 8px">Sem fotos ainda. Fachada, ambiente e trabalhos prontos ajudam a cliente a escolher.</p>
				{/if}
				<div class="pp-photos">
					{#each f.page.photos as id, i (id)}
						<figure class="pp-ph" class:cover={i === 0}>
							<img src={photoUrl(id)} alt="Foto {i + 1} do salão" loading="lazy" />
							{#if canEdit}
								<div class="pp-ph-act">
									{#if i > 0}<button type="button" class="btn sm" onclick={() => first(id)}>Capa</button>{/if}
									<button type="button" class="btn sm" aria-label="Tirar foto {i + 1}" onclick={() => removePhoto(id)}><Icon name="trash" /></button>
								</div>
							{/if}
						</figure>
					{/each}
					{#if canEdit && f.page.photos.length < 8}
						<label class="pp-add">
							<Icon name="plus" /><span>Enviar foto</span>
							<input bind:this={fileInput} type="file" accept="image/png,image/jpeg,image/webp" onchange={upload} class="vh" />
						</label>
					{/if}
				</div>
			</div>
		</section>

		<section class="card pp-sec">
			<h2 class="cap">Reserva online</h2>
			<label class="sw-row"><span>Aceitar reservas pela página<small class="sec">A cliente escolhe serviços, profissional e horário livre, sem ligar.</small></span><input type="checkbox" class="sw" bind:checked={f.booking.enabled} disabled={!canEdit} /></label>
			<div class="field">
				<span class="lbl">A cliente escolhe primeiro</span>
				<Seg label="Ordem da reserva" bind:value={f.booking.flow} options={[['service_first', 'O serviço'], ['professional_first', 'A profissional']]} />
			</div>
			<div class="grid2">
				<Field label="Serviços por reserva" id="pp-max" error={fe('max_services')} help="Feitos em sequência, um depois do outro.">
					<input id="pp-max" class="inp" type="number" min="1" max="6" bind:value={f.booking.max_services} disabled={!canEdit} />
				</Field>
				<Field label="Antecedência mínima" id="pp-not" error={fe('online_min_notice_min')} help="Em horas.">
					<input id="pp-not" class="inp" type="number" min="0" max="168" bind:value={f.notice_h} disabled={!canEdit} />
				</Field>
				<Field label="Agenda aberta até" id="pp-days" error={fe('online_max_days')} help="Dias à frente.">
					<input id="pp-days" class="inp" type="number" min="1" max="365" bind:value={f.max_days} disabled={!canEdit} />
				</Field>
				<Field label="Cancelar pelo link até" id="pp-can" error={fe('online_cancel_hours')} help="Horas antes do horário.">
					<input id="pp-can" class="inp" type="number" min="0" max="168" bind:value={f.cancel_h} disabled={!canEdit} />
				</Field>
			</div>
			<h3 class="cap pp-h3">Pagamento</h3>
			<div class="grid2">
				<Field label="Sinal" id="pp-dep" error={fe('deposit_bp')} help="% do total, de 5 em 5. 0 = sem sinal; 100 = paga tudo.">
					<input id="pp-dep" class="inp" type="number" min="0" max="100" step="5" bind:value={f.deposit_pct} disabled={!canEdit} />
				</Field>
				<Field label="Prazo para pagar" id="pp-hold" error={fe('hold_min')} help="Minutos. Depois disso o horário é liberado.">
					<input id="pp-hold" class="inp" type="number" min="10" max="240" bind:value={f.booking.hold_min} disabled={!canEdit} />
				</Field>
			</div>
			<label class="sw-row"><span>Pagar no salão<small class="sec">{f.deposit_pct > 0 ? 'Não vale quando há sinal.' : 'A cliente paga no dia, na comanda.'}</small></span><input type="checkbox" class="sw" bind:checked={f.booking.pay_local} disabled={!canEdit} /></label>
			<label class="sw-row"><span>Pix</span><input type="checkbox" class="sw" bind:checked={f.booking.pay_pix} disabled={!canEdit} /></label>
			<label class="sw-row"><span>Cartão de crédito</span><input type="checkbox" class="sw" bind:checked={f.booking.pay_card} disabled={!canEdit} /></label>
			{#if fe('pay_local')}<span class="err" role="alert">{fe('pay_local')}</span>{/if}
			<p class="sec pp-p" style="margin:8px 0 0">O sinal pago vira crédito da cliente e é usado na comanda do dia. Se ela cancelar no prazo, o crédito continua com ela.</p>
		</section>

		{#if canEdit}
			<div class="pp-save">
				{#if err && !errField}<span class="err" role="alert">{err}</span>{/if}
				<button class="btn pri" disabled={busy}>{busy ? 'Salvando…' : 'Salvar'}</button>
			</div>
		{/if}
	</form>
{/if}

<style>
	.pp-link { display: flex; align-items: center; gap: 12px; padding: 16px; margin-bottom: 16px; flex-wrap: wrap; }
	.pp-link .grow { display: grid; gap: 2px; min-width: 220px; }
	.pp-url { font-size: 17px; font-weight: 600; color: var(--accent); word-break: break-all; }
	.pp-b { margin-bottom: 12px; border-radius: 12px; }
	.pp-p { font-size: 13px; margin: 0 0 12px; }
	.pp-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 16px; align-items: start; }
	.pp-sec { padding: 16px; display: grid; gap: 12px; }
	.pp-sec h2 { margin: 0; }
	.pp-h3 { margin: 8px 0 0; }
	.sw-row span { display: grid; gap: 2px; }
	.sw-row small { font-size: 12px; }
	.pp-fs { border: 0; padding: 0; margin: 0; display: grid; gap: 8px; }
	.lbl { font-size: 13px; font-weight: 500; }
	.pp-chips { display: flex; flex-wrap: wrap; gap: 6px; }
	.pp-photos { display: grid; grid-template-columns: repeat(auto-fill, minmax(110px, 1fr)); gap: 8px; }
	.pp-ph { position: relative; margin: 0; aspect-ratio: 4/3; border-radius: 10px; overflow: hidden; background: var(--fill); }
	.pp-ph img { width: 100%; height: 100%; object-fit: cover; display: block; }
	.pp-ph.cover { outline: 2px solid var(--accent); outline-offset: -2px; }
	.pp-ph-act { position: absolute; right: 4px; bottom: 4px; display: flex; gap: 4px; }
	.pp-add { aspect-ratio: 4/3; border: 1px dashed var(--sep); border-radius: 10px; display: grid; place-items: center; align-content: center; gap: 4px; cursor: pointer; color: var(--text2); font-size: 13px; }
	.pp-add:focus-within { outline: 2px solid var(--accent); }
	.vh { position: absolute; width: 1px; height: 1px; opacity: 0; }
	.pp-save { grid-column: 1 / -1; display: flex; justify-content: flex-end; align-items: center; gap: 12px; position: sticky; bottom: 0; padding: 12px 0; background: var(--bg); }
	@media (max-width: 900px) { .pp-grid { grid-template-columns: 1fr; } }
</style>
