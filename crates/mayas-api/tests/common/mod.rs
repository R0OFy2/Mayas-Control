//! Utilitários dos testes HTTP: sobe o roteador real sobre um banco novo
//! (criado pelo `#[sqlx::test]`) e fala com ele como o front falaria.
#![allow(dead_code)]

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

pub use mayas_db::PgPool;

pub const PASSWORD: &str = "senha-forte-2026";

#[derive(Clone)]
pub struct TestApp {
    pub router: axum::Router,
    pub pool: PgPool,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub token: String,
    pub tenant_id: String,
    pub user_id: String,
    pub professional_id: Option<String>,
    pub me: Value,
}

pub struct Resp {
    pub status: StatusCode,
    pub body: Value,
    pub headers: axum::http::HeaderMap,
}

impl Resp {
    #[track_caller]
    pub fn ok(&self) -> &Value {
        assert!(
            self.status.is_success(),
            "esperava sucesso, veio {} {}",
            self.status,
            self.body
        );
        &self.body
    }

    #[track_caller]
    pub fn status(&self, expected: u16) -> &Value {
        assert_eq!(
            self.status.as_u16(),
            expected,
            "status inesperado; corpo: {}",
            self.body
        );
        &self.body
    }
}

impl TestApp {
    pub fn new(pool: PgPool) -> Self {
        Self::with_config(
            pool,
            mayas_api::ApiConfig {
                cookie_secure: false,
                ..mayas_api::ApiConfig::default()
            },
        )
    }

    pub fn with_config(pool: PgPool, config: mayas_api::ApiConfig) -> Self {
        let state = mayas_api::AppState::new(pool.clone(), "test", config);
        Self::with_state(state)
    }

    pub fn with_state(state: mayas_api::AppState) -> Self {
        Self {
            pool: state.pool.clone(),
            router: mayas_api::router(state),
        }
    }

    /// Requisição com cookie (backoffice da equipe Mayas).
    pub async fn with_cookie(
        &self,
        method: Method,
        uri: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> Resp {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, cookie);
        let req = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                req.body(Body::from(b.to_string()))
            }
            None => req.body(Body::empty()),
        }
        .unwrap();
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        Resp {
            status,
            body,
            headers,
        }
    }

    /// Resposta binária (arquivos).
    pub async fn bytes(
        &self,
        method: Method,
        uri: &str,
        token: &str,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, headers, bytes)
    }

    pub async fn call(
        &self,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Resp {
        self.call_h(method, uri, token, body, &[]).await
    }

    /// Requisição com cabeçalhos extras (ex.: `x-mayas-unit`).
    pub async fn call_h(
        &self,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
        extra: &[(&str, &str)],
    ) -> Resp {
        let mut req = Request::builder().method(method).uri(uri);
        for (k, v) in extra {
            req = req.header(*k, *v);
        }
        if let Some(t) = token {
            req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        Resp {
            status,
            body,
            headers,
        }
    }

    pub async fn signup(&self, slug: &str) -> Session {
        let r = self
            .call(
                Method::POST,
                "/api/auth/signup",
                None,
                Some(json!({
                    "salon_name": format!("Salão {slug}"),
                    "slug": slug,
                    "owner_name": "Dona do Salão",
                    "email": format!("dona@{slug}.com.br"),
                    "password": PASSWORD,
                    "accept_terms": true
                })),
            )
            .await;
        r.status(201);
        session_from(&r)
    }

    pub async fn login(&self, email: &str, password: &str) -> Resp {
        self.call(
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "email": email, "password": password })),
        )
        .await
    }

    /// Cria um usuário com o papel informado (como o dono faria) e entra
    /// com ele. Se `professional` for verdadeiro, liga a um profissional.
    pub async fn member(&self, owner: &Session, role: &str, professional: bool) -> Session {
        let email = format!("{role}-{}@equipe.com.br", uuid::Uuid::now_v7().simple());
        let user = self
            .call(
                Method::POST,
                "/api/team/users",
                Some(&owner.token),
                Some(json!({
                    "email": email, "full_name": format!("Pessoa {role}"),
                    "role": role, "password": PASSWORD
                })),
            )
            .await;
        let user_id = user.ok()["id"].as_str().unwrap().to_owned();
        if professional {
            self.call(
                Method::POST,
                "/api/team/professionals",
                Some(&owner.token),
                Some(json!({ "display_name": format!("Pro {role}"), "user_id": user_id })),
            )
            .await
            .ok();
        }
        let r = self.login(&email, PASSWORD).await;
        r.status(200);
        session_from(&r)
    }

    /// Entra com um usuário já criado (senha padrão dos testes).
    #[allow(dead_code)]
    pub async fn session(&self, email: &str) -> Session {
        let r = self.login(email, PASSWORD).await;
        r.status(200);
        session_from(&r)
    }
}

fn session_from(r: &Resp) -> Session {
    let cookie = r
        .headers
        .get(header::SET_COOKIE)
        .expect("Set-Cookie")
        .to_str()
        .unwrap();
    let token = cookie
        .split(';')
        .next()
        .unwrap()
        .trim_start_matches("mayas_session=")
        .to_owned();
    Session {
        token,
        tenant_id: r.body["tenant"]["id"].as_str().unwrap().to_owned(),
        user_id: r.body["user"]["id"].as_str().unwrap().to_owned(),
        professional_id: r.body["professional_id"].as_str().map(str::to_owned),
        me: r.body.clone(),
    }
}

impl Session {
    pub async fn get(&self, app: &TestApp, uri: &str) -> Resp {
        app.call(Method::GET, uri, Some(&self.token), None).await
    }
    pub async fn post(&self, app: &TestApp, uri: &str, body: Value) -> Resp {
        app.call(Method::POST, uri, Some(&self.token), Some(body))
            .await
    }
    pub async fn put(&self, app: &TestApp, uri: &str, body: Value) -> Resp {
        app.call(Method::PUT, uri, Some(&self.token), Some(body))
            .await
    }
    pub async fn patch(&self, app: &TestApp, uri: &str, body: Value) -> Resp {
        app.call(Method::PATCH, uri, Some(&self.token), Some(body))
            .await
    }
    pub async fn delete(&self, app: &TestApp, uri: &str) -> Resp {
        app.call(Method::DELETE, uri, Some(&self.token), None).await
    }
    /// GET/POST na unidade escolhida no topo.
    #[allow(dead_code)]
    pub async fn get_in(&self, app: &TestApp, unit: &str, uri: &str) -> Resp {
        app.call_h(
            Method::GET,
            uri,
            Some(&self.token),
            None,
            &[("x-mayas-unit", unit)],
        )
        .await
    }
    #[allow(dead_code)]
    pub async fn post_in(&self, app: &TestApp, unit: &str, uri: &str, body: Value) -> Resp {
        app.call_h(
            Method::POST,
            uri,
            Some(&self.token),
            Some(body),
            &[("x-mayas-unit", unit)],
        )
        .await
    }
}

/// Muda a situação comercial do salão direto no banco (simula o job de cobrança).
pub async fn set_tenant_status(pool: &PgPool, tenant: &str, status: &str) {
    let mut tx = mayas_db::TenantTx::begin(pool, tenant.parse::<uuid::Uuid>().unwrap().into())
        .await
        .unwrap();
    sqlx::query("UPDATE tenants SET status = $1")
        .bind(status)
        .execute(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

impl TestApp {
    /// Envia um arquivo em multipart (campo `file` e, se houver, `kind`).
    pub async fn upload(
        &self,
        uri: &str,
        token: &str,
        kind: Option<&str>,
        name: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> Resp {
        let boundary = "mayasboundary7";
        let mut body = Vec::new();
        if let Some(k) = kind {
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"kind\"\r\n\r\n{k}\r\n"
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: {content_type}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(body))
            .unwrap();
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        Resp {
            status,
            body,
            headers,
        }
    }

    /// Lê o conteúdo cru de uma rota (download de arquivo).
    pub async fn raw(&self, uri: &str, token: &str) -> (StatusCode, Vec<u8>) {
        let req = Request::builder()
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let resp = self.router.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        (
            status,
            resp.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
    }
}

impl TestApp {
    /// Requisição com cabeçalhos próprios (webhooks). Devolve (status, corpo).
    pub async fn hook(
        &self,
        method: Method,
        uri: &str,
        body: String,
        headers: &[(&str, &str)],
    ) -> (u16, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = self
            .router
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let v = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        (status, v)
    }
}
