<script lang="ts">
	// Tela da recepção para TV ou tablet (AG-16) com o QR de check-in (AG-14).
	// Abre por link secreto, sem login, e atualiza sozinha a cada 30 s.
	import { page } from '$app/state';
	import { get } from '#lib/api/client.ts';
	import { hm } from '#lib/format.ts';

	type QState = 'next' | 'late' | 'waiting' | 'in_service' | 'done';
	type Item = { state: QState; client: string; professional: string; professional_color: string; service: string; start_min: number; duration_min: number; waiting_min: number | null };
	type View = { salon: string; checkin_url: string; checkin_qr_svg: string; today: string; now_min: number; items: Item[] };

	const token = page.params.token ?? '';
	let v = $state<View | null>(null);
	let broken = $state(false);
	let offline = $state(false);
	// Relógio no fuso do salão: parte do minuto que o servidor mandou e anda sozinho.
	let fetchedAt = $state(Date.now());
	let tick = $state(Date.now());
	const nowMin = $derived(v ? (v.now_min + Math.floor((tick - fetchedAt) / 60000)) % 1440 : 0);
	const dayLabel = $derived.by(() => {
		if (!v) return '';
		const [y, m, d] = v.today.split('-').map(Number);
		return new Date(Date.UTC(y!, m! - 1, d!)).toLocaleDateString('pt-BR', { weekday: 'long', day: 'numeric', month: 'long', timeZone: 'UTC' });
	});

	async function load() {
		try {
			v = await get<View>(`/public/reception/${encodeURIComponent(token)}`);
			fetchedAt = Date.now();
			offline = false;
		} catch (e) {
			if (!v) broken = true;
			else offline = true;
		}
	}
	$effect(() => {
		load();
		const a = setInterval(load, 30_000);
		const b = setInterval(() => (tick = Date.now()), 5000);
		return () => { clearInterval(a); clearInterval(b); };
	});

	const by = (s: QState) => (v?.items ?? []).filter((i) => i.state === s);
	const late = $derived(by('late'));
	const waiting = $derived(by('waiting'));
	const serving = $derived(by('in_service'));
	const next = $derived(by('next').slice(0, 8));
	const doneCount = $derived(by('done').length);
	const total = $derived((v?.items ?? []).length);
</script>

<svelte:head><title>Recepção{v ? ` · ${v.salon}` : ''}</title></svelte:head>

{#if broken}
	<main class="offer card"><h1 class="tlg" style="font-size:22px">Link da recepção inválido</h1><p class="sec">Gere um novo link na Agenda, em Tela da recepção.</p></main>
{:else if v}
	<div class="tv">
		<header>
			<div><span class="mk">M</span><b>{v.salon}</b></div>
			<div class="clock">{hm(nowMin)}<small>{dayLabel}</small></div>
		</header>
		{#if offline}<div class="banner err" role="status">Sem conexão. Mostrando a última atualização.</div>{/if}
		<div class="grid">
			<div class="cols">
				{#if late.length}
					<section class="qcol late" aria-label="Atrasados">
						<h2><i></i>Atrasados <span>{late.length}</span></h2>
						{#each late as i, k (k)}{@render card(i, `${nowMin - i.start_min} min de atraso`)}{/each}
					</section>
				{/if}
				<section class="qcol wait" aria-label="Aguardando">
					<h2><i></i>Aguardando <span>{waiting.length}</span></h2>
					{#each waiting as i, k (k)}{@render card(i, i.waiting_min !== null ? (i.waiting_min ? `esperando há ${i.waiting_min} min` : 'acabou de chegar') : 'aguardando')}{/each}
					{#if !waiting.length}<p class="empty">Ninguém esperando.</p>{/if}
				</section>
				<section class="qcol serve" aria-label="Em atendimento">
					<h2><i></i>Em atendimento <span>{serving.length}</span></h2>
					{#each serving as i, k (k)}{@render card(i, `até ${hm(i.start_min + i.duration_min)}`)}{/each}
					{#if !serving.length}<p class="empty">Nenhum atendimento agora.</p>{/if}
				</section>
				<section class="qcol next" aria-label="Próximos">
					<h2><i></i>Próximos</h2>
					{#each next as i, k (k)}{@render card(i, '')}{/each}
					{#if !next.length}<p class="empty">Sem mais horários hoje.</p>{/if}
				</section>
			</div>
			<aside class="qr card">
				<div class="qr-img">{@html v.checkin_qr_svg}</div>
				<b>Chegou? Faça seu check-in</b>
				<p>Aponte a câmera do celular para o código e digite seu número. A profissional é avisada na hora.</p>
				<p class="sum">{total} {total === 1 ? 'horário' : 'horários'} hoje · {doneCount} {doneCount === 1 ? 'concluído' : 'concluídos'}</p>
			</aside>
		</div>
	</div>
{/if}

{#snippet card(i: Item, note: string)}
	<div class="it" style="--c:{i.professional_color}">
		<span class="time">{hm(i.start_min)}</span>
		<div><b>{i.client}</b><span>{i.service} · {i.professional}</span>{#if note}<small>{note}</small>{/if}</div>
	</div>
{/snippet}

<style>
	.tv { min-height: 100vh; padding: 24px 32px; display: grid; grid-template-rows: auto auto 1fr; gap: 18px; background: var(--bg); }
	header { display: flex; justify-content: space-between; align-items: center; }
	header > div:first-child { display: flex; align-items: center; gap: 12px; font-size: 24px; }
	.mk { width: 44px; height: 44px; border-radius: 12px; background: var(--accent); color: var(--on-accent); display: grid; place-items: center; font-weight: 700; font-size: 22px; }
	.clock { font-size: 44px; font-weight: 700; font-variant-numeric: tabular-nums; text-align: right; line-height: 1; }
	.clock small { display: block; font-size: 15px; font-weight: 400; color: var(--text2); margin-top: 6px; }
	.grid { display: grid; grid-template-columns: 1fr 300px; gap: 20px; align-items: start; }
	.cols { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 16px; }
	.qcol { display: grid; gap: 10px; align-content: start; }
	h2 { display: flex; align-items: center; gap: 8px; font-size: 18px; margin: 0 0 4px; }
	h2 i { width: 10px; height: 10px; border-radius: 50%; background: var(--dot); }
	h2 span { margin-left: auto; color: var(--text2); font-weight: 500; }
	.late { --dot: var(--st-canc); }
	.wait { --dot: var(--st-agu); }
	.serve { --dot: var(--st-at); }
	.next { --dot: var(--st-nc); }
	.it { display: flex; gap: 14px; align-items: center; padding: 14px 16px; background: var(--surface); border-radius: 14px; box-shadow: var(--shadow), inset 4px 0 0 var(--c); }
	.time { font-size: 22px; font-weight: 700; font-variant-numeric: tabular-nums; min-width: 64px; }
	.it div { display: grid; gap: 2px; min-width: 0; }
	.it b { font-size: 19px; }
	.it span { color: var(--text2); font-size: 15px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
	.it small { font-size: 13px; color: var(--text); font-weight: 600; }
	.late .it small { color: var(--danger); }
	.empty { color: var(--text2); font-size: 15px; margin: 0; padding: 14px 0; }
	.qr { display: grid; gap: 10px; padding: 20px; text-align: center; justify-items: center; }
	.qr-img :global(svg) { width: 240px; height: 240px; display: block; border-radius: 12px; }
	.qr b { font-size: 20px; }
	.qr p { margin: 0; color: var(--text2); font-size: 15px; }
	.qr .sum { margin-top: 8px; font-size: 13px; }
	@media (max-width: 1000px) { .grid { grid-template-columns: 1fr; } .cols { grid-auto-flow: row; } }
</style>
