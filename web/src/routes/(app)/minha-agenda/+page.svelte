<script lang="ts">
	// Minha agenda (App Profissional): o dia da profissional no celular, com as
	// ações do atendimento a um toque e os avisos no aparelho.
	import { page } from '$app/state';
	import { get, post } from '#lib/api/client.ts';
	import { goto } from '$app/navigation';
	import type { AgendaBlock, AgendaItem, AgendaView, ApptStatus, OrderDetail } from '#lib/api/types.ts';
	import { isQueued, postQueued } from '#lib/offline/queue.svelte.ts';
	import { pushDevices } from '#lib/mobile/push.svelte.ts';
	import { STATUS, isOff } from '#lib/agenda/status.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, hm, phoneBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';

	let day = $state<string | null>(null);
	let today = $state('');
	let nowMin = $state(0);
	let items = $state<AgendaItem[]>([]);
	let blocks = $state<AgendaBlock[]>([]);
	let loading = $state(true);
	let failed = $state(false);
	let busy = $state<string | null>(null);
	let showAlerts = $state(false);
	const focus = $derived(page.url.searchParams.get('id'));

	async function load() {
		failed = false;
		try {
			const q = day ? `?from=${day}&to=${day}` : '';
			const v = await get<AgendaView>(`/agenda${q}`);
			today = v.today;
			nowMin = v.now_min;
			day ??= v.today;
			items = v.items.filter((i) => i.day === day).sort((a, b) => a.start_min - b.start_min);
			blocks = v.blocks.filter((b) => b.day === day).sort((a, b) => a.start_min - b.start_min);
		} catch {
			failed = true;
		} finally {
			loading = false;
		}
	}
	$effect(() => { load(); pushDevices.load().catch(() => {}); });
	$effect(() => {
		const f = () => load();
		window.addEventListener('mayas:synced', f);
		return () => window.removeEventListener('mayas:synced', f);
	});

	function shift(n: number) {
		const d = new Date((day ?? today) + 'T12:00:00');
		d.setDate(d.getDate() + n);
		day = d.toISOString().slice(0, 10);
		loading = true;
		load();
	}
	function goToday() { day = today; loading = true; load(); }

	const dayLabel = $derived(
		day ? new Date(day + 'T12:00:00').toLocaleDateString('pt-BR', { weekday: 'long', day: 'numeric', month: 'long' }) : ''
	);
	const live = $derived(items.filter((i) => !isOff(i.status)));
	const next = $derived(day === today ? live.find((i) => i.start_min + i.duration_min > nowMin && i.status !== 'billed') : live[0]);
	const expected = $derived(live.reduce((s, i) => s + i.price_cents, 0));

	// Próximo passo do atendimento, a um toque.
	const STEP: Partial<Record<ApptStatus, { to: ApptStatus; label: string }>> = {
		unconfirmed: { to: 'confirmed', label: 'Confirmar' },
		confirmed: { to: 'waiting', label: 'Cliente chegou' },
		waiting: { to: 'in_service', label: 'Iniciar atendimento' }
	};

	async function advance(i: AgendaItem) {
		const s = STEP[i.status];
		if (!s) return;
		busy = i.id;
		try {
			const r = await postQueued(`/agenda/appointments/${i.appointment_id}/status`, { status: s.to, reason: null, series: false }, `${STATUS[s.to].label} · ${i.client_name ?? 'Atendimento'}`);
			if (isQueued(r)) {
				i.status = s.to;
				toasts.show(`Sem internet: "${STATUS[s.to].label}" ficou guardado e sobe quando a conexão voltar`);
			} else {
				await load();
			}
		} catch (e) {
			toasts.error(e);
		} finally {
			busy = null;
		}
	}

	// Abre a comanda do atendimento (cria se ainda não existe).
	async function openOrder(i: AgendaItem) {
		busy = i.id;
		try {
			const o = await post<OrderDetail>(`/orders/from-appointment/${i.appointment_id}`, {});
			await goto(`/comandas?id=${o.id}`);
		} catch (e) {
			toasts.error(e);
		} finally {
			busy = null;
		}
	}

	async function toggleAlerts() {
		try {
			if (pushDevices.mine) await pushDevices.disable(pushDevices.mine);
			else await pushDevices.enable();
		} catch (e) {
			toasts.error(e);
		}
	}
	const readable = (p: string | null) => phoneBR(p);
</script>

<Page title="Minha agenda" subtitle={session.me?.user.full_name ?? ''}>
	<div class="ma">
		<div class="nav">
			<button class="btn" aria-label="Dia anterior" onclick={() => shift(-1)}><Icon name="l" /></button>
			<div class="grow lbl"><b>{dayLabel}</b>{#if day === today}<small>Hoje</small>{/if}</div>
			<button class="btn" aria-label="Próximo dia" onclick={() => shift(1)}><Icon name="r" /></button>
			{#if day !== today}<button class="btn" onclick={goToday}>Hoje</button>{/if}
		</div>

		{#if loading}
			<p class="sec">Carregando…</p>
		{:else if failed}
			<div class="card err" role="alert">
				<p>Não consegui abrir a agenda agora.</p>
				<button class="btn" onclick={() => { loading = true; load(); }}>Tentar de novo</button>
			</div>
		{:else}
			<div class="sum card">
				<div><b>{live.length}</b><small>{live.length === 1 ? 'atendimento' : 'atendimentos'}</small></div>
				<div><b>{next ? hm(next.start_min) : '—'}</b><small>próximo</small></div>
				<div><b>{brl(expected)}</b><small>previsto</small></div>
			</div>

			{#if !items.length && !blocks.length}
				<div class="card empty-ma"><p>Nenhum atendimento neste dia.</p></div>
			{/if}

			<ul class="list">
				{#each items as i (i.id)}
					{@const step = STEP[i.status]}
					<li class="ap card" class:off={isOff(i.status)} class:focus={focus === i.appointment_id} class:next={next?.id === i.id}>
						<div class="time"><b>{hm(i.start_min)}</b><small>{hm(i.start_min + i.duration_min)}</small></div>
						<div class="body">
							<div class="who">{i.client_name ?? 'Sem cliente'}</div>
							<div class="svc">{i.service_name} · {brl(i.price_cents)}</div>
							<div class="row">
								<span class="tag"><i style="background:{STATUS[i.status].color}"></i>{STATUS[i.status].label}</span>
								{#if i.client_phone}<a class="tel" href="tel:{i.client_phone}"><Icon name="phone" /> {readable(i.client_phone)}</a>{/if}
							</div>
							{#if i.notes}<p class="note">{i.notes}</p>{/if}
							<div class="acts">
								{#if step}
									<button class="btn pri" disabled={busy === i.id} onclick={() => advance(i)}>{step.label}</button>
								{/if}
								{#if i.status === 'in_service' || i.status === 'billed'}
									<button class="btn pri" disabled={busy === i.id} onclick={() => openOrder(i)}>{i.status === 'billed' ? 'Ver comanda' : 'Abrir comanda'}</button>
								{/if}
								<a class="btn" href="/agenda?id={i.appointment_id}">Detalhes</a>
							</div>
						</div>
					</li>
				{/each}
				{#each blocks as b (b.id)}
					<li class="ap card blk">
						<div class="time"><b>{hm(b.start_min)}</b><small>{hm(b.end_min)}</small></div>
						<div class="body"><div class="who">Bloqueado</div><div class="svc">{b.reason || 'Horário indisponível'}</div></div>
					</li>
				{/each}
			</ul>
		{/if}

		<div class="card alerts">
			<div class="ah">
				<Icon name="bell" />
				<div class="grow"><b>Avisos no celular</b><small>Novo agendamento, cancelamento e cliente que chegou.</small></div>
				<button class="btn" aria-pressed={!!pushDevices.mine} onclick={toggleAlerts}>{pushDevices.mine ? 'Desativar' : 'Ativar neste aparelho'}</button>
			</div>
			{#if pushDevices.simulated}<p class="hint">Provedor de avisos em modo de teste: o aviso é registrado, mas não chega ao celular até o salão conectar o provedor real.</p>{/if}
			<button class="lnk" onclick={() => (showAlerts = !showAlerts)}>{showAlerts ? 'Esconder aparelhos' : `Aparelhos cadastrados (${pushDevices.list.length})`}</button>
			{#if showAlerts}
				{#if !pushDevices.list.length}<p class="hint">Nenhum aparelho cadastrado.</p>{/if}
				{#each pushDevices.list as d (d.id)}
					<div class="dev"><span class="grow">{d.label || d.platform}<small>{d.platform}</small></span><button class="btn" onclick={() => pushDevices.disable(d.id)}>Remover</button></div>
				{/each}
			{/if}
		</div>
	</div>
</Page>

<style>
	.ma { max-width: 560px; display: grid; gap: 12px; padding-bottom: 24px; }
	.nav { display: flex; align-items: center; gap: 8px; }
	.lbl { display: grid; line-height: 1.2; }
	.lbl b::first-letter { text-transform: uppercase; }
	.lbl small { color: var(--text2); }
	.sum { display: grid; grid-template-columns: repeat(3, 1fr); padding: 12px 8px; text-align: center; }
	.sum b { display: block; font-size: 20px; font-variant-numeric: tabular-nums; }
	.sum small, .time small, .svc, .hint, .ah small, .dev small { color: var(--text2); font-size: 12px; }
	.list { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; }
	.ap { display: grid; grid-template-columns: 56px 1fr; gap: 12px; padding: 14px; }
	.ap.next { box-shadow: inset 0 0 0 2px var(--accent); }
	.ap.focus { outline: 2px solid var(--accent); }
	.ap.off { opacity: 0.55; }
	.ap.blk { background: var(--fill); box-shadow: none; }
	.time { display: grid; align-content: start; font-variant-numeric: tabular-nums; }
	.time b { font-size: 17px; }
	.who { font-size: 17px; font-weight: 600; }
	.row { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; margin-top: 6px; }
	.tel { color: var(--accent); text-decoration: none; font-size: 13px; display: inline-flex; align-items: center; gap: 4px; min-height: 32px; }
	.note { margin: 6px 0 0; font-size: 13px; color: var(--text2); }
	.acts { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 10px; }
	.acts .btn { min-height: 44px; }
	.empty-ma, .err { padding: 24px; text-align: center; color: var(--text2); }
	.err { display: grid; gap: 10px; justify-items: center; }
	.alerts { padding: 14px; display: grid; gap: 8px; }
	.ah { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
	.ah .grow { flex: 1 1 180px; }
	.ah .btn { flex: 0 0 auto; white-space: nowrap; }
	.ah small { display: block; }
	.lnk { background: none; border: 0; color: var(--accent); text-align: left; padding: 6px 0; min-height: 32px; cursor: pointer; }
	.dev { display: flex; align-items: center; gap: 12px; }
	.dev small { margin-left: 6px; }
	.hint { margin: 0; }
</style>
