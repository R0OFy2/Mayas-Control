<script lang="ts">
	import { goto } from '$app/navigation';
	import { get, post } from '#lib/api/client.ts';
	import type { Me } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import Field from '#lib/ui/Field.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let f = $state({
		salon_name: '', slug: '', owner_name: '', email: '', password: '',
		business_type: 'salon', accept_terms: false
	});
	let slugTouched = $state(false);
	let slugMsg = $state('');
	const form = new FormState();

	function slugify(s: string) {
		return s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase()
			.replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40);
	}

	$effect(() => {
		if (!slugTouched) f.slug = slugify(f.salon_name);
	});

	let timer: ReturnType<typeof setTimeout>;
	$effect(() => {
		const s = f.slug;
		clearTimeout(timer);
		if (s.length < 3) { slugMsg = ''; return; }
		timer = setTimeout(async () => {
			const r = await get<{ available: boolean; message: string | null }>(`/auth/slug-available?slug=${encodeURIComponent(s)}`);
			slugMsg = r.available ? '' : (r.message ?? 'Indisponível');
		}, 300);
	});

	async function submit(e: Event) {
		e.preventDefault();
		const me = await form.run(() => post<Me>('/auth/signup', f));
		if (me) {
			session.set(me);
			await goto('/inicio');
		}
	}
</script>

<svelte:head><title>Criar conta · Mayas Control</title></svelte:head>

<div class="auth">
	<form class="auth-card card" onsubmit={submit} style="width:min(480px,100%)">
		<div class="brand"><span class="mark" aria-hidden="true">M</span><div><b>Mayas Control</b><span>Teste grátis com todos os módulos</span></div></div>
		<h1 class="t1">Crie a conta do seu salão</h1>
		<Field label="Nome do salão" id="salon_name" error={form.errors.salon_name}>
			<input class="inp" id="salon_name" required bind:value={f.salon_name} />
		</Field>
		<Field label="Endereço da sua página" id="slug" error={form.errors.slug || slugMsg} help="{f.slug || 'seu-salao'}.mayascontrol.com.br">
			<input class="inp" id="slug" required bind:value={f.slug} oninput={() => (slugTouched = true)} aria-invalid={!!(form.errors.slug || slugMsg)} />
		</Field>
		<Field label="Tipo de negócio" id="business_type">
			<select class="inp" id="business_type" bind:value={f.business_type}>
				<option value="salon">Salão de beleza</option>
				<option value="barbershop">Barbearia</option>
				<option value="aesthetics">Clínica de estética</option>
				<option value="nails">Esmalteria</option>
				<option value="spa">Spa</option>
				<option value="other">Outro</option>
			</select>
		</Field>
		<Field label="Seu nome" id="owner_name" error={form.errors.owner_name}>
			<input class="inp" id="owner_name" required autocomplete="name" bind:value={f.owner_name} />
		</Field>
		<Field label="E-mail" id="email" error={form.errors.email}>
			<input class="inp" id="email" type="email" required autocomplete="email" bind:value={f.email} />
		</Field>
		<Field label="Senha" id="password" error={form.errors.password} help="Pelo menos 8 caracteres.">
			<input class="inp" id="password" type="password" required autocomplete="new-password" bind:value={f.password} />
		</Field>
		<label class="check">
			<input type="checkbox" bind:checked={f.accept_terms} />
			<span>Li e aceito os <a href="/termos" target="_blank">termos de uso</a>, a <a href="/privacidade" target="_blank">política de privacidade</a> e o acordo de tratamento de dados.</span>
		</label>
		{#if form.errors.accept_terms}<span class="sec" style="color:var(--danger)">{form.errors.accept_terms}</span>{/if}
		<button class="btn pri lg" disabled={form.busy}>{form.busy ? 'Criando…' : 'Criar conta e começar'}</button>
		<p class="sec">Já tem conta? <a href="/entrar">Entrar</a></p>
	</form>
</div>
