//! Serve a SPA SvelteKit (`web/build`) embutida no binário.
//!
//! - Arquivos com hash em `_app/immutable/` recebem cache de 1 ano.
//! - Qualquer outro caminho que não seja arquivo cai no `index.html`
//!   (roteamento no cliente), sem cache.
//! - Em build de debug o rust-embed lê do disco, então `npm run build`
//!   reflete sem recompilar o Rust.
//! - `<slug>.<PUBLIC_DOMAIN>/` leva à página pública do salão (MK-01).

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../web/build"]
#[allow_missing = true]
struct Assets;

const INDEX: &str = "index.html";

fn public_domain() -> &'static str {
    static D: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        std::env::var("PUBLIC_DOMAIN").unwrap_or_else(|_| "mayascontrol.com.br".into())
    })
}

/// Subdomínio do salão na raiz → endereço da página (`/s/<slug>`).
fn subdomain_redirect(host: &str, domain: &str, path: &str) -> Option<String> {
    if path != "/" {
        return None;
    }
    let host = host.split(':').next()?.to_ascii_lowercase();
    let slug = host.strip_suffix(domain)?.strip_suffix('.')?;
    let ok = !slug.is_empty()
        && !matches!(slug, "www" | "app" | "api" | "status")
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    ok.then(|| format!("https://{domain}/s/{slug}"))
}

pub async fn serve(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if let Some(to) = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| subdomain_redirect(h, public_domain(), uri.path()))
    {
        return (StatusCode::FOUND, [(header::LOCATION, to)]).into_response();
    }
    let path = uri.path().trim_start_matches('/');
    if !path.is_empty() {
        if let Some(resp) = asset(path) {
            return resp;
        }
        // Um arquivo com extensão que não existe é 404 de verdade, não rota.
        if path
            .rsplit('/')
            .next()
            .is_some_and(|last| last.contains('.'))
        {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    asset(INDEX).unwrap_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Interface web não compilada. Rode `npm run build` em web/.",
        )
            .into_response()
    })
}

fn asset(path: &str) -> Option<Response> {
    let file = Assets::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("_app/immutable/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut resp = Response::new(Body::from(file.data.into_owned()));
    let headers = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime.as_ref()) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Some(resp)
}

#[cfg(test)]
mod tests {
    use super::subdomain_redirect;

    #[test]
    fn subdominio_vai_para_a_pagina() {
        let d = "mayascontrol.com.br";
        assert_eq!(
            subdomain_redirect("salao-ipe.mayascontrol.com.br", d, "/").as_deref(),
            Some("https://mayascontrol.com.br/s/salao-ipe")
        );
        assert_eq!(
            subdomain_redirect("Salao-Ipe.mayascontrol.com.br:443", d, "/").as_deref(),
            Some("https://mayascontrol.com.br/s/salao-ipe")
        );
        assert!(subdomain_redirect("mayascontrol.com.br", d, "/").is_none());
        assert!(subdomain_redirect("www.mayascontrol.com.br", d, "/").is_none());
        assert!(subdomain_redirect("salao.mayascontrol.com.br", d, "/agenda").is_none());
        assert!(subdomain_redirect("a.b.mayascontrol.com.br", d, "/").is_none());
        assert!(subdomain_redirect("localhost:8080", d, "/").is_none());
    }
}
