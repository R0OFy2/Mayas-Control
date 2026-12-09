import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

// SPA pura (seção 4.1): o binário Rust serve `build/` e devolve o
// `index.html` para qualquer rota que não seja arquivo nem `/api`.
export default defineConfig({
	plugins: [
		sveltekit({
			adapter: adapter({ pages: 'build', assets: 'build', fallback: 'index.html', strict: true }),
			compilerOptions: { runes: true }
		})
	],
	server: {
		// Em desenvolvimento a API roda em `cargo run -p mayas-server` (porta 8080).
		proxy: { '/api': 'http://localhost:8080' }
	},
	build: { target: 'es2022' }
});
