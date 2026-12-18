<script lang="ts">
	// Inspetor do agendamento: atendimento, cliente e histórico (AG-09).
	import { del, get, post } from '#lib/api/client.ts';
	import { isQueued, postQueued } from '#lib/offline/queue.svelte.ts';
	import type { AgendaPro, AppointmentDetail, ApptStatus, ClientDetail, HistoryEntry } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateTimeBR, hm, initials, phoneBR } from '#lib/format.ts';
	import { goto } from '$app/navigation';
	import { ApiError } from '#lib/api/client.ts';
	import type { OrderDetail } from '#lib/api/types.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import RiskCard from './RiskCard.svelte';
	import { ORIGIN, SETTABLE, STATUS, ddmm, isClosed, isOff, statusColor } from './status.ts';

	let {
		id,
		pros,
		statusColors,
		onchanged,
		onedit,
		onclosed
	}: {
		id: string;
		pros: AgendaPro[];
		statusColors?: Record<string, string>;
		onchanged: () => void;
		onedit: (d: AppointmentDetail) => void;
		onclosed: () => void;
	} = $props();

	let d = $state<AppointmentDetail | null>(null);
	let client = $state<ClientDetail | null>(null);
	let tab = $state<'at' | 'cl' | 'hi'>('at');
	let failed = $state(false);
	let asking = $state<ApptStatus | null>(null);
	let reason = $state('');
	let series = $state(false);
	let busy = $state(false);

	async function load() {
		try {
			d = await get<AppointmentDetail>(`/agenda/appointments/${id}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void id;
		d = null;
		client = null;
		asking = null;
		load();
	});
	$effect(() => {
		const again = () => void load();
		window.addEventListener('mayas:synced', again);
		window.addEventListener('mayas:conflicts', again);
		return () => {
			window.removeEventListener('mayas:synced', again);
			window.removeEventListener('mayas:conflicts', again);
		};
	});
	$effect(() => {
		if (tab === 'cl' && d?.client_id && !client) {
			get<ClientDetail>(`/clients/${d.client_id}`).then((c) => (client = c)).catch(() => {});
		}
	});

	const pro = (pid: string) => pros.find((p) => p.id === pid)?.display_name ?? '';
	const first = $derived(d?.items[0]);

	async function setStatus(to: ApptStatus, why?: string) {
		if (!d) return;
		const from = d.status;
		busy = true;
		try {
			const r = await postQueued<AppointmentDetail>(`/agenda/appointments/${id}/status`, { status: to, reason: why ?? null, series }, `${STATUS[to].label} · ${d.items[0]?.client_name ?? 'Atendimento'}`);
			if (isQueued(r)) {
				// Sem internet: mostra já o novo estado; a fila confirma quando a conexão voltar.
				d = { ...d, status: to };
				asking = null;
				reason = '';
				onchanged();
				toasts.show(`Sem internet: "${STATUS[to].label}" ficou guardado e sobe quando a conexão voltar`);
				return;
			}
			d = r;
			asking = null;
			reason = '';
			onchanged();
			const name = first?.client_name?.split(' ')[0] ?? 'Atendimento';
			toasts.show(`${name}: ${STATUS[from].label} → ${STATUS[to].label}`, series ? undefined : async () => {
				try {
					d = await post<AppointmentDetail>(`/agenda/appointments/${id}/status`, { status: from });
					onchanged();
				} catch (e) {
					toasts.error(e);
				}
			});
		} catch (e) {
			toasts.error(e);
		} finally {
			busy = false;
		}
	}
	function pick(to: ApptStatus) {
		if (!d || d.status === to) return;
		if (to === 'cancelled' || to === 'no_show') {
			asking = to;
			return;
		}
		setStatus(to);
	}
	async function openOrder() {
		if (!d) return;
		busy = true;
		try {
			const o = await post<OrderDetail>(`/orders/from-appointment/${d.id}`, {});
			toasts.show(`Comanda nº ${o.number} aberta`);
			goto(`/comandas?id=${o.id}`);
		} catch (e) {
			toasts.error(e instanceof ApiError ? e.message : e);
		} finally {
			busy = false;
		}
	}

	async function remove() {
		if (!d) return;
		const rec = !!d.recurrence_id;
		const ok = await dialog.confirm(
			'Excluir agendamento?',
			rec ? 'Exclui este e as próximas repetições. Para manter as próximas, cancele só este.' : 'O horário fica livre. O registro continua na auditoria.',
			'Excluir'
		);
		if (!ok) return;
		try {
			await del(`/agenda/appointments/${id}${rec ? '?series=true' : ''}`);
			toasts.show('Agendamento excluído');
			onchanged();
			onclosed();
		} catch (e) {
			toasts.error(e);
		}
	}

	type Snap = { status?: string; items?: { service: string; professional_id: string; day: string; start_min: number }[]; reason?: string | null; via?: string };
	function describe(h: HistoryEntry): string {
		const b = (h.before ?? {}) as Snap;
		const a = (h.after ?? {}) as Snap;
		const when = (s?: Snap) => {
			const i = s?.items?.[0];
			return i ? `${pro(i.professional_id)} ${ddmm(i.day)} ${hm(i.start_min)}` : '';
		};
		switch (h.action) {
			case 'appointment.created':
				return a.items ? `Criou o agendamento (${when(a)})` : 'Criou o agendamento';
			case 'appointment.moved':
				return `Remarcou de ${when(b)} para ${when(a)}`;
			case 'appointment.updated':
				return `Alterou os serviços (${(a.items ?? []).map((i) => i.service).join(', ')})`;
			case 'appointment.status': {
				const f = STATUS[b.status as ApptStatus]?.label ?? b.status;
				const t = STATUS[a.status as ApptStatus]?.label ?? a.status;
				return `Status: ${f} → ${t}${a.reason ? ` (${a.reason})` : ''}${a.via === 'link' ? ' · pela cliente, no link do lembrete' : ''}`;
			}
			case 'appointment.reschedule_requested':
				return 'A cliente pediu para remarcar pelo link do lembrete';
			case 'appointment.deposit_requested':
				return `Pediu sinal de ${brl(Number((a as { amount_cents?: number }).amount_cents ?? 0))}${(a as { reason?: string }).reason === 'risk' ? ' (automático, risco de falta)' : ''}`;
			case 'appointment.deposit_expired':
				return 'O sinal venceu sem pagamento';
			case 'appointment.deposit_paid':
				return 'Sinal pago';
			case 'appointment.deleted':
				return 'Excluiu o agendamento';
			default:
				return h.action;
		}
	}
	const MSG: Record<string, string> = { queued: 'Na fila', sent: 'Enviada', delivered: 'Entregue', read: 'Lida', failed: 'Falhou', simulated: 'Simulada (sem provedor)' };
</script>

{#if failed}
	<div class="empty">Agendamento não encontrado ou sem acesso. <button class="btn" onclick={load}>Tentar de novo</button></div>
{:else if !d}
	<div class="skeleton" style="height:240px"></div>
{:else}
	<div class="stack">
		<div class="row-flex">
			<span class="tag"><i style="background:{statusColor(d.status, statusColors)}"></i>{STATUS[d.status].label}</span>
			{#if first}<span class="sec">{ddmm(first.day)} · {hm(first.start_min)} · {pro(first.professional_id)}</span>{/if}
			{#if d.recurrence_id}<span class="tag"><Icon name="repeat" />Repete</span>{/if}
		</div>
		{#if d.reschedule_requested_at && !isOff(d.status)}
			<div class="banner warn" role="status" style="border-radius:10px"><Icon name="cal" />A cliente pediu para remarcar pelo link do lembrete. Combine o novo horário e arraste o agendamento.</div>
		{/if}
		<Seg label="Seções" bind:value={tab} options={[['at', 'Atendimento'], ['cl', 'Cliente'], ['hi', 'Histórico']]} />

		{#if tab === 'at'}
			{#if session.can('agenda', 'edit') && d.status !== 'billed'}
				<div>
					<div class="lh">Status</div>
					<div class="stgrid">
						{#each SETTABLE as k (k)}
							<button class="stbtn" aria-pressed={d.status === k} disabled={busy} onclick={() => pick(k)}>
								<i style="background:{statusColor(k, statusColors)}"></i>{STATUS[k].label}
							</button>
						{/each}
					</div>
					{#if asking}
						<div class="card" style="padding:12px;margin-top:8px">
							<label class="lh" for="why">Motivo {asking === 'cancelled' ? 'do cancelamento' : 'da falta'} (opcional)</label>
							<textarea id="why" class="inp" rows="2" bind:value={reason} placeholder="Ex.: cliente avisou que viajou"></textarea>
							{#if d.recurrence_id}
								<label class="sw-row"><span>Aplicar também às próximas repetições</span><input type="checkbox" class="sw" bind:checked={series} /></label>
							{/if}
							<p class="sec" style="margin:6px 0">O horário fica livre e quem está na lista de espera recebe a oferta pelo WhatsApp.</p>
							<div class="row-flex">
								<button class="btn" onclick={() => (asking = null)}>Voltar</button>
								<button class="btn danger" disabled={busy} onclick={() => setStatus(asking!, reason)}>{asking === 'cancelled' ? 'Cancelar agendamento' : 'Marcar falta'}</button>
							</div>
						</div>
					{/if}
				</div>
			{/if}
			<div>
				<div class="lh">Serviços</div>
				<div class="list card">
					{#each d.items as i (i.id)}
						<div class="li">
							<div class="grow">
								{i.service_name}
								<small>{pro(i.professional_id)} · {ddmm(i.day)} {hm(i.start_min)}–{hm(i.start_min + i.duration_min)}{i.processing_min ? ` · pausa de ${i.processing_min} min` : ''}{i.fit_in ? ' · encaixe' : ''}</small>
							</div>
							<span class="v money">{brl(i.price_cents)}</span>
						</div>
					{/each}
					<div class="li"><div class="grow"><b>Total</b></div><b class="v money">{brl(d.total_cents)}</b></div>
				</div>
			</div>
			{#if d.client_id && !isClosed(d.status)}<RiskCard {id} onchanged={() => { onchanged(); load(); }} />{/if}
			<div class="list card">
				<div class="li"><div class="grow">Origem</div><span class="v">{ORIGIN[d.origin] ?? d.origin}</span></div>
				<div class="li"><div class="grow">Criado por</div><span class="v">{d.created_by_name ?? (d.origin === 'waitlist' || d.origin === 'online' ? 'Cliente' : '—')}</span></div>
				{#if d.cancel_reason && isOff(d.status)}<div class="li"><div class="grow">Motivo</div><span class="v">{d.cancel_reason}</span></div>{/if}
			</div>
			{#if d.notes}<div class="note">{d.notes}</div>{/if}
			<div class="row-flex">
				{#if d.order_id && session.can('sales')}
					<a class="btn pri" href="/comandas?id={d.order_id}"><Icon name="rec" />Ver comanda</a>
				{:else if !isOff(d.status) && session.can('sales', 'create')}
					<button class="btn pri" disabled={busy} onclick={openOrder}><Icon name="rec" />Abrir comanda</button>
				{/if}
				{#if session.can('agenda', 'edit') && !isClosed(d.status)}
					<button class="btn" onclick={() => onedit(d!)}><Icon name="edit" />Editar</button>
				{/if}
				{#if session.can('agenda', 'delete') && d.status !== 'billed'}
					<button class="btn danger" onclick={remove}><Icon name="trash" />Excluir</button>
				{/if}
			</div>
		{:else if tab === 'cl'}
			{#if !d.client_id}
				<div class="empty">Agendamento sem cliente. Edite para escolher alguém.</div>
			{:else if !client}
				<div class="skeleton" style="height:160px"></div>
			{:else}
				<div class="row-flex">
					<span class="av" style="width:48px;height:48px;font-size:17px" aria-hidden="true">{initials(client.full_name)}</span>
					<div>
						<div class="hl">{client.full_name}</div>
						<div class="sec">{phoneBR(client.phone)}{client.metrics.visits ? ` · ${client.metrics.visits} visitas` : ''}</div>
					</div>
				</div>
				<div class="kv">
					<div><span class="cap">Crédito</span><b class="money">{brl(client.balances.credit_cents)}</b></div>
					<div><span class="cap">Cashback</span><b class="money">{brl(client.balances.cashback_cents)}</b></div>
					<div><span class="cap">Débitos</span><b class="money">{brl(client.balances.debt_cents)}</b></div>
					<div><span class="cap">Dias sem vir</span><b>{client.metrics.days_since_last_visit ?? '—'}</b></div>
				</div>
				{#each client.pinned_notes as n (n.id)}<div class="note">{n.body}</div>{/each}
				{#if client.last_sheet}
					<div>
						<div class="lh">Ficha técnica ({client.last_sheet.title})</div>
						<div class="note">{client.last_sheet.formula}</div>
					</div>
				{/if}
				<a class="btn" href="/clientes/{client.id}"><Icon name="user" />Abrir ficha completa</a>
			{/if}
		{:else}
			<div class="list card">
				{#each d.history as h, k (k)}
					<div class="li"><div class="grow">{describe(h)}<small>{h.actor_name ?? 'Cliente / sistema'} · {dateTimeBR(h.at)}</small></div></div>
				{:else}
					<div class="li"><div class="grow sec">Sem histórico.</div></div>
				{/each}
			</div>
			{#if d.messages.length}
				<div>
					<div class="lh">Mensagens</div>
					<div class="list card">
						{#each d.messages as m (m.id)}
							<div class="li"><div class="grow">{m.body}<small>{m.channel === 'whatsapp' ? 'WhatsApp' : m.channel} · {MSG[m.status] ?? m.status} · {dateTimeBR(m.created_at)}</small></div></div>
						{/each}
					</div>
				</div>
			{/if}
		{/if}
	</div>
{/if}
