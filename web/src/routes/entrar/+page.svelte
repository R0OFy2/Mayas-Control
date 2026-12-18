<script lang="ts">
	import { goto } from '$app/navigation';
	import { post, ApiError } from '#lib/api/client.ts';
	import type { Me } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import Field from '#lib/ui/Field.svelte';

	let email = $state('');
	let password = $state('');
	let busy = $state(false);
	let error = $state('');
	let choices = $state<{ tenant_id: string; name: string; slug: string }[]>([]);

	async function submit(tenantId?: string) {
		busy = true;
		error = '';
		try {
			const r = await post<Me | { choose_tenant: typeof choices }>('/auth/login', {
				email,
				password,
				tenant_id: tenantId
			});
			if ('choose_tenant' in r) {
				choices = r.choose_tenant;
				return;
			}
			session.set(r);
			const next = new URLSearchParams(location.search).get('voltar');
			await goto(next && next.startsWith('/') ? next : '/agenda');
		} catch (e) {
			error = e instanceof ApiError ? e.message : 'Sem conexão com o servidor.';
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Entrar · Mayas Control</title></svelte:head>

<div class="auth">
	<form class="auth-card card" onsubmit={(e) => { e.preventDefault(); submit(); }}>
		<div class="brand"><span class="mark" aria-hidden="true">M</span><div><b>Mayas Control</b><span>Gestão para salões</span></div></div>
		<h1 class="t1">Entrar</h1>
		{#if choices.length}
			<p class="sec">Seu e-mail tem acesso a mais de um salão. Qual deles?</p>
			<div class="list">
				{#each choices as c (c.tenant_id)}
					<button type="button" class="li nav" onclick={() => submit(c.tenant_id)}>
						<div class="grow">{c.name}<small>{c.slug}</small></div>
					</button>
				{/each}
			</div>
		{:else}
			<Field label="E-mail" id="email">
				<input class="inp" id="email" type="email" autocomplete="username" required bind:value={email} />
			</Field>
			<Field label="Senha" id="password" error={error}>
				<input class="inp" id="password" type="password" autocomplete="current-password" required bind:value={password} aria-invalid={!!error} />
			</Field>
			<button class="btn pri lg" disabled={busy}>{busy ? 'Entrando…' : 'Entrar'}</button>
			<p class="sec">Ainda não tem conta? <a href="/cadastro">Crie a do seu salão</a>, com teste grátis e sem cartão.</p>
		{/if}
	</form>
</div>
