<script lang="ts">
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type { AgendaBlock, AgendaItem, AgendaPro, AgendaView, ApptStatus, AppointmentDetail, Service } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, hm, initials } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import ApptForm, { type Draft } from '#lib/agenda/ApptForm.svelte';
	import ApptPanel from '#lib/agenda/ApptPanel.svelte';
	import BlockForm from '#lib/agenda/BlockForm.svelte';
	import WaitPanel from '#lib/agenda/WaitPanel.svelte';
	import SettingsForm from '#lib/agenda/SettingsForm.svelte';
	import NoShowForm from '#lib/agenda/NoShowForm.svelte';
	import ReceptionPanel from '#lib/agenda/ReceptionPanel.svelte';
	import {
		STATUS, addDays, addMonths, isClosed, isOff, lanes, longDay, monthName, monthStart, parseDay, shortDay, statusColor, weekStart
	} from '#lib/agenda/status.ts';

	type View = 'day' | 'week' | 'month';
	const sp = page.url.searchParams;
	let view = $state<View>((sp.get('visao') as View) || 'day');
	let date = $state(sp.get('data') || '');
	let proF = $state(sp.get('prof') || 'all');
	let group = $state('');
	let stF = $state<ApptStatus | null>(null);
	let showOff = $state(false);

	let data = $state<AgendaView | null>(null);
	let services = $state<Service[]>([]);
	let failed = $state(false);

	const range = $derived.by(() => {
		if (!date) return null;
		if (view === 'day') return { from: date, to: date };
		if (view === 'week') {
			const s = weekStart(date);
			return { from: s, to: addDays(s, 6) };
		}
		const s = weekStart(monthStart(date));
		return { from: s, to: addDays(s, 41) };
	});

	let seq = 0;
	async function load() {
		const r = range;
		const my = ++seq;
		try {
			const p = qs({ from: r?.from, to: r?.to, professional_id: proF !== 'all' && view !== 'day' ? proF : null });
			const v = await get<AgendaView>(`/agenda${p}`);
			if (my !== seq) return;
			data = v;
			if (!date) date = v.today;
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void range; void proF; void view;
		load();
	});
	$effect(() => {
		get<Service[]>('/catalog/services').then((s) => (services = s)).catch(() => {});
	});
	// Recursos físicos (AG-13): sala, maca, laser, lavatório com agenda própria.
	type Res = { id: string; name: string; kind: string; quantity: number; active: boolean };
	type ResBooking = {
		resource_id: string; appointment_id: string; item_id: string; day: string; start_min: number; duration_min: number;
		status: ApptStatus; service_name: string; professional_name: string; client_name: string | null;
	};
	let resources = $state<Res[]>([]);
	let byRes = $state(sp.get('recursos') === '1');
	let resBookings = $state<ResBooking[]>([]);
	$effect(() => {
		get<Res[]>('/catalog/resources').then((r) => (resources = r.filter((x) => x.active))).catch(() => {});
	});
	$effect(() => {
		if (!byRes || view !== 'day' || !date) return;
		void data;
		get<ResBooking[]>('/agenda/resources' + qs({ from: date, to: date })).then((r) => (resBookings = r)).catch(() => {});
	});
	const KIND: Record<string, string> = { station: 'Estação', room: 'Sala', equipment: 'Equipamento' };
	// Mantém a URL em dia (voltar/compartilhar).
	$effect(() => {
		if (!date) return;
		const u = new URL(page.url.href);
		u.searchParams.set('visao', view);
		u.searchParams.set('data', date);
		if (byRes) u.searchParams.set('recursos', '1');
		else u.searchParams.delete('recursos');
		if (proF === 'all') u.searchParams.delete('prof');
		else u.searchParams.set('prof', proF);
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
	// Atualiza a linha do "agora" e o que outras pessoas marcaram.
	$effect(() => {
		const t = setInterval(() => !drag && load(), 60_000);
		return () => clearInterval(t);
	});

	const settings = $derived(data?.settings);
	// Previsão de falta (AG-15): risco médio/alto por agendamento.
	const riskOf = $derived(new Map((data?.risk ?? []).map((r) => [r.appointment_id, r])));
	const D0 = $derived(settings?.day_start_min ?? 480);
	const D1 = $derived(settings?.day_end_min ?? 1260);
	const groups = $derived([...new Set((data?.professionals ?? []).map((p) => p.agenda_group).filter(Boolean))] as string[]);
	const pros = $derived((data?.professionals ?? []).filter((p) => !group || p.agenda_group === group));
	const cols = $derived(proF === 'all' ? pros : pros.filter((p) => p.id === proF));
	const pro = (id: string | null) => data?.professionals.find((p) => p.id === id);

	function visible(i: AgendaItem) {
		if (isOff(i.status) && !showOff) return false;
		if (stF && i.status !== stF && !isOff(i.status)) return false;
		return true;
	}
	const dayItems = $derived((data?.items ?? []).filter((i) => i.day === date));
	const counts = $derived.by(() => {
		const c: Partial<Record<ApptStatus, number>> = {};
		for (const i of view === 'day' ? dayItems : (data?.items ?? [])) c[i.status] = (c[i.status] ?? 0) + 1;
		return c;
	});
	const subtitle = $derived.by(() => {
		if (!date || !data) return '';
		const list = (view === 'day' ? dayItems : data.items).filter((i) => !isOff(i.status));
		const appts = new Set(list.map((i) => i.appointment_id)).size;
		const money = list.reduce((s, i) => s + i.price_cents, 0);
		const when = view === 'day' ? longDay(date) : view === 'week' ? `Semana de ${shortDay(range!.from)} a ${shortDay(range!.to)}` : monthName(date);
		const cap = when.charAt(0).toUpperCase() + when.slice(1);
		return `${cap} · ${appts} ${appts === 1 ? 'atendimento' : 'atendimentos'} · ${brl(money)} previstos`;
	});

	function shift(n: number) {
		if (!date) return;
		date = view === 'day' ? addDays(date, n) : view === 'week' ? addDays(date, 7 * n) : addMonths(date, n);
	}

	// ---- inspetor ----
	type Mode = 'appt' | 'form' | 'block' | 'wait' | 'settings' | 'reception' | null;
	let mode = $state<Mode>(null);
	let open = $state(false);
	let selected = $state<string | null>(null);
	let draft = $state<Draft | null>(null);
	let blockPreset = $state<{ professional_id: string | null; date: string; start_min: number }>({ professional_id: null, date: '', start_min: 0 });
	let selectedBlock = $state<AgendaBlock | null>(null);

	function show(m: Mode) {
		mode = m;
		open = true;
	}
	function closeInsp() {
		open = false;
		mode = null;
		selected = null;
	}
	function newDraft(proId?: string, day?: string, start?: number) {
		const p = proId ?? (proF !== 'all' ? proF : cols[0]?.id) ?? '';
		const s = services.find((x) => x.active);
		draft = {
			client: null,
			notes: '',
			status: 'unconfirmed',
			origin: 'reception',
			items: [{ service_id: s?.id ?? '', professional_id: p, date: day ?? date, start_min: start ?? Math.max(D0, 600), duration_min: s?.duration_min ?? 60, price_cents: null }],
			repeat: false,
			recurrence: { frequency: 'weekly', interval: 1, count: 4 }
		};
		selected = null;
		show('form');
	}
	function editDraft(d: AppointmentDetail) {
		draft = {
			id: d.id,
			version: d.version,
			client: d.client_id ? { id: d.client_id, name: d.items[0]?.client_name ?? 'Cliente', phone: d.items[0]?.client_phone } : null,
			notes: d.notes,
			status: 'unconfirmed',
			origin: d.origin,
			items: d.items.map((i) => ({ id: i.id, service_id: i.service_id, professional_id: i.professional_id, date: i.day, start_min: i.start_min, duration_min: i.duration_min, price_cents: i.price_cents })),
			repeat: false,
			recurrence: { frequency: 'weekly', interval: 1, count: 4 }
		};
		show('form');
	}
	function saved(d: AppointmentDetail, ids: string[], deposit?: number | null) {
		const first = d.items[0];
		const name = first?.client_name?.split(' ')[0] ?? 'Sem cliente';
		const editing = !!draft?.id;
		toasts.show(
			editing
				? `${name}: agendamento atualizado`
				: `Agendado: ${name}, ${first ? hm(first.start_min) : ''} com ${pro(first?.professional_id ?? null)?.display_name ?? ''}${ids.length > 1 ? ` (+${ids.length - 1} repetições)` : ''}${deposit ? `. Risco de falta alto: sinal de ${brl(deposit)} pedido pelo WhatsApp` : ''}`,
			editing || !session.can('agenda', 'delete')
				? undefined
				: async () => {
						for (const id of ids) await fetch(`/api/agenda/appointments/${id}`, { method: 'DELETE' });
						load();
					}
		);
		if (first && first.day !== date && view === 'day') date = first.day;
		selected = d.id;
		show('appt');
		load();
	}
	// Sem internet: o agendamento fica na fila do aparelho e entra na agenda quando a conexão voltar.
	function savedOffline() {
		toasts.show('Sem internet: o agendamento ficou guardado neste computador e entra na agenda quando a conexão voltar');
		closeInsp();
	}
	$effect(() => {
		const sync = () => load();
		addEventListener('mayas:synced', sync);
		return () => removeEventListener('mayas:synced', sync);
	});
	function selectItem(i: AgendaItem) {
		if (justDragged) return;
		selected = i.appointment_id;
		show('appt');
	}

	// ---- clique em horário vazio ----
	function slotAt(e: MouseEvent, el: HTMLElement) {
		const r = el.getBoundingClientRect();
		const px = r.height / ((D1 - D0) / 15);
		return Math.min(D1 - 15, D0 + Math.floor((e.clientY - r.top) / px) * 15);
	}
	function clickCol(e: MouseEvent, proId: string, day: string) {
		if (justDragged || !session.can('agenda', 'create')) return;
		if ((e.target as HTMLElement).closest('.ev,.blk')) return;
		newDraft(proId, day, slotAt(e, e.currentTarget as HTMLElement));
	}

	// ---- arrastar para remarcar (AG-04) ----
	type Drag = {
		el: HTMLElement; item: AgendaItem; x: number; y: number; on: boolean; px: number;
		cols: { el: HTMLElement; r: DOMRect }[]; col0: DOMRect; tgt?: HTMLElement; start?: number;
	};
	let drag: Drag | null = null;
	let justDragged = false;
	function down(e: PointerEvent, item: AgendaItem) {
		if (e.button !== 0 || isClosed(item.status) || !session.can('agenda', 'edit')) return;
		const el = e.currentTarget as HTMLElement;
		const colEls = [...document.querySelectorAll<HTMLElement>('.ag-body .col')];
		const col0 = el.parentElement!.getBoundingClientRect();
		drag = { el, item, x: e.clientX, y: e.clientY, on: false, px: col0.height / ((D1 - D0) / 15), cols: colEls.map((c) => ({ el: c, r: c.getBoundingClientRect() })), col0 };
		el.setPointerCapture(e.pointerId);
	}
	function move(e: PointerEvent) {
		if (!drag) return;
		const dx = e.clientX - drag.x;
		const dy = e.clientY - drag.y;
		if (!drag.on && Math.hypot(dx, dy) < 5) return;
		drag.on = true;
		drag.el.classList.add('drag');
		const tgt = drag.cols.find((c) => e.clientX >= c.r.left && e.clientX < c.r.right) ?? drag.cols.find((c) => c.el === drag!.el.parentElement)!;
		let s = drag.item.start_min + Math.round(dy / drag.px) * 15;
		s = Math.max(D0, Math.min(D1 - drag.item.duration_min, s));
		drag.tgt = tgt.el;
		drag.start = s;
		drag.el.style.transform = `translate(${tgt.r.left - drag.col0.left}px,${((s - drag.item.start_min) / 15) * drag.px}px)`;
		const t = drag.el.querySelector('.t');
		const who = pro(tgt.el.dataset.pro ?? drag.item.professional_id)?.display_name.split(' ')[0] ?? '';
		if (t) t.textContent = `${hm(s)} – ${hm(s + drag.item.duration_min)} · ${who}`;
	}
	async function up() {
		if (!drag) return;
		const d = drag;
		drag = null;
		if (!d.on) return;
		justDragged = true;
		setTimeout(() => (justDragged = false), 60);
		const it = d.item;
		const to = { professional_id: d.tgt?.dataset.pro || it.professional_id, date: d.tgt?.dataset.day || it.day, start_min: d.start ?? it.start_min };
		d.el.classList.remove('drag');
		d.el.style.transform = '';
		if (to.professional_id === it.professional_id && to.date === it.day && to.start_min === it.start_min) return;
		await moveItem(it, to, false);
	}
	async function moveItem(it: AgendaItem, to: { professional_id: string; date: string; start_min: number }, fit: boolean): Promise<boolean> {
		const back = { professional_id: it.professional_id, date: it.day, start_min: it.start_min };
		// Mostra na hora; a API confirma.
		Object.assign(it, { professional_id: to.professional_id, day: to.date, start_min: to.start_min });
		try {
			await post(`/agenda/items/${it.id}/move`, { ...to, fit_in: fit });
			const name = it.client_name?.split(' ')[0] ?? it.service_name;
			toasts.show(`${name} remarcada para ${pro(to.professional_id)?.display_name ?? ''} às ${hm(to.start_min)}${fit ? ' (encaixe)' : ''}`, async () => {
				try {
					await post(`/agenda/items/${it.id}/move`, { ...back, fit_in: false });
				} catch {
					await post(`/agenda/items/${it.id}/move`, { ...back, fit_in: true }).catch((e) => toasts.error(e));
				}
				load();
			});
			load();
			return true;
		} catch (e) {
			Object.assign(it, { professional_id: back.professional_id, day: back.date, start_min: back.start_min });
			if (e instanceof ApiError && e.code === 'clash' && session.can('agenda', 'special')) {
				if (await dialog.confirm('Horário ocupado', e.message, 'Encaixar mesmo assim', false)) return moveItem(it, to, true);
			} else toasts.error(e);
			load();
			return false;
		}
	}

	// ---- grade ----
	function top(start: number, dur: number) {
		return `top:calc(var(--slot)*${(start - D0) / 15});height:calc(var(--slot)*${dur / 15} - 2px)`;
	}
	function evStyle(i: AgendaItem, lane: { lane: number; of: number } | undefined) {
		let s = top(i.start_min, i.duration_min);
		if (lane && lane.of > 1) s += `;left:calc(4px + (100% - 10px)*${lane.lane / lane.of});right:auto;width:calc((100% - 10px)/${lane.of} - 2px)`;
		const c = settings?.status_colors?.[i.status];
		if (c) s += `;--bar:${c}`;
		return s;
	}
	function offHours(p: AgendaPro | undefined, day: string): { start: number; end: number }[] {
		const shifts = p?.days.find((d) => d.day === day)?.shifts ?? [];
		const out: { start: number; end: number }[] = [];
		let cur = D0;
		for (const s of [...shifts].sort((a, b) => a.start - b.start)) {
			if (s.start > cur) out.push({ start: cur, end: Math.min(s.start, D1) });
			cur = Math.max(cur, s.end);
		}
		if (cur < D1) out.push({ start: cur, end: D1 });
		return out.filter((o) => o.end > o.start && o.start < D1);
	}
	function blocksFor(proId: string | null, day: string): AgendaBlock[] {
		return (data?.blocks ?? []).filter((b) => b.day === day && (b.professional_id === null || b.professional_id === proId));
	}
	const hours = $derived(Array.from({ length: Math.ceil((D1 - D0) / 60) }, (_, k) => Math.ceil(D0 / 60) * 60 + k * 60).filter((m) => m < D1));
	const weekDays = $derived(range && view === 'week' ? Array.from({ length: 7 }, (_, k) => addDays(range.from, k)) : []);
	const monthDays = $derived(range && view === 'month' ? Array.from({ length: 42 }, (_, k) => addDays(range.from, k)) : []);
	const occ = (p: AgendaPro, day: string) => Math.round((p.days.find((d) => d.day === day)?.occupancy_bp ?? 0) / 100);
	const label = (i: AgendaItem) => `${i.client_name ?? 'Sem cliente'}, ${i.service_name}, ${hm(i.start_min)} às ${hm(i.start_min + i.duration_min)}, ${STATUS[i.status].label}${riskOf.get(i.appointment_id)?.band === 'high' ? ', risco de falta alto' : ''}`;
	const isToday = $derived(!!data && date === data.today);

	let scrolled = false;
	$effect(() => {
		if (scrolled || !data || view !== 'day') return;
		scrolled = true;
		requestAnimationFrame(() => {
			const nw = document.querySelector('.now');
			nw?.scrollIntoView({ block: 'center' });
		});
	});

	// Link de notificação (/agenda?id=...): abre o agendamento no dia dele.
	const linked = sp.get('id');
	if (linked) {
		get<{ items: { day: string }[] }>(`/agenda/appointments/${linked}`)
			.then((d) => {
				if (d.items[0]) date = d.items[0].day;
				view = 'day';
				selected = linked;
				show('appt');
			})
			.catch(() => {});
	}
</script>

<svelte:window onpointermove={move} onpointerup={up} />

<Page title="Agenda" {subtitle}>
	{#snippet actions()}
		<span class="sp"></span>
		<div class="seg" role="group" aria-label="Visão">
			{#each [['day', 'Dia'], ['week', 'Semana'], ['month', 'Mês']] as [v, t] (v)}
				<button aria-pressed={view === v} onclick={() => (view = v as View)}>{t}</button>
			{/each}
		</div>
		<div class="seg" role="group" aria-label="Data">
			<button aria-label="Anterior" onclick={() => shift(-1)}><Icon name="l" /></button>
			<button aria-pressed={isToday} onclick={() => data && (date = data.today)}>Hoje</button>
			<button aria-label="Próximo" onclick={() => shift(1)}><Icon name="r" /></button>
		</div>
		<input type="date" class="inp ag-date" aria-label="Ir para a data" bind:value={date} />
		{#if session.can('agenda', 'create')}
			<button class="btn pri" onclick={() => newDraft()}><Icon name="plus" />Novo agendamento</button>
		{/if}
	{/snippet}
	{#snippet hero()}
		<div class="row-flex">
			{#if groups.length}
				<select class="inp" style="width:auto" aria-label="Equipe" bind:value={group}>
					<option value="">Todas as equipes</option>
					{#each groups as g (g)}<option value={g}>{g}</option>{/each}
				</select>
			{/if}
			{#if pros.length > 1}
				<div class="seg" role="group" aria-label="Profissional">
					<button aria-pressed={proF === 'all'} onclick={() => (proF = 'all')}>Todos</button>
					{#each pros as p (p.id)}
						<button aria-pressed={proF === p.id} onclick={() => (proF = p.id)}>{p.display_name.split(' ')[0]}</button>
					{/each}
				</div>
			{/if}
			{#if resources.length && view === 'day'}
				<button class="btn ghost" aria-pressed={byRes} onclick={() => (byRes = !byRes)}><Icon name="box" />{byRes ? 'Ver profissionais' : 'Salas e equipamentos'}</button>
			{/if}
			<button class="btn ghost" onclick={() => show('wait')}><Icon name="list" />Lista de espera</button>
			<button class="btn ghost" onclick={() => show('reception')}><Icon name="tv" />Tela da recepção</button>
			{#if session.can('agenda', 'create')}
				<button class="btn ghost" onclick={() => { selectedBlock = null; blockPreset = { professional_id: proF !== 'all' ? proF : null, date, start_min: D0 }; show('block'); }}><Icon name="ban" />Bloquear</button>
			{/if}
			{#if session.can('settings', 'edit')}
				<button class="btn icon ghost" aria-label="Configurar agenda" onclick={() => show('settings')}><Icon name="gear" /></button>
			{/if}
		</div>
	{/snippet}

	{#if failed && !data}
		<Empty text="Não foi possível carregar a agenda. Verifique a conexão.">
			<button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button>
		</Empty>
	{:else if !data}
		<div class="skeleton" style="height:480px"></div>
	{:else if !data.professionals.length}
		<Empty text="Nenhuma profissional atende pela agenda ainda. Cadastre a equipe e marque “Atende na agenda”.">
			<a class="btn" href="/equipe">Abrir Equipe</a>
		</Empty>
	{:else}
		{#if view !== 'month'}
			<div class="stats" role="group" aria-label="Filtrar por status">
				{#each ['unconfirmed', 'confirmed', 'waiting', 'in_service', 'billed'] as ApptStatus[] as k (k)}
					<button class="chip" aria-pressed={stF === k} onclick={() => (stF = stF === k ? null : k)}>
						<i style="background:{statusColor(k, settings?.status_colors)}"></i>{STATUS[k].label} <b>{counts[k] ?? 0}</b>
					</button>
				{/each}
				<button class="chip" aria-pressed={showOff} onclick={() => (showOff = !showOff)}>
					<i style="background:var(--st-canc)"></i>Cancelados e faltas <b>{(counts.cancelled ?? 0) + (counts.no_show ?? 0)}</b>
				</button>
			</div>
		{/if}

		{#if view === 'day' && byRes && resources.length}
			<div class="ag-scroll">
				<div class="ag" style="--cols:{resources.length}">
					<div class="ag-row ag-head">
						<div></div>
						{#each resources as r (r.id)}
							{@const used = resBookings.filter((b) => b.resource_id === r.id).reduce((n, b) => n + b.duration_min, 0)}
							<div class="pro-h">
								<span class="av" aria-hidden="true" style="background:var(--fill);color:var(--text2)"><Icon name="box" /></span>
								<div style="flex:1">
									<b>{r.name}</b>
									<span class="sec">{KIND[r.kind] ?? r.kind}{r.quantity > 1 ? ` · ${r.quantity} unidades` : ''} · {Math.round(used / 60 * 10) / 10} h em uso</span>
								</div>
							</div>
						{/each}
					</div>
					<div class="ag-row ag-body">
						<div class="times" style="height:calc(var(--slot)*{(D1 - D0) / 15})">
							{#each hours as h (h)}<span style="top:calc(var(--slot)*{(h - D0) / 15})">{hm(h)}</span>{/each}
						</div>
						{#each resources as r (r.id)}
							{@const list = resBookings.filter((b) => b.resource_id === r.id)}
							{@const ln = lanes(list)}
							<div class="col" style="height:calc(var(--slot)*{(D1 - D0) / 15})">
								{#each list as b (b.item_id)}
									{@const lane = ln.get(b)}
									<button
										class="ev {STATUS[b.status].cls} {b.duration_min <= 30 ? 'short' : 'mid'}"
										class:sel={selected === b.appointment_id}
										style="{top(b.start_min, b.duration_min)}{lane && lane.of > 1 ? `;left:calc(4px + (100% - 10px)*${lane.lane / lane.of});right:auto;width:calc((100% - 10px)/${lane.of} - 2px)` : ''}"
										aria-label="{b.client_name ?? 'Sem cliente'}, {b.service_name} com {b.professional_name}, {hm(b.start_min)} às {hm(b.start_min + b.duration_min)}"
										onclick={() => { selected = b.appointment_id; show('appt'); }}
									>
										<span class="t">{hm(b.start_min)} – {hm(b.start_min + b.duration_min)}</span>
										<span class="n">{#if riskOf.get(b.appointment_id)?.band === 'high'}<span class="rk" title="Risco de falta alto ({Math.round((riskOf.get(b.appointment_id)?.bp ?? 0) / 100)}%)"><Icon name="alert" /></span>{/if}{b.client_name ?? 'Sem cliente'}</span>
										<span class="s">{b.service_name} · {b.professional_name}</span>
									</button>
								{/each}
							</div>
						{/each}
						{#if isToday && data.now_min >= D0 && data.now_min <= D1}
							<div class="now" style="top:calc(var(--slot)*{(data.now_min - D0) / 15})"><span>{hm(data.now_min)}</span></div>
						{/if}
					</div>
				</div>
			</div>
			<p class="sec" style="margin-top:12px">
				Cada coluna é uma sala, maca ou equipamento. O sistema não deixa marcar dois atendimentos no mesmo recurso ao mesmo tempo, a não ser
				como encaixe. Para remarcar, volte para a visão por profissional. Os recursos de cada serviço ficam no Catálogo.
			</p>
		{:else if view === 'day'}
			<div class="ag-scroll">
				<div class="ag" style="--cols:{cols.length}">
					<div class="ag-row ag-head">
						<div></div>
						{#each cols as p (p.id)}
							<div class="pro-h">
								<span class="av" aria-hidden="true" style="background:{p.color};color:#fff">{initials(p.display_name)}</span>
								<div style="flex:1">
									<b>{p.display_name}</b>
									<span class="sec">{occ(p, date)}% ocupada</span>
									<div class="occ"><span style="width:{Math.min(100, occ(p, date))}%"></span></div>
								</div>
							</div>
						{/each}
					</div>
					<div class="ag-row ag-body">
						<div class="times" style="height:calc(var(--slot)*{(D1 - D0) / 15})">
							{#each hours as h (h)}<span style="top:calc(var(--slot)*{(h - D0) / 15})">{hm(h)}</span>{/each}
						</div>
						{#each cols as p (p.id)}
							{@const list = dayItems.filter((i) => i.professional_id === p.id && visible(i))}
							{@const ln = lanes(list)}
							<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
							<div class="col" data-pro={p.id} data-day={date} style="height:calc(var(--slot)*{(D1 - D0) / 15})" onclick={(e) => clickCol(e, p.id, date)}>
								{#each offHours(p, date) as o (o.start)}<div class="offh" style={top(o.start, o.end - o.start)}></div>{/each}
								{#each blocksFor(p.id, date) as b (b.id)}
									<button class="blk" style={top(Math.max(b.start_min, D0), Math.min(b.end_min, D1) - Math.max(b.start_min, D0))} onclick={() => { blockPreset = { professional_id: b.professional_id, date: b.day, start_min: b.start_min }; selectedBlock = b; show('block'); }}>
										<b>Bloqueio</b>{b.reason}
									</button>
								{/each}
								{#each list as i (i.id)}
									<button
										class="ev {STATUS[i.status].cls} {i.duration_min <= 30 ? 'short' : i.duration_min < 60 ? 'mid' : ''}"
										class:sel={selected === i.appointment_id}
										style={evStyle(i, ln.get(i))}
										aria-label={label(i)}
										onpointerdown={(e) => down(e, i)}
										onclick={() => selectItem(i)}
									>
										<span class="t">{hm(i.start_min)} – {hm(i.start_min + i.duration_min)}{i.fit_in ? ' · encaixe' : ''}</span>
										<span class="n">{#if riskOf.get(i.appointment_id)?.band === 'high'}<span class="rk" title="Risco de falta alto ({Math.round((riskOf.get(i.appointment_id)?.bp ?? 0) / 100)}%)"><Icon name="alert" /></span>{/if}{i.client_name ?? 'Sem cliente'}</span>
										<span class="s">{i.service_name}</span>
										{#if i.duration_min >= 60 && (ln.get(i)?.of ?? 1) < 3}
											<span class="tag"><i style="background:{statusColor(i.status, settings?.status_colors)}"></i>{STATUS[i.status].label}</span>
										{/if}
										{#if i.processing_min > 0}
											<span class="pause" style="top:calc(var(--slot)*{i.processing_offset_min / 15});height:calc(var(--slot)*{i.processing_min / 15})" title="Pausa: a profissional fica livre"></span>
										{/if}
									</button>
								{/each}
							</div>
						{/each}
						{#if isToday && data.now_min >= D0 && data.now_min <= D1}
							<div class="now" style="top:calc(var(--slot)*{(data.now_min - D0) / 15})"><span>{hm(data.now_min)}</span></div>
						{/if}
					</div>
				</div>
			</div>
			<p class="sec" style="margin-top:12px">
				Arraste um atendimento para remarcar entre horários e profissionais. Clique num horário vazio para agendar. A faixa listrada dentro do
				atendimento é a pausa de química, quando a profissional pode atender outra pessoa.
			</p>
		{:else if view === 'week'}
			<div class="ag-scroll">
				<div class="ag" style="--cols:7">
					<div class="ag-row ag-head">
						<div></div>
						{#each weekDays as d (d)}
							{@const n = (data.items ?? []).filter((i) => i.day === d && !isOff(i.status)).length}
							<button class="pro-h day-h" class:today={d === data.today} onclick={() => { date = d; view = 'day'; }}>
								<div><b>{shortDay(d)}</b><span class="sec">{n} {n === 1 ? 'serviço' : 'serviços'}</span></div>
							</button>
						{/each}
					</div>
					<div class="ag-row ag-body">
						<div class="times" style="height:calc(var(--slot)*{(D1 - D0) / 15})">
							{#each hours as h (h)}<span style="top:calc(var(--slot)*{(h - D0) / 15})">{hm(h)}</span>{/each}
						</div>
						{#each weekDays as d (d)}
							{@const list = (data.items ?? []).filter((i) => i.day === d && visible(i) && (proF === 'all' ? cols.some((c) => c.id === i.professional_id) : i.professional_id === proF))}
							{@const ln = lanes(list)}
							{@const target = proF !== 'all' ? proF : (cols[0]?.id ?? '')}
							<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
							<div class="col" data-pro={proF !== 'all' ? proF : ''} data-day={d} style="height:calc(var(--slot)*{(D1 - D0) / 15})" onclick={(e) => clickCol(e, target, d)}>
								{#if proF !== 'all'}
									{#each offHours(pro(proF), d) as o (o.start)}<div class="offh" style={top(o.start, o.end - o.start)}></div>{/each}
								{/if}
								{#each blocksFor(proF !== 'all' ? proF : null, d) as b (b.id)}
									<div class="blk" style={top(Math.max(b.start_min, D0), Math.min(b.end_min, D1) - Math.max(b.start_min, D0))}><b>Bloqueio</b>{b.reason}</div>
								{/each}
								{#each list as i (i.id)}
									<button
										class="ev {STATUS[i.status].cls} {i.duration_min <= 30 ? 'short' : 'mid'}"
										class:sel={selected === i.appointment_id}
										style={evStyle(i, ln.get(i))}
										aria-label={label(i)}
										onpointerdown={(e) => down(e, i)}
										onclick={() => selectItem(i)}
									>
										<span class="t">{hm(i.start_min)}{proF === 'all' ? ` · ${pro(i.professional_id)?.display_name.split(' ')[0] ?? ''}` : ''}</span>
										<span class="n">{#if riskOf.get(i.appointment_id)?.band === 'high'}<span class="rk" title="Risco de falta alto ({Math.round((riskOf.get(i.appointment_id)?.bp ?? 0) / 100)}%)"><Icon name="alert" /></span>{/if}{i.client_name ?? 'Sem cliente'}</span>
										<span class="s">{i.service_name}</span>
									</button>
								{/each}
							</div>
						{/each}
					</div>
				</div>
			</div>
			<p class="sec" style="margin-top:12px">Na semana, arraste para mudar o dia ou o horário. Escolha uma profissional acima para ver o expediente dela.</p>
		{:else}
			<div class="month card" role="grid" aria-label={monthName(date)}>
				{#each ['seg', 'ter', 'qua', 'qui', 'sex', 'sáb', 'dom'] as w (w)}<div class="mh cap" role="columnheader">{w}</div>{/each}
				{#each monthDays as d (d)}
					{@const list = data.items.filter((i) => i.day === d && !isOff(i.status))}
					{@const blk = data.blocks.some((b) => b.day === d && b.professional_id === null && b.start_min === 0 && b.end_min >= 1440)}
					<button
						class="md"
						class:other={d.slice(0, 7) !== date.slice(0, 7)}
						class:today={d === data.today}
						class:closed={blk}
						role="gridcell"
						onclick={() => { date = d; view = 'day'; }}
						aria-label="{longDay(d)}: {list.length} serviços"
					>
						<span class="dn">{parseDay(d).getUTCDate()}</span>
						{#if blk}<span class="sec">Fechado</span>{/if}
						{#if list.length}
							<span class="mc"><b>{new Set(list.map((i) => i.appointment_id)).size}</b> atend.</span>
							<span class="sec money">{brl(list.reduce((s, i) => s + i.price_cents, 0))}</span>
						{/if}
					</button>
				{/each}
			</div>
			<p class="sec" style="margin-top:12px">Clique num dia para abrir a agenda dele.</p>
		{/if}
	{/if}
</Page>

<Inspector
	bind:open
	title={mode === 'form' ? (draft?.id ? 'Editar agendamento' : 'Novo agendamento') : mode === 'block' ? 'Bloquear horário' : mode === 'wait' ? 'Lista de espera' : mode === 'settings' ? 'Configurar agenda' : mode === 'reception' ? 'Tela da recepção e check-in' : 'Agendamento'}
	subtitle={mode === 'form' && draft ? longDay(draft.items[0]?.date ?? date) : ''}
	onclose={closeInsp}
>
	{#if mode === 'appt' && selected}
		<ApptPanel id={selected} pros={data?.professionals ?? []} statusColors={settings?.status_colors} onchanged={load} onedit={editDraft} onclosed={closeInsp} />
	{:else if mode === 'form' && draft}
		<ApptForm bind:draft {services} pros={data?.professionals ?? []} onsaved={saved} onqueued={savedOffline} />
	{:else if mode === 'block'}
		<BlockForm preset={blockPreset} block={selectedBlock} pros={data?.professionals ?? []} onsaved={() => { selectedBlock = null; closeInsp(); load(); }} />
	{:else if mode === 'wait'}
		<WaitPanel {services} pros={data?.professionals ?? []} today={data?.today ?? date} />
	{:else if mode === 'settings' && settings}
		<SettingsForm value={settings} onsaved={() => { closeInsp(); load(); }} />
		<hr class="sep" />
		<NoShowForm />
	{:else if mode === 'reception'}
		<ReceptionPanel />
	{/if}
	{#snippet footer()}
		{#if mode === 'form'}
			<button class="btn" onclick={closeInsp}>Descartar</button>
			<button class="btn pri" type="submit" form="appt-form">{draft?.id ? 'Salvar' : 'Agendar'}</button>
		{/if}
	{/snippet}
</Inspector>
