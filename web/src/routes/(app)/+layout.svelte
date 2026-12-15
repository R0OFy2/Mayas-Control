<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { post, setUnauthorizedHandler } from '#lib/api/client.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { NAV, READY } from '#lib/nav.ts';
	import { initials } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import NpsPrompt from '#lib/ui/NpsPrompt.svelte';
	import OfflineBar from '#lib/offline/OfflineBar.svelte';
	import { queue } from '#lib/offline/queue.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import HelpPanel from '#lib/support/HelpPanel.svelte';
	import type { Snippet } from 'svelte';

	let { children }: { children: Snippet } = $props();
	let rail = $state(localStorage.getItem('rail') === '1');
	let sideOpen = $state(false);
	let prefsOpen = $state(false);
	let helpOpen = $state(false);
	// Notificação de resposta do suporte abre a ajuda (?ajuda=1).
	$effect(() => {
		if (page.url.searchParams.get('ajuda') === '1') {
			helpOpen = true;
			const u = new URL(page.url.href);
			u.searchParams.delete('ajuda');
			goto(u.pathname + u.search, { replace: true, shallow: true });
		}
	});

	setUnauthorizedHandler(() => {
		session.me = null;
		goto(`/entrar?voltar=${encodeURIComponent(location.pathname)}`);
	});

	$effect(() => {
		if (!session.me) {
			session.load().then((me) => {
				if (!me) goto(`/entrar?voltar=${encodeURIComponent(location.pathname)}`);
			});
		}
	});

	$effect(() => localStorage.setItem('rail', rail ? '1' : '0'));

	const groups = $derived(
		NAV.map(([g, items]) => [g, items.filter((i) => READY.has(i.href) && session.can(i.module) && (!i.proOnly || !!session.me?.professional_id))] as const).filter(
			([, items]) => items.length
		)
	);

	const roleLabel: Record<string, string> = {
		owner: 'Proprietário', manager: 'Gerente', reception: 'Recepção',
		professional: 'Profissional', stock: 'Estoquista', accountant: 'Contador'
	};

	// Multiunidade: unidade escolhida fica no aparelho e vai em toda chamada.
	let unit = $state(localStorage.getItem('unit') ?? '');
	$effect(() => {
		const us = session.me?.units ?? [];
		if (!session.me) return;
		const ok = us.some((u) => u.id === unit);
		if (unit && !ok) {
			localStorage.removeItem('unit');
			unit = '';
		}
		if (!unit && session.me.units_restricted && us[0]) {
			unit = us[0].id;
			localStorage.setItem('unit', unit);
		}
	});
	function switchUnit(e: Event) {
		const v = (e.currentTarget as HTMLSelectElement).value;
		if (v) localStorage.setItem('unit', v);
		else localStorage.removeItem('unit');
		location.reload();
	}

	async function logout() {
		if (queue.ops.length && !(await dialog.confirm('Há lançamentos feitos sem internet', 'Eles ainda não subiram ou precisam de conferência. Sair agora pode fazer você perdê-los.', 'Sair mesmo assim'))) return;
		await post('/auth/logout');
		// Cópia do dia e fila ficam só enquanto a pessoa está logada neste aparelho.
		navigator.serviceWorker?.controller?.postMessage('clear-data');
		for (const o of queue.ops) await queue.dismiss(o.id);
		session.me = null;
		await goto('/entrar');
	}

	let theme = $state<'auto' | 'light' | 'dark'>('auto');
	let density = $state<'comfortable' | 'compact'>('comfortable');
	let lite = $state(false);
	$effect(() => {
		const p = session.me?.user.preferences;
		if (p) { theme = p.theme; density = p.density; lite = p.light_mode; }
	});
	function savePrefs() {
		session.savePreferences({ theme, density, light_mode: lite });
	}

	// Aviso de instabilidade (PL-05): consulta a página de status a cada 5 min.
	type Incident = { id: string; title: string; impact: string; status: string };
	let incident = $state<Incident | null>(null);
	$effect(() => {
		const check = () =>
			fetch('/api/public/status')
				.then((r) => (r.ok ? r.json() : null))
				.then((s: { active: Incident[] } | null) => {
					incident = s?.active.find((i) => i.status !== 'scheduled') ?? null;
				})
				.catch(() => {});
		check();
		const t = setInterval(check, 300_000);
		return () => clearInterval(t);
	});

	// Conversas não lidas no menu (MK-07): atualiza a cada minuto.
	$effect(() => {
		if (!session.can('marketing')) return;
		const t = setInterval(() => {
			if (document.hidden) return;
			fetch('/api/auth/me', { credentials: 'same-origin' })
				.then((r) => (r.ok ? r.json() : null))
				.then((m: { unread_conversations: number; unread_notifications: number } | null) => {
					if (m && session.me) {
						session.me.unread_conversations = m.unread_conversations;
						session.me.unread_notifications = m.unread_notifications;
					}
				})
				.catch(() => {});
		}, 60_000);
		return () => clearInterval(t);
	});

	const status = $derived(session.me?.tenant.status);
	const trialDays = $derived.by(() => {
		const t = session.me?.tenant.trial_ends_at;
		return t ? Math.max(0, Math.ceil((new Date(t).getTime() - Date.now()) / 86400000)) : null;
	});
</script>

{#if session.me}
	<div class="app" class:rail>
		<aside class="side glass" class:open={sideOpen} aria-label="Navegação">
			<div class="brand">
				<span class="mark" aria-hidden="true">M</span>
				<div><b>Mayas Control</b><span>{session.me.tenant.name}</span></div>
			</div>
			{#if session.me.units.length > 1}
				<label class="unit-pick">
					<Icon name="home" />
					<span class="sr">Unidade</span>
					<select class="inp" value={unit} onchange={switchUnit} aria-label="Unidade em uso">
						{#if !session.me.units_restricted}<option value="">Todas as unidades</option>{/if}
						{#each session.me.units as u (u.id)}<option value={u.id}>{u.name}</option>{/each}
					</select>
				</label>
			{:else if session.me.units_restricted && session.me.units[0]}
				<div class="unit-pick" style="padding:9px 10px"><Icon name="home" /><b style="color:var(--text);font-size:14px">{session.me.units[0].name}</b></div>
			{/if}
			<nav>
				{#each groups as [g, items] (g)}
					<div class="grp">{g}</div>
					{#each items as it (it.href)}
						<a class="nav" href={it.href} title={it.label} onclick={() => (sideOpen = false)}
							aria-current={page.url.pathname.startsWith(it.href) ? 'page' : undefined}>
							<Icon name={it.icon} /><span class="lbl">{it.label}</span>
							{#if it.href === '/conversas' && session.me?.unread_conversations}<span class="nav-badge" aria-label="{session.me.unread_conversations} não lidas">{session.me.unread_conversations}</span>{/if}
						</a>
					{/each}
				{/each}
			</nav>
			<div class="side-foot">
				<span class="av" aria-hidden="true">{initials(session.me.user.full_name)}</span>
				<div class="who">{session.me.user.full_name}<span>{roleLabel[session.me.user.role]}</span></div>
				<button class="btn icon ghost bell" onclick={() => (helpOpen = !helpOpen)} aria-label="Ajuda" aria-expanded={helpOpen} title="Ajuda">
					<Icon name="help" />{#if session.me.support_unread}<span class="dot"></span>{/if}
				</button>
				<a class="btn icon ghost bell" href="/notificacoes" aria-label="Notificações">
					<Icon name="bell" />{#if session.me.unread_notifications}<span class="dot"></span>{/if}
				</a>
				<button class="btn icon ghost" onclick={() => (prefsOpen = !prefsOpen)} aria-label="Aparência e conta" aria-expanded={prefsOpen}><Icon name="sliders" /></button>
			</div>
		</aside>
		<main>
			{#if session.me.support_staff}
				<div class="banner warn" role="status"><Icon name="shield" />Modo suporte: {session.me.support_staff}, da equipe Mayas, está usando a conta com sua autorização. Tudo fica na auditoria.</div>
			{/if}
			{#if incident}
				<div class="banner {incident.impact === 'major' ? 'err' : 'warn'}" role="status"><Icon name="alert" />{incident.impact === 'maintenance' ? 'Manutenção em andamento' : 'Instabilidade'}: {incident.title}. <a href="/status" target="_blank" rel="noopener">Acompanhar</a></div>
			{/if}
			{#if status === 'past_due'}
				<div class="banner warn" role="status"><Icon name="alert" />Assinatura em atraso: agenda, clientes e configurações continuam funcionando; o resto fica só leitura até o pagamento. <a href="/ajustes/assinatura">Regularizar</a></div>
			{:else if status === 'read_only' || status === 'cancelled'}
				<div class="banner err" role="status"><Icon name="lock" />Conta em modo leitura. Seus dados estão guardados. <a href="/ajustes/assinatura">Reativar</a></div>
			{:else if status === 'trial' && trialDays !== null}
				<div class="banner" role="status">Teste grátis: {trialDays} {trialDays === 1 ? 'dia restante' : 'dias restantes'}.</div>
			{/if}
			<button class="btn icon ghost menu-btn" style="position:fixed;top:10px;left:10px;z-index:16" onclick={() => (sideOpen = !sideOpen)} aria-label="Abrir menu"><Icon name="menu" /></button>
			<OfflineBar />
			{@render children()}
		</main>
		<NpsPrompt />
		<HelpPanel bind:open={helpOpen} />
	</div>
	{#if prefsOpen}
		<div class="pop glass on" role="dialog" aria-label="Aparência">
			<div class="hl">Aparência</div>
			<div class="row"><span>Tema</span><Seg label="Tema" bind:value={theme} options={[['auto', 'Sistema'], ['light', 'Claro'], ['dark', 'Escuro']]} /></div>
			<div class="row"><span>Densidade</span><Seg label="Densidade" bind:value={density} options={[['comfortable', 'Confortável'], ['compact', 'Compacto']]} /></div>
			<label class="row"><span>Modo leve<br /><span class="sec">Sem vidro nem animação, para máquinas fracas</span></span><input type="checkbox" class="sw" bind:checked={lite} /></label>
			<label class="row"><span>Barra lateral recolhida</span><input type="checkbox" class="sw" bind:checked={rail} /></label>
			<button class="btn pri" onclick={() => { savePrefs(); prefsOpen = false; }}>Salvar</button>
			<div class="row" style="border-top:1px solid var(--sep);padding-top:10px">
				<a href="/ajustes/seguranca" onclick={() => (prefsOpen = false)}>Senha e aparelhos</a>
				<button class="btn danger" onclick={logout}><Icon name="out" />Sair</button>
			</div>
		</div>
	{/if}
{:else}
	<div class="auth"><div class="skeleton" style="width:200px;height:24px"></div></div>
{/if}
