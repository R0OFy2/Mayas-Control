//! Serve a SPA SvelteKit (`web/build`) embutida no binário.
//!
//! - Arquivos com hash em `_app/immutable/` recebem cache de 1 ano.
//! - Qualquer outro caminho que não seja arquivo cai no `index.html`
//!   (roteamento no cliente), sem cache.
//! - Em build de debug o rust-embed lê do disco, então `npm run build`
//!   reflete sem recompilar o Rust.

use axum::body::Body;
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../web/build"]
#[allow_missing = true]
struct Assets;

const INDEX: &str = "index.html";

pub async fn serve(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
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
