<script lang="ts">
	// Página do salão (MK-01) e reserva online (MK-02/03), sem login.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { PayKind, PublicService, SalonPage, SlotPro } from '#lib/api/types.ts';
	import { brl, duration, hm, phoneBR } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';

	const slug = page.params.slug ?? '';
	let s = $state<SalonPage | null>(null);
	let missing = $state(false);
	let loadErr = $state(false);
	async function load() {
		loadErr = false;
		try {
			s = await get<SalonPage>(`/public/salon/${encodeURIComponent(slug)}`);
		} catch (x) {
			if (x instanceof ApiError && x.status === 404) missing = true;
			else loadErr = true;
		}
	}
	$effect(() => {
		load();
	});
	// De onde veio (MK-13): ?origem=google|instagram.
	const source = ['google', 'instagram'].includes(page.url.searchParams.get('origem') ?? '') ? page.url.searchParams.get('origem') : null;
	// Indicação premiada (MK-11): ?indicacao=CÓDIGO.
	const refCode = (page.url.searchParams.get('indicacao') ?? '').trim().slice(0, 12);
	let referral = $state<{ referrer_first_name: string; referred_points: number } | null>(null);
	$effect(() => {
		if (refCode)
			get<{ referrer_first_name: string; referred_points: number }>(`/public/salon/${encodeURIComponent(slug)}/referral/${encodeURIComponent(refCode)}`)
				.then((r) => (referral = r))
				.catch(() => {});
	});
	const photo = (id: string) => `/api/public/salon/${encodeURIComponent(slug)}/photos/${id}`;
	const price = (x: PublicService) => (x.price_type === 'on_request' ? 'Sob consulta' : x.price_type === 'from' ? `a partir de ${brl(x.price_cents)}` : brl(x.price_cents));
	const avg = $derived(s && s.rating_count ? (s.rating_avg_x10 / 10).toLocaleString('pt-BR', { minimumFractionDigits: 1, maximumFractionDigits: 1 }) : '');
	const address = $derived.by(() => {
		const a = s?.salon.address ?? {};
		const l1 = [a.street, a.number].filter(Boolean).join(', ');
		const l2 = [a.district, [a.city, a.state].filter(Boolean).join('/')].filter(Boolean).join(' · ');
		return [l1, l2].filter(Boolean).join(' · ');
	});
	const categories = $derived.by(() => {
		const m = new Map<string, PublicService[]>();
		for (const x of s?.services ?? []) {
			const k = x.category ?? 'Serviços';
			m.set(k, [...(m.get(k) ?? []), x]);
		}
		return [...m.entries()];
	});

	// ---- Reserva ----
	type Step = 'services' | 'pro' | 'when' | 'details';
	let booking = $state(false);
	let step = $state<Step>('services');
	let chosen = $state<string[]>([]);
	let pro = $state<string | null>(null);
	let date = $state('');
	let slots = $state<SlotPro[] | null>(null);
	let slotsErr = $state('');
	let start = $state<number | null>(null);
	let f = $state({ name: '', phone: '', email: '', notes: '', marketing_opt_in: false, accept_terms: false });
	let pay = $state<PayKind | ''>('');
	let err = $state('');
	let errField = $state('');
	let busy = $state(false);
	let panel = $state<HTMLElement>();

	const order = $derived<Step[]>(s?.booking.flow === 'professional_first' ? ['pro', 'services', 'when', 'details'] : ['services', 'pro', 'when', 'details']);
	const stepNo = $derived(order.indexOf(step) + 1);
	const picked = $derived((s?.services ?? []).filter((x) => chosen.includes(x.id)).sort((a, b) => chosen.indexOf(a.id) - chosen.indexOf(b.id)));
	const total = $derived(picked.reduce((t, x) => t + x.price_cents, 0));
	const totalMin = $derived(picked.reduce((t, x) => t + x.duration_min, 0));
	const deposit = $derived(s ? Math.ceil((total * s.booking.deposit_bp) / 10000) : 0);
	// Profissionais que fazem todos os serviços escolhidos (ou todas, antes da escolha).
	const pros = $derived((s?.professionals ?? []).filter((p) => chosen.every((id) => p.service_ids.includes(id))));
	// Na ordem "profissional primeiro", só os serviços dela.
	const offered = $derived(s?.booking.flow === 'professional_first' && pro ? (s?.services ?? []).filter((x) => s?.professionals.find((p) => p.id === pro)?.service_ids.includes(x.id)) : (s?.services ?? []));
	const days = $derived.by(() => {
		if (!s) return [] as { iso: string; wd: string; d: string }[];
		const out = [];
		const [y = 2026, m = 1, d = 1] = s.booking.today.split('-').map(Number);
		const n = Math.min(s.booking.max_days + 1, 21);
		for (let i = 0; i < n; i++) {
			const dt = new Date(Date.UTC(y, m - 1, d + i));
			out.push({
				iso: dt.toISOString().slice(0, 10),
				wd: i === 0 ? 'Hoje' : i === 1 ? 'Amanhã' : dt.toLocaleDateString('pt-BR', { weekday: 'short', timeZone: 'UTC' }).replace('.', ''),
				d: dt.toLocaleDateString('pt-BR', { day: '2-digit', month: '2-digit', timeZone: 'UTC' })
			});
		}
		return out;
	});
	const starts = $derived([...new Set((slots ?? []).flatMap((x) => x.starts))].sort((a, b) => a - b));
	const proName = (id: string | null) => (id ? (s?.professionals.find((p) => p.id === id)?.display_name ?? '') : 'Qualquer profissional');
	const dateLabel = $derived(days.find((x) => x.iso === date));

	function begin(serviceId?: string) {
		booking = true;
		err = '';
		if (serviceId && !chosen.includes(serviceId)) chosen = [serviceId];
		step = order[0] ?? 'services';
		queueMicrotask(() => panel?.scrollIntoView({ behavior: 'smooth', block: 'start' }));
	}
	function toggle(id: string) {
		if (chosen.includes(id)) chosen = chosen.filter((x) => x !== id);
		else if (s && chosen.length < s.booking.max_services) chosen = [...chosen, id];
		start = null;
	}
	function next() {
		const i = order.indexOf(step);
		if (step === 'pro' && pro && !pros.some((p) => p.id === pro)) pro = null;
		if (i < order.length - 1) step = order[i + 1] ?? step;
		if (step === 'when' && !date) pickDate(days[0]?.iso ?? '', true);
		else if (step === 'when') fetchSlots();
		if (step === 'details' && !pay && s) pay = s.booking.options[0] ?? '';
	}
	function back() {
		const i = order.indexOf(step);
		if (i > 0) step = order[i - 1] ?? step;
		else booking = false;
	}
	// `auto`: na primeira abertura, pula dias sem horário livre (até uma semana).
	async function pickDate(iso: string, auto = false) {
		date = iso;
		start = null;
		await fetchSlots();
		if (auto && !slotsErr && starts.length === 0) {
			const i = days.findIndex((x) => x.iso === iso);
			const nxt = days[i + 1];
			if (nxt && i < 7) await pickDate(nxt.iso, true);
		}
	}
	async function fetchSlots() {
		if (!date || !chosen.length) return;
		slots = null;
		slotsErr = '';
		try {
			const q = new URLSearchParams({ date, services: chosen.join(',') });
			if (pro) q.set('professional_id', pro);
			slots = await get<SlotPro[]>(`/public/salon/${encodeURIComponent(slug)}/slots?${q}`);
		} catch (x) {
			slotsErr = x instanceof ApiError ? x.message : 'Não foi possível ver os horários.';
			slots = [];
		}
	}
	let depositRequired = $state(false);
	const payOptions = $derived(s ? s.booking.options.filter((o) => !depositRequired || o !== 'local') : []);
	async function confirm() {
		if (start === null || !pay) return;
		busy = true;
		err = '';
		errField = '';
		try {
			const r = await post<{ token: string }>(`/public/salon/${encodeURIComponent(slug)}/book`, {
				services: chosen,
				professional_id: pro,
				date,
				start_min: start,
				name: f.name,
				phone: f.phone,
				email: f.email || null,
				notes: f.notes,
				marketing_opt_in: f.marketing_opt_in,
				accept_terms: f.accept_terms,
				pay,
				referral: referral ? refCode : null,
				source
			});
			await goto(`/horario/${encodeURIComponent(r.token)}?novo=1`);
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível reservar. Tente de novo.';
			errField = x instanceof ApiError ? (x.field ?? '') : '';
			// Previsão de falta: o salão pede sinal para este horário.
			if (errField === 'deposit_required' && s) {
				depositRequired = true;
				pay = s.booking.options.find((o) => o !== 'local') ?? '';
			}
			if (x instanceof ApiError && x.status === 409) {
				start = null;
				fetchSlots();
			}
		} finally {
			busy = false;
		}
	}
	const PAY_LABEL: Record<PayKind, string> = { local: 'Pagar no salão', pix: 'Pix', card: 'Cartão de crédito' };
	const canNext = $derived(step === 'services' ? chosen.length > 0 : step === 'pro' ? true : step === 'when' ? start !== null : false);
	const waLink = $derived(s?.whatsapp ? `https://wa.me/${s.whatsapp.replace(/\D/g, '')}` : '');
</script>

<svelte:head>
	<title>{s ? `${s.salon.name} · Agende online` : 'Agende online'}</title>
	{#if s}<meta name="description" content={s.about.slice(0, 160) || `Agende seu horário no ${s.salon.name}.`} />{/if}
</svelte:head>

{#if missing}
	<main class="offer card">
		<h1 class="tlg" style="font-size:24px">Página não encontrada</h1>
		<p>Este salão não tem página no ar ou o endereço está errado.</p>
	</main>
{:else if loadErr}
	<main class="offer card">
		<h1 class="tlg" style="font-size:24px">Não foi possível abrir a página</h1>
		<p>Verifique a internet e tente de novo.</p>
		<button class="btn" onclick={load}>Tentar de novo</button>
	</main>
{:else if !s}
	<main class="sp-main"><div class="skeleton" style="height:360px;border-radius:16px"></div></main>
{:else}
	<main class="sp-main">
		<header class="sp-hero card">
			{#if s.photos[0]}
				<img class="sp-cover" src={photo(s.photos[0])} alt="Foto do {s.salon.name}" />
			{/if}
			<div class="sp-id">
				<h1>{s.salon.name}</h1>
				<p class="sec">
					{#if s.rating_count}<span class="sp-star" aria-label="Nota {avg} de 10">★ {avg}</span> · {s.rating_count} {s.rating_count === 1 ? 'avaliação' : 'avaliações'}{/if}
					{#if address}{s.rating_count ? ' · ' : ''}{address}{/if}
				</p>
				<div class="sp-links">
					{#if s.booking.enabled}<button class="btn pri lg" onclick={() => begin()}>Agendar horário</button>{/if}
					{#if waLink}<a class="btn lg" href={waLink} target="_blank" rel="noopener">WhatsApp</a>{/if}
					{#if s.instagram}<a class="btn lg" href="https://instagram.com/{s.instagram}" target="_blank" rel="noopener">@{s.instagram}</a>{/if}
				</div>
			</div>
		</header>

		{#if referral && s.booking.enabled}
			<div class="card sp-ref" role="status">
				<span class="sp-ref-i"><Icon name="gift" /></span>
				<span><b>{referral.referrer_first_name} indicou você!</b> Agende pela página e ganhe {referral.referred_points} pontos de fidelidade na primeira visita.</span>
			</div>
		{/if}

		{#if booking && s.booking.enabled}
			<section class="sp-book card" bind:this={panel} aria-label="Reserva">
				<div class="sp-bh">
					<button class="btn ghost sm" onclick={back}>{stepNo === 1 ? 'Fechar' : 'Voltar'}</button>
					<span class="cap">Passo {stepNo} de 4</span>
				</div>
				{#if step === 'services'}
					<h2>Escolha {s.booking.max_services > 1 ? `até ${s.booking.max_services} serviços` : 'o serviço'}</h2>
					{#if s.booking.max_services > 1}<p class="sec">Feitos em sequência, um depois do outro.</p>{/if}
					<div class="sp-opts">
						{#each offered as x (x.id)}
							<button class="sp-opt" aria-pressed={chosen.includes(x.id)} disabled={!chosen.includes(x.id) && chosen.length >= s.booking.max_services} onclick={() => toggle(x.id)}>
								<span><b>{x.name}</b><small class="sec">{duration(x.duration_min)}</small></span>
								<span class="sp-price">{price(x)}</span>
							</button>
						{:else}
							<p class="sec">Nenhum serviço disponível para agendar online.</p>
						{/each}
					</div>
				{:else if step === 'pro'}
					<h2>Com quem?</h2>
					<div class="sp-opts">
						<button class="sp-opt" aria-pressed={pro === null} onclick={() => (pro = null)}><span><b>Qualquer profissional</b><small class="sec">A primeira com horário livre</small></span></button>
						{#each pros as p (p.id)}
							<button class="sp-opt" aria-pressed={pro === p.id} onclick={() => (pro = p.id)}>
								<span class="sp-pro"><i style="background:{p.color}">{p.display_name.slice(0, 1)}</i><span><b>{p.display_name}</b>{#if p.bio}<small class="sec">{p.bio}</small>{/if}</span></span>
							</button>
						{/each}
					</div>
					{#if chosen.length && !pros.length}<p class="sec">Nenhuma profissional faz todos esses serviços juntos. Volte e tire um deles.</p>{/if}
				{:else if step === 'when'}
					<h2>Quando?</h2>
					<div class="sp-days" role="listbox" aria-label="Dia">
						{#each days as d (d.iso)}
							<button role="option" aria-selected={date === d.iso} class="sp-day" onclick={() => pickDate(d.iso)}><small>{d.wd}</small><b>{d.d}</b></button>
						{/each}
					</div>
					{#if slots === null}
						<div class="skeleton" style="height:96px"></div>
					{:else if slotsErr}
						<div class="banner err" role="alert">{slotsErr}</div>
					{:else if starts.length === 0}
						<p class="sec">Sem horários livres neste dia{pro ? ` com ${proName(pro)}` : ''}. Tente outro dia.</p>
					{:else}
						<div class="sp-slots">
							{#each starts as m (m)}
								<button class="chip" aria-pressed={start === m} onclick={() => (start = m)}>{hm(m)}</button>
							{/each}
						</div>
					{/if}
				{:else}
					<h2>Seus dados</h2>
					<div class="sp-sum">
						<b>{dateLabel?.wd}, {dateLabel?.d} às {start !== null ? hm(start) : ''}</b>
						<span class="sec">{picked.map((x) => x.name).join(' + ')} · {duration(totalMin)} · {proName(pro)}</span>
						<span>Total {brl(total)}{#if s.booking.deposit_bp > 0} · sinal agora: <b>{brl(deposit)}</b>{/if}</span>
					</div>
					<form class="sp-form" onsubmit={(e) => { e.preventDefault(); confirm(); }}>
						<div class="field"><label for="b-name">Nome</label><input id="b-name" class="inp" autocomplete="name" bind:value={f.name} required />{#if errField === 'name'}<span class="err" role="alert">{err}</span>{/if}</div>
						<div class="field"><label for="b-phone">Celular (WhatsApp)</label><input id="b-phone" class="inp" type="tel" inputmode="tel" autocomplete="tel" placeholder="(11) 99999-9999" bind:value={f.phone} required />{#if errField === 'phone'}<span class="err" role="alert">{err}</span>{:else}<span class="help">Enviamos a confirmação e o lembrete por aqui.</span>{/if}</div>
						<div class="field"><label for="b-mail">E-mail (opcional)</label><input id="b-mail" class="inp" type="email" autocomplete="email" bind:value={f.email} />{#if errField === 'email'}<span class="err" role="alert">{err}</span>{/if}</div>
						<div class="field"><label for="b-notes">Observação (opcional)</label><textarea id="b-notes" class="inp" rows="2" maxlength="500" bind:value={f.notes}></textarea></div>
						{#if s.booking.options.length > 1 || s.booking.deposit_bp > 0}
							<fieldset class="sp-pay">
								<legend>{s.booking.deposit_bp > 0 ? `Como pagar o sinal de ${brl(deposit)}` : depositRequired ? 'Como pagar o sinal' : 'Como prefere pagar'}</legend>
								{#if errField === 'deposit_required'}<div class="banner warn" role="alert" style="border-radius:10px;margin-bottom:8px">{err}</div>{/if}
								{#each payOptions as o (o)}
									<label class="sp-radio"><input type="radio" name="pay" value={o} bind:group={pay} /> {PAY_LABEL[o]}</label>
								{/each}
								{#if errField === 'pay'}<span class="err" role="alert">{err}</span>{/if}
							</fieldset>
						{/if}
						<label class="sp-check"><input type="checkbox" bind:checked={f.marketing_opt_in} /> Quero receber novidades e promoções do salão pelo WhatsApp.</label>
						<label class="sp-check"><input type="checkbox" bind:checked={f.accept_terms} required /> Li e aceito a política de privacidade e posso cancelar pelo link até {s.booking.cancel_hours} horas antes.</label>
						{#if s.booking.deposit_bp > 0}<p class="sec" style="font-size:13px;margin:0">O sinal vira crédito para usar no dia. Se você cancelar no prazo, o crédito continua seu.</p>{/if}
						{#if err && !['name', 'phone', 'email', 'pay', 'deposit_required'].includes(errField)}<div class="banner err" role="alert">{err}</div>{/if}
						<button class="btn pri lg" disabled={busy || !f.accept_terms}>{busy ? 'Reservando…' : s.booking.deposit_bp > 0 || depositRequired ? 'Reservar e pagar o sinal' : 'Confirmar reserva'}</button>
					</form>
				{/if}
				{#if step !== 'details'}
					<div class="sp-next">
						{#if chosen.length}<span class="sec">{chosen.length} {chosen.length === 1 ? 'serviço' : 'serviços'} · {duration(totalMin)} · {brl(total)}</span>{/if}
						<button class="btn pri" disabled={!canNext} onclick={next}>Continuar</button>
					</div>
				{/if}
			</section>
		{/if}

		{#if s.about || s.amenities.length}
			<section class="sp-sec">
				<h2>Sobre</h2>
				{#if s.about}<p class="sp-about">{s.about}</p>{/if}
				{#if s.amenities.length}<ul class="sp-am">{#each s.amenities as a (a)}<li class="tag">{a}</li>{/each}</ul>{/if}
			</section>
		{/if}

		{#if s.photos.length > 1}
			<section class="sp-sec">
				<h2>Fotos</h2>
				<div class="sp-gal">{#each s.photos.slice(1) as id, i (id)}<img src={photo(id)} alt="Foto {i + 2} do salão" loading="lazy" />{/each}</div>
			</section>
		{/if}

		{#if s.services.length}
			<section class="sp-sec">
				<h2>Serviços</h2>
				{#each categories as [cat, list] (cat)}
					{#if categories.length > 1}<h3 class="cap">{cat}</h3>{/if}
					<div class="list card">
						{#each list as x (x.id)}
							<div class="li sp-svc">
								<span class="grow"><b>{x.name}</b><small class="sec">{duration(x.duration_min)}{x.description ? ` · ${x.description}` : ''}</small></span>
								<span class="sp-price">{price(x)}</span>
								{#if s.booking.enabled}<button class="btn sm" onclick={() => begin(x.id)}>Agendar</button>{/if}
							</div>
						{/each}
					</div>
				{/each}
			</section>
		{/if}

		{#if s.professionals.length}
			<section class="sp-sec">
				<h2>Equipe</h2>
				<div class="sp-team">
					{#each s.professionals as p (p.id)}
						<div class="sp-mem card"><i style="background:{p.color}">{p.display_name.slice(0, 1)}</i><b>{p.display_name}</b>{#if p.bio}<small class="sec">{p.bio}</small>{/if}</div>
					{/each}
				</div>
			</section>
		{/if}

		{#if s.reviews.length}
			<section class="sp-sec">
				<h2>Avaliações</h2>
				<div class="sp-revs">
					{#each s.reviews as r, i (i)}
						<figure class="card sp-rev">
							<span class="sp-star">★ {r.score}</span>
							{#if r.comment}<blockquote>{r.comment}</blockquote>{/if}
							<figcaption class="sec">{r.first_name}{r.professional ? ` · com ${r.professional}` : ''}</figcaption>
						</figure>
					{/each}
				</div>
			</section>
		{/if}

		<section class="sp-sec">
			<h2>Horário de funcionamento</h2>
			<div class="list card">
				{#each s.hours as h (h.weekday)}
					<div class="li sp-hr"><span class="grow">{h.label}</span><span class:sec={!h.open}>{h.open ? `${h.open} às ${h.close}` : 'Fechado'}</span></div>
				{/each}
			</div>
			{#if s.salon.phone}<p class="sec" style="margin-top:8px">Telefone: {phoneBR(s.salon.phone)}</p>{/if}
		</section>
		<footer class="sp-foot sec">Agendamento por Mayas Control</footer>
	</main>
{/if}

<style>
	.sp-main { max-width: 760px; margin: 0 auto; padding: 16px 16px 48px; display: grid; gap: 20px; }
	.sp-hero { overflow: hidden; padding: 0; }
	.sp-cover { width: 100%; aspect-ratio: 16/7; object-fit: cover; display: block; background: var(--fill); }
	.sp-id { padding: 20px; display: grid; gap: 6px; }
	.sp-id h1 { margin: 0; font-size: 28px; letter-spacing: -0.02em; }
	.sp-id p { margin: 0; }
	.sp-star { color: var(--text); font-weight: 600; font-variant-numeric: tabular-nums; }
	.sp-links { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 8px; }
	.sp-sec h2, .sp-book h2 { font-size: 20px; margin: 0 0 10px; letter-spacing: -0.01em; }
	.sp-sec h3 { margin: 14px 0 6px; }
	.sp-about { white-space: pre-line; margin: 0 0 10px; }
	.sp-am { list-style: none; padding: 0; margin: 0; display: flex; flex-wrap: wrap; gap: 6px; }
	.sp-am .tag { height: 26px; padding: 0 10px; font-size: 13px; background: var(--fill); }
	.sp-gal { display: grid; grid-template-columns: repeat(auto-fill, minmax(160px, 1fr)); gap: 8px; }
	.sp-gal img { width: 100%; aspect-ratio: 4/3; object-fit: cover; border-radius: 12px; background: var(--fill); }
	.sp-svc { gap: 12px; }
	.sp-svc .grow, .sp-opt span { display: grid; gap: 2px; text-align: left; }
	.sp-price { font-variant-numeric: tabular-nums; white-space: nowrap; }
	.sp-team { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 8px; }
	.sp-mem { padding: 14px; display: grid; gap: 4px; justify-items: start; }
	.sp-mem i, .sp-pro i { width: 36px; height: 36px; border-radius: 50%; display: grid; place-items: center; color: #fff; font-style: normal; font-weight: 600; }
	.sp-revs { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 8px; }
	.sp-rev { margin: 0; padding: 14px; display: grid; gap: 6px; align-content: start; }
	.sp-rev blockquote { margin: 0; }
	.sp-hr { min-height: 40px; }
	.sp-foot { text-align: center; font-size: 12px; }
	.sp-book { padding: 16px; display: grid; gap: 10px; scroll-margin-top: 12px; }
	.sp-book h2 { margin: 0; }
	.sp-book p { margin: 0; }
	.sp-bh { display: flex; align-items: center; justify-content: space-between; }
	.sp-opts { display: grid; gap: 8px; }
	.sp-opt { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 56px; padding: 10px 14px; border-radius: 12px; border: 1px solid var(--sep); background: var(--surface); cursor: pointer; font: inherit; color: inherit; }
	.sp-opt[aria-pressed='true'] { border-color: var(--accent); box-shadow: inset 0 0 0 1px var(--accent); }
	.sp-opt:disabled { opacity: 0.5; cursor: not-allowed; }
	.sp-pro { display: flex !important; align-items: center; gap: 10px; }
	.sp-days { display: flex; gap: 6px; overflow-x: auto; padding-bottom: 4px; scroll-snap-type: x mandatory; }
	.sp-day { flex: 0 0 auto; display: grid; gap: 2px; justify-items: center; min-width: 64px; padding: 8px; border-radius: 12px; border: 1px solid var(--sep); background: var(--surface); cursor: pointer; font: inherit; color: inherit; scroll-snap-align: start; }
	.sp-day small { text-transform: capitalize; font-size: 12px; color: var(--text2); }
	.sp-day[aria-selected='true'] { border-color: var(--accent); box-shadow: inset 0 0 0 1px var(--accent); }
	.sp-slots { display: grid; grid-template-columns: repeat(auto-fill, minmax(76px, 1fr)); gap: 6px; }
	.sp-slots .chip { justify-content: center; min-height: 40px; font-variant-numeric: tabular-nums; }
	.sp-next { display: flex; align-items: center; justify-content: flex-end; gap: 12px; position: sticky; bottom: 0; padding-top: 8px; background: var(--surface); }
	.sp-sum { display: grid; gap: 2px; padding: 12px; border-radius: 12px; background: var(--fill); }
	.sp-form { display: grid; gap: 12px; }
	.sp-pay { border: 0; padding: 0; margin: 0; display: grid; gap: 6px; }
	.sp-pay legend { font-size: 13px; font-weight: 500; margin-bottom: 4px; }
	.sp-radio, .sp-check { display: flex; gap: 8px; align-items: flex-start; font-size: 14px; min-height: 28px; }
	.sp-radio input, .sp-check input { margin-top: 3px; accent-color: var(--accent); }
	.sp-ref { display: flex; gap: 12px; align-items: center; padding: 14px 18px; margin-top: 12px; background: color-mix(in srgb, var(--accent) 10%, var(--surface)); }
	.sp-ref-i { color: var(--accent); display: grid; place-items: center; width: 36px; height: 36px; border-radius: 18px; background: var(--surface); flex: none; }
</style>
