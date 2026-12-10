<script lang="ts">
	// Envio agendado de relatórios por e-mail (RL-07): semanal ou mensal, com
	// período relativo e até 10 destinatários. Precisa de "Exportar relatórios".
	import { ApiError, get, post, put } from '#lib/api/client.ts';
	import type { ReportSchedule, ScheduleList } from '#lib/api/types.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Seg from '#lib/ui/Seg.svelte';

	let { open = $bindable(false), report }: { open?: boolean; report: string } = $props();
	let data = $state<ScheduleList | null>(null);
	let failed = $state(false);
	async function load() {
		try {
			data = await get<ScheduleList>('/reports/schedules');
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		if (open) load();
		else cur = null;
	});

	const WEEK = ['domingo', 'segunda', 'terça', 'quarta', 'quinta', 'sexta', 'sábado'];
	const when = (s: { frequency: string; day: number; hour: number }) =>
		s.frequency === 'weekly' ? `Toda ${WEEK[s.day]}${s.day === 0 || s.day === 6 ? '' : '-feira'}, às ${s.hour}h` : `Todo dia ${s.day}, às ${s.hour}h`;
	const name = (k: string, list: [string, string][] | undefined) => list?.find(([a]) => a === k)?.[1] ?? k;

	type Draft = { id: string | null; report: string; name: string; period: string; frequency: 'weekly' | 'monthly'; day: number; hour: number; emails: string; active: boolean; version: number | null };
	let cur = $state<Draft | null>(null);
	let errs = $state<Record<string, string>>({});
	let busy = $state(false);
	function edit(s: ReportSchedule | null) {
		errs = {};
		cur = s
			? { id: s.id, report: s.report, name: s.name, period: s.period, frequency: s.frequency, day: s.day, hour: s.hour, emails: s.recipients.join('\n'), active: s.active, version: s.version }
			: { id: null, report, name: '', period: report === 'financeiro' || report === 'vendas' ? 'last_week' : 'last_month', frequency: 'weekly', day: 1, hour: 8, emails: session.me?.user.email ?? '', active: true, version: null };
	}
	// Ao trocar a frequência, o dia volta a um valor válido.
	function setFreq(f: 'weekly' | 'monthly') {
		if (!cur || cur.frequency === f) return;
		cur.frequency = f;
		cur.day = 1;
		cur.period = f === 'weekly' ? 'last_week' : 'last_month';
	}
	async function save(active = cur?.active ?? true) {
		if (!cur) return;
		busy = true;
		errs = {};
		const body = {
			report: cur.report, name: cur.name || name(cur.report, data?.reports), period: cur.period, frequency: cur.frequency,
			day: cur.day, hour: cur.hour, recipients: cur.emails.split(/[\s,;]+/).filter(Boolean), active, version: cur.version
		};
		try {
			if (cur.id) await put(`/reports/schedules/${cur.id}`, body);
			else await post('/reports/schedules', body);
			toasts.show(!cur.id ? 'Envio agendado' : active ? 'Envio salvo' : 'Envio pausado');
			cur = null;
			load();
		} catch (x) {
			if (x instanceof ApiError && x.field) errs = { [x.field]: x.message };
			else toasts.error(x);
		} finally {
			busy = false;
		}
	}
	async function sendNow(s: ReportSchedule) {
		try {
			await post(`/reports/schedules/${s.id}/send`);
			toasts.show(`Enviado para ${s.recipients.length} ${s.recipients.length === 1 ? 'e-mail' : 'e-mails'}`);
		} catch (x) {
			toasts.error(x);
		}
	}
</script>

<Inspector bind:open title={cur ? (cur.id ? 'Editar envio' : 'Novo envio por e-mail') : 'Envio por e-mail'} subtitle={cur ? '' : 'Resumo do relatório no e-mail, com link para abrir completo'} onclose={() => (cur = null)}>
	{#if cur}
		<Field label="Relatório" id="sc-r">
			<select id="sc-r" class="inp" bind:value={cur.report}>{#each data?.reports ?? [] as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
		</Field>
		<Field label="Nome do envio" id="sc-n" error={errs.name} help="Aparece no assunto do e-mail. Ex.: Fechamento da semana">
			<input id="sc-n" class="inp" bind:value={cur.name} maxlength="60" placeholder={name(cur.report, data?.reports)} />
		</Field>
		<Field label="Frequência" id="sc-f">
			<Seg label="Frequência" bind:value={() => cur!.frequency, (v) => setFreq(v)} options={[['weekly', 'Semanal'], ['monthly', 'Mensal']]} />
		</Field>
		<div class="sc-row">
			{#if cur.frequency === 'weekly'}
				<Field label="Dia da semana" id="sc-d" error={errs.day}>
					<select id="sc-d" class="inp" bind:value={cur.day}>{#each WEEK as w, i (i)}<option value={i}>{w.charAt(0).toUpperCase() + w.slice(1)}</option>{/each}</select>
				</Field>
			{:else}
				<Field label="Dia do mês" id="sc-d" error={errs.day} help="Até o dia 28, para valer em todo mês.">
					<select id="sc-d" class="inp" bind:value={cur.day}>{#each Array.from({ length: 28 }, (_, i) => i + 1) as d (d)}<option value={d}>{d}</option>{/each}</select>
				</Field>
			{/if}
			<Field label="Hora" id="sc-h" error={errs.hour}>
				<select id="sc-h" class="inp" bind:value={cur.hour}>{#each Array.from({ length: 24 }, (_, i) => i) as h (h)}<option value={h}>{String(h).padStart(2, '0')}:00</option>{/each}</select>
			</Field>
		</div>
		<Field label="Período do relatório" id="sc-p" error={errs.period} help="Contado até o dia anterior ao envio.">
			<select id="sc-p" class="inp" bind:value={cur.period}>{#each data?.periods ?? [] as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
		</Field>
		<Field label="Enviar para" id="sc-e" error={errs.recipients} help="Um e-mail por linha, até 10. Ex.: o contador ou a sócia.">
			<textarea id="sc-e" class="inp" rows="3" bind:value={cur.emails} autocapitalize="off" spellcheck="false"></textarea>
		</Field>
		<p class="sec sc-note">{when(cur)}, no fuso do salão. O e-mail traz os números principais e um link para abrir o relatório completo, que exige entrar no sistema.</p>
	{:else if failed}
		<Empty text="Não foi possível carregar os envios."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !data}
		<div class="skeleton" style="height:200px"></div>
	{:else if data.items.length === 0}
		<Empty text="Nenhum envio agendado. Receba o resumo da semana ou do mês por e-mail, sem precisar abrir o sistema."><button class="btn pri" onclick={() => edit(null)}><Icon name="plus" />Agendar envio</button></Empty>
	{:else}
		<div class="list card sc-list">
			{#each data.items as s (s.id)}
				<div class="li sc-li" class:off={!s.active}>
					<button class="sc-main" onclick={() => edit(s)}>
						<b>{s.name}</b>{#if !s.active} <span class="tag">Pausado</span>{/if}
						<span class="sec">{name(s.report, data.reports)} · {name(s.period, data.periods)}</span>
						<span class="sec">{when(s)}{#if s.active}{' · próximo '}{dateTimeBR(s.next_run_at)}{/if}</span>
						<span class="sec sc-to">{s.recipients.join(', ')}</span>
						{#if s.user_name !== session.me?.user.full_name}<span class="sec">Criado por {s.user_name}</span>{/if}
					</button>
					<button class="btn sm" title="Enviar agora para conferir" onclick={() => sendNow(s)}><Icon name="send" />Enviar agora</button>
				</div>
			{/each}
		</div>
	{/if}
	{#snippet footer()}
		{#if cur}
			{#if cur.id}<button class="btn" disabled={busy} onclick={() => save(!cur!.active)}>{cur.active ? 'Pausar' : 'Reativar'}</button>{/if}
			<span class="sp"></span>
			<button class="btn" onclick={() => (cur = null)}>Voltar</button>
			<button class="btn pri" disabled={busy} onclick={() => save()}>{cur.id ? 'Salvar' : 'Agendar'}</button>
		{:else if data?.items.length}
			<span class="sp"></span>
			<button class="btn pri" onclick={() => edit(null)}><Icon name="plus" />Novo envio</button>
		{/if}
	{/snippet}
</Inspector>

<style>
	.sc-row { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
	.sc-note { font-size: 13px; line-height: 1.45; margin: 0; }
	.sc-li { align-items: flex-start; gap: 10px; }
	.sc-li.off { opacity: 0.65; }
	.sc-main { flex: 1; min-width: 0; display: grid; gap: 2px; text-align: left; border: 0; background: none; font: inherit; color: inherit; cursor: pointer; padding: 0; }
	.sc-main .sec { font-size: 13px; }
	.sc-to { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
