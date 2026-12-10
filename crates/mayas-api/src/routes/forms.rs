//! Anamneses e documentos (AN-01 a AN-03): modelos do salão, fichas geradas
//! para a cliente, link para preencher e assinar no celular e PDF.
//!
//! Respostas e documentos preenchidos são dados sensíveis (LGPD): ficam
//! cifrados no banco (`crypto::Sealer`), toda leitura do conteúdo entra na
//! auditoria e a assinatura registra o consentimento "dados de saúde".

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mayas_db::TenantTx;
use mayas_db::repo::agenda as agenda_repo;
use mayas_db::repo::clients as clients_repo;
use mayas_db::repo::forms::{
    self as repo, ApptSummary, Form, NewForm, NewTemplate, Signed, Template,
};
use mayas_domain::access::{Action, Module};
use mayas_domain::forms::{self as dom, Answers, Field, FieldKind, Kind, Vars};
use mayas_domain::pdf::Pdf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Date, Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{Ctx, NONE};
use crate::extract::{Json, Path};
use crate::routes::commissions::{SignInput, check_signature, client_meta};
use crate::{ApiError, ApiResult, AppState};

const LINK_DAYS: i64 = 7;
const P_BODY: &str = "form_body";
const P_ANSWERS: &str = "form_answers";

async fn today(tx: &mut TenantTx) -> ApiResult<Date> {
    let tz = agenda_repo::timezone(tx).await?;
    Ok(agenda_repo::local_now(tx, &tz).await?.0)
}

fn ferr(fields: &[Field], e: dom::FieldError) -> ApiError {
    match fields.iter().position(|f| f.id == e.field) {
        Some(i) => ApiError::invalid("fields", format!("Item {}: {}", i + 1, e.message)),
        None if e.field == "name" => ApiError::invalid("name", e.message),
        None if e.field == "body" => ApiError::invalid("body", e.message),
        None => ApiError::invalid("fields", e.message),
    }
}

fn fmt_address(a: &serde_json::Value) -> (String, String) {
    let g = |k: &str| {
        a.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let mut parts: Vec<String> = [g("street"), g("number"), g("complement"), g("district")]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let city = g("city");
    if !city.is_empty() {
        let uf = g("state");
        parts.push(if uf.is_empty() {
            city.clone()
        } else {
            format!("{city}/{uf}")
        });
    }
    (parts.join(", "), city)
}

fn brl(cents: i64) -> String {
    let neg = cents < 0;
    let c = cents.unsigned_abs();
    let int = (c / 100).to_string();
    let mut grouped = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    format!("{}R$ {grouped},{:02}", if neg { "-" } else { "" }, c % 100)
}

fn fmt_date(d: Date) -> String {
    format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
}

/// Valores das variáveis para a cliente (e o atendimento, se escolhido).
async fn vars(
    tx: &mut TenantTx,
    client: &clients_repo::Client,
    appt: Option<&ApptSummary>,
) -> ApiResult<Vars> {
    let (salon, salon_doc, salon_addr, city) = super::partners::salon(tx).await?;
    let (addr, _) = fmt_address(&client.address.0);
    let mut v = Vars::new();
    v.insert("cliente", client.full_name.clone());
    v.insert(
        "primeiro_nome",
        client
            .full_name
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_owned(),
    );
    v.insert(
        "cpf",
        client
            .document
            .as_deref()
            .map(dom::fmt_doc)
            .unwrap_or_default(),
    );
    v.insert(
        "nascimento",
        client.birthday.map(fmt_date).unwrap_or_default(),
    );
    v.insert("telefone", client.phone.clone().unwrap_or_default());
    v.insert("endereco", addr);
    v.insert("salao", salon);
    v.insert("cnpj", dom::fmt_doc(&salon_doc));
    v.insert("endereco_salao", salon_addr);
    v.insert("cidade", city);
    v.insert("data", dom::long_date(today(tx).await?));
    if let Some(a) = appt {
        v.insert("servico", a.services.clone());
        v.insert("profissional", a.professionals.clone());
        v.insert("valor", brl(a.total_cents));
    }
    Ok(v)
}

// ---------------------------------------------------------------------------
// Modelos (AN-01, AN-03)
// ---------------------------------------------------------------------------

/// Cria os modelos prontos na primeira vez que o salão abre a tela.
async fn ensure_seed(tx: &mut TenantTx) -> ApiResult<()> {
    if !repo::claim_seed(tx).await? {
        return Ok(());
    }
    for (kind, name, desc, fields, body) in dom::starter_templates() {
        repo::insert_template(
            tx,
            &NewTemplate {
                id: Uuid::now_v7(),
                kind: kind.as_str(),
                name,
                description: desc,
                fields: &fields,
                body,
                by: None,
            },
        )
        .await?;
    }
    Ok(())
}

#[utoipa::path(get, path = "/api/form-templates", tag = "clients",
    responses((status = 200, body = [Template])))]
pub async fn templates(mut ctx: Ctx) -> ApiResult<Json<Vec<Template>>> {
    ctx.require(Module::Clients, Action::Access)?;
    ensure_seed(&mut ctx.tx).await?;
    let list = repo::templates(&mut ctx.tx, None).await?;
    ctx.commit().await?;
    Ok(Json(list))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Variable {
    pub key: &'static str,
    pub label: &'static str,
}

/// Variáveis aceitas nos documentos.
#[utoipa::path(get, path = "/api/form-templates/variables", tag = "clients",
    responses((status = 200, body = [Variable])))]
pub async fn variables(ctx: Ctx) -> ApiResult<Json<Vec<Variable>>> {
    ctx.require(Module::Clients, Action::Access)?;
    Ok(Json(
        dom::VARIABLES
            .iter()
            .map(|(key, label)| Variable { key, label })
            .collect(),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TemplateInput {
    /// anamnesis ou document (só na criação).
    #[serde(default)]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    #[schema(value_type = Vec<Object>)]
    pub fields: Vec<Field>,
    #[serde(default)]
    pub body: String,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default)]
    pub version: i64,
}

const fn yes() -> bool {
    true
}

fn check_template(
    kind: Kind,
    i: &TemplateInput,
) -> ApiResult<(String, String, Vec<Field>, String)> {
    let name = dom::check_name(&i.name).map_err(|e| ApiError::invalid("name", e.message))?;
    let desc = i.description.trim().to_owned();
    if desc.chars().count() > 200 {
        return Err(ApiError::invalid(
            "description",
            "Descrição com mais de 200 letras.",
        ));
    }
    match kind {
        Kind::Anamnesis => {
            let fields = dom::normalize_fields(&i.fields).map_err(|e| ferr(&i.fields, e))?;
            Ok((name, desc, fields, String::new()))
        }
        Kind::Document => {
            let body =
                dom::check_body(&i.body).map_err(|e| ApiError::invalid("body", e.message))?;
            Ok((name, desc, Vec::new(), body))
        }
    }
}

fn name_taken(e: ApiError) -> ApiError {
    match e {
        ApiError::Conflict => ApiError::invalid("name", "Já existe um modelo ativo com esse nome."),
        other => other,
    }
}

#[utoipa::path(post, path = "/api/form-templates", tag = "clients", request_body = TemplateInput,
    responses((status = 201, body = Template)))]
pub async fn create_template(
    mut ctx: Ctx,
    Json(i): Json<TemplateInput>,
) -> ApiResult<(StatusCode, Json<Template>)> {
    ctx.require(Module::Settings, Action::Edit)?;
    let kind = Kind::parse(&i.kind)
        .ok_or_else(|| ApiError::invalid("kind", "Tipo de modelo inválido."))?;
    let (name, desc, fields, body) = check_template(kind, &i)?;
    let id = Uuid::now_v7();
    repo::insert_template(
        &mut ctx.tx,
        &NewTemplate {
            id,
            kind: kind.as_str(),
            name: &name,
            description: &desc,
            fields: &fields,
            body: &body,
            by: Some(ctx.user.id.into_uuid()),
        },
    )
    .await
    .map_err(|e| name_taken(e.into()))?;
    let t = repo::template(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "form_template.created",
        "form_template",
        Some(id),
        NONE,
        Some(&serde_json::json!({"kind": kind.as_str(), "name": name, "items": fields.len()})),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(t)))
}

#[utoipa::path(put, path = "/api/form-templates/{id}", tag = "clients", request_body = TemplateInput,
    responses((status = 200, body = Template), (status = 409)))]
pub async fn update_template(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<TemplateInput>,
) -> ApiResult<Json<Template>> {
    ctx.require(Module::Settings, Action::Edit)?;
    let before = repo::template(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let kind = Kind::parse(&before.kind).ok_or(ApiError::Internal)?;
    let (name, desc, fields, body) = check_template(kind, &i)?;
    if !repo::update_template(
        &mut ctx.tx,
        id,
        i.version,
        &repo::TemplateUpdate {
            name: &name,
            description: &desc,
            fields: &fields,
            body: &body,
            active: i.active,
        },
    )
    .await
    .map_err(|e| name_taken(e.into()))?
    {
        return Err(ApiError::Conflict);
    }
    let t = repo::template(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let action = match (before.active, i.active) {
        (true, false) => "form_template.archived",
        (false, true) => "form_template.restored",
        _ => "form_template.updated",
    };
    ctx.audit(
        action,
        "form_template",
        Some(id),
        Some(&serde_json::json!({"name": before.name, "items": before.fields.0.len()})),
        Some(&serde_json::json!({"name": name, "items": fields.len()})),
    )
    .await?;
    ctx.commit().await?;
    Ok(Json(t))
}

#[utoipa::path(post, path = "/api/form-templates/{id}/duplicate", tag = "clients",
    responses((status = 201, body = Template)))]
pub async fn duplicate_template(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
) -> ApiResult<(StatusCode, Json<Template>)> {
    ctx.require(Module::Settings, Action::Edit)?;
    let src = repo::template(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let names: Vec<String> = repo::templates(&mut ctx.tx, None)
        .await?
        .into_iter()
        .filter(|t| t.active && t.kind == src.kind)
        .map(|t| t.name.to_lowercase())
        .collect();
    let mut n = 1;
    let name = loop {
        let candidate = if n == 1 {
            format!("{} (cópia)", src.name)
        } else {
            format!("{} (cópia {n})", src.name)
        };
        let candidate: String = candidate.chars().take(dom::MAX_NAME).collect();
        if !names.contains(&candidate.to_lowercase()) {
            break candidate;
        }
        n += 1;
    };
    let new_id = Uuid::now_v7();
    repo::insert_template(
        &mut ctx.tx,
        &NewTemplate {
            id: new_id,
            kind: &src.kind,
            name: &name,
            description: &src.description,
            fields: &src.fields.0,
            body: &src.body,
            by: Some(ctx.user.id.into_uuid()),
        },
    )
    .await?;
    let t = repo::template(&mut ctx.tx, new_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.audit(
        "form_template.created",
        "form_template",
        Some(new_id),
        NONE,
        Some(&serde_json::json!({"copy_of": id, "name": name})),
    )
    .await?;
    ctx.commit().await?;
    Ok((StatusCode::CREATED, Json(t)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PreviewInput {
    pub body: String,
    pub client_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Preview {
    pub text: String,
    /// Variáveis que ficariam em branco para esta cliente.
    pub missing: Vec<&'static str>,
}

/// Prévia do documento com os dados de uma cliente (ou de exemplo).
#[utoipa::path(post, path = "/api/form-templates/preview", tag = "clients", request_body = PreviewInput,
    responses((status = 200, body = Preview)))]
pub async fn preview(mut ctx: Ctx, Json(i): Json<PreviewInput>) -> ApiResult<Json<Preview>> {
    ctx.require(Module::Clients, Action::Access)?;
    let body = dom::check_body(&i.body).map_err(|e| ApiError::invalid("body", e.message))?;
    let v = match i.client_id {
        Some(c) => {
            let client = super::clients::load_visible(&mut ctx, c).await?;
            vars(&mut ctx.tx, &client, None).await?
        }
        None => {
            let (salon, doc, addr, city) = super::partners::salon(&mut ctx.tx).await?;
            let mut v = Vars::new();
            for (k, val) in [
                ("cliente", "Mariana Costa"),
                ("primeiro_nome", "Mariana"),
                ("cpf", "529.982.247-25"),
                ("nascimento", "02/05/1990"),
                ("telefone", "(11) 91234-5678"),
                ("endereco", "Rua Exemplo, 100 – São Paulo/SP"),
                ("servico", "Coloração"),
                ("profissional", "Ana Lima"),
                ("valor", "R$ 280,00"),
            ] {
                v.insert(k, val.to_owned());
            }
            v.insert("salao", salon);
            v.insert("cnpj", dom::fmt_doc(&doc));
            v.insert("endereco_salao", addr);
            v.insert("cidade", city);
            v.insert("data", dom::long_date(today(&mut ctx.tx).await?));
            v
        }
    };
    Ok(Json(Preview {
        missing: dom::missing_vars(&body, &v),
        text: dom::render(&body, &v),
    }))
}

// ---------------------------------------------------------------------------
// Fichas da cliente (AN-02)
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct FormItem {
    #[serde(flatten)]
    pub form: Form,
    /// Respostas que pedem atenção (só nas anamneses assinadas).
    pub alerts: Vec<String>,
}

fn tenant(tx: &TenantTx) -> Uuid {
    tx.tenant().into_uuid()
}

fn open_answers(state: &AppState, tx: &TenantTx, f: &Form) -> ApiResult<Option<Answers>> {
    match &f.answers_enc {
        Some(enc) => Ok(Some(state.sealer.open_json(
            tenant(tx),
            f.id,
            P_ANSWERS,
            enc,
        )?)),
        None => Ok(None),
    }
}

fn open_body(state: &AppState, tx: &TenantTx, f: &Form) -> ApiResult<Option<String>> {
    match &f.body_enc {
        Some(enc) => {
            let b = state.sealer.open(tenant(tx), f.id, P_BODY, enc)?;
            Ok(Some(String::from_utf8(b).map_err(|_| ApiError::Internal)?))
        }
        None => Ok(None),
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ClientForms {
    pub forms: Vec<FormItem>,
    /// Alertas das anamneses assinadas, do mais recente ao mais antigo, sem repetir.
    pub alerts: Vec<String>,
    /// Atendimentos da cliente para escolher ao gerar um documento.
    pub appointments: Vec<ApptSummary>,
}

#[utoipa::path(get, path = "/api/clients/{id}/forms", tag = "clients",
    responses((status = 200, body = ClientForms)))]
pub async fn client_forms(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<ClientForms>> {
    ctx.require(Module::Clients, Action::Access)?;
    super::clients::load_visible(&mut ctx, id).await?;
    let list = repo::forms(&mut ctx.tx, Some(id), None).await?;
    let mut forms = Vec::with_capacity(list.len());
    let mut all = Vec::new();
    for f in list {
        let alerts = if f.status == "signed" && f.alert_count > 0 {
            let a = open_answers(&ctx.state, &ctx.tx, &f)?.unwrap_or_default();
            dom::alerts(&f.fields.0, &a)
        } else {
            Vec::new()
        };
        for a in &alerts {
            if !all.contains(a) {
                all.push(a.clone());
            }
        }
        forms.push(FormItem { form: f, alerts });
    }
    let appointments = repo::appointments(&mut ctx.tx, id, None).await?;
    Ok(Json(ClientForms {
        forms,
        alerts: all,
        appointments,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFormInput {
    pub template_id: Uuid,
    pub appointment_id: Option<Uuid>,
    /// Enviar o link por WhatsApp agora.
    #[serde(default)]
    pub send: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FormLink {
    pub form: Form,
    pub url: String,
    pub queued: bool,
    /// Variáveis do documento que ficaram em branco.
    pub missing: Vec<&'static str>,
}

async fn new_link(
    ctx: &mut Ctx,
    f: &Form,
    client: &clients_repo::Client,
    send: bool,
) -> ApiResult<(String, bool)> {
    let token = crate::auth::new_token()?;
    let expires = OffsetDateTime::now_utc() + Duration::days(LINK_DAYS);
    agenda_repo::create_public_token(
        &mut ctx.tx,
        &hex::encode(crate::auth::token_hash(&token)),
        repo::TOKEN_KIND,
        f.id,
        expires,
    )
    .await?;
    let url = format!("https://{}/ficha/{token}", ctx.state.config.public_domain);
    let queued = if send {
        let Some(phone) = client.phone.as_deref() else {
            return Err(ApiError::rule(
                "A cliente não tem celular cadastrado. Abra a ficha no tablet do salão.",
            ));
        };
        let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
        let first = client.full_name.split_whitespace().next().unwrap_or("");
        let what = if f.kind == "anamnesis" {
            "preencher e assinar a ficha"
        } else {
            "ler e assinar o documento"
        };
        let body = format!(
            "Oi, {first}! O {salon} pede para você {what} \"{}\" antes do atendimento. Leva poucos minutos (link vale por {LINK_DAYS} dias): {url}",
            f.title
        );
        agenda_repo::enqueue_message(
            &mut ctx.tx,
            "whatsapp",
            phone,
            Some(client.id),
            "client_form",
            &body,
            Some(("client", client.id)),
        )
        .await?;
        repo::mark_sent(&mut ctx.tx, f.id, Some(ctx.user.id.into_uuid())).await?;
        true
    } else {
        false
    };
    Ok((url, queued))
}

#[utoipa::path(post, path = "/api/clients/{id}/forms", tag = "clients", request_body = NewFormInput,
    responses((status = 201, body = FormLink)))]
pub async fn create_form(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<NewFormInput>,
) -> ApiResult<(StatusCode, Json<FormLink>)> {
    ctx.require(Module::Clients, Action::Edit)?;
    let client = super::clients::load_visible(&mut ctx, id).await?;
    if client.anonymized_at.is_some() {
        return Err(ApiError::rule("Cliente anonimizada não recebe fichas."));
    }
    let t = repo::template(&mut ctx.tx, i.template_id)
        .await?
        .ok_or_else(|| ApiError::invalid("template_id", "Modelo não encontrado."))?;
    if !t.active {
        return Err(ApiError::invalid(
            "template_id",
            "Este modelo está arquivado.",
        ));
    }
    let appt = match i.appointment_id {
        Some(a) => Some(
            repo::appointments(&mut ctx.tx, id, Some(a))
                .await?
                .pop()
                .ok_or_else(|| {
                    ApiError::invalid(
                        "appointment_id",
                        "Atendimento não encontrado para esta cliente.",
                    )
                })?,
        ),
        None => None,
    };
    let form_id = Uuid::now_v7();
    let (body_enc, missing) = if t.kind == "document" {
        let v = vars(&mut ctx.tx, &client, appt.as_ref()).await?;
        let text = dom::render(&t.body, &v);
        (
            Some(
                ctx.state
                    .sealer
                    .seal(tenant(&ctx.tx), form_id, P_BODY, text.as_bytes())?,
            ),
            dom::missing_vars(&t.body, &v),
        )
    } else {
        (None, Vec::new())
    };
    repo::insert_form(
        &mut ctx.tx,
        &NewForm {
            id: form_id,
            client: id,
            template: t.id,
            kind: &t.kind,
            title: &t.name,
            fields: &t.fields.0,
            body_enc: body_enc.as_deref(),
            appointment: appt.as_ref().map(|a| a.id),
            by: Some(ctx.user.id.into_uuid()),
        },
    )
    .await?;
    let f = repo::form(&mut ctx.tx, form_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let (url, queued) = new_link(&mut ctx, &f, &client, i.send).await?;
    ctx.audit(
        "client_form.created",
        "client",
        Some(id),
        NONE,
        Some(&serde_json::json!({"form": form_id, "template": t.id, "title": t.name, "queued": queued})),
    )
    .await?;
    let f = repo::form(&mut ctx.tx, form_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(FormLink {
            form: f,
            url,
            queued,
            missing,
        }),
    ))
}

async fn load_form(ctx: &mut Ctx, id: Uuid) -> ApiResult<(Form, clients_repo::Client)> {
    let f = repo::form(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let client = super::clients::load_visible(ctx, f.client_id).await?;
    Ok((f, client))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QaLine {
    pub id: String,
    #[schema(value_type = String)]
    pub kind: FieldKind,
    pub label: String,
    pub help: String,
    pub answer: String,
    pub alert: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FormDetail {
    pub form: Form,
    /// Anamnese: perguntas e respostas lado a lado.
    pub lines: Vec<QaLine>,
    /// Documento: o texto preenchido.
    pub body: Option<String>,
    pub alerts: Vec<String>,
}

fn lines(fields: &[Field], answers: Option<&Answers>) -> Vec<QaLine> {
    fields
        .iter()
        .map(|f| {
            let a = answers.and_then(|m| m.get(&f.id));
            let alert = f.alert
                && a.is_some_and(|a| {
                    (f.kind == FieldKind::YesNo && a.yes == Some(true))
                        || (f.kind == FieldKind::Choice && !a.choices.is_empty())
                });
            QaLine {
                id: f.id.clone(),
                kind: f.kind,
                label: f.label.clone(),
                help: f.help.clone(),
                answer: if answers.is_some() {
                    dom::answer_text(f, a)
                } else {
                    String::new()
                },
                alert,
            }
        })
        .collect()
}

fn detail(state: &AppState, tx: &TenantTx, f: Form) -> ApiResult<FormDetail> {
    let answers = open_answers(state, tx, &f)?;
    let body = open_body(state, tx, &f)?;
    let alerts = answers
        .as_ref()
        .map(|a| dom::alerts(&f.fields.0, a))
        .unwrap_or_default();
    Ok(FormDetail {
        lines: lines(&f.fields.0, answers.as_ref()),
        body,
        alerts,
        form: f,
    })
}

/// Abre a ficha com as respostas (leitura de dado sensível: vai para a auditoria).
#[utoipa::path(get, path = "/api/client-forms/{id}", tag = "clients",
    responses((status = 200, body = FormDetail)))]
pub async fn get_form(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Json<FormDetail>> {
    ctx.require(Module::Clients, Action::Access)?;
    let (f, client) = load_form(&mut ctx, id).await?;
    let d = detail(&ctx.state, &ctx.tx, f)?;
    if d.form.status == "signed" {
        ctx.audit(
            "client_form.viewed",
            "client",
            Some(client.id),
            NONE,
            Some(&serde_json::json!({"form": id})),
        )
        .await?;
    }
    ctx.commit().await?;
    Ok(Json(d))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkInput {
    #[serde(default)]
    pub send: bool,
}

#[utoipa::path(post, path = "/api/client-forms/{id}/link", tag = "clients", request_body = LinkInput,
    responses((status = 200, body = FormLink)))]
pub async fn link(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<LinkInput>,
) -> ApiResult<Json<FormLink>> {
    ctx.require(Module::Clients, Action::Edit)?;
    let (f, client) = load_form(&mut ctx, id).await?;
    if f.status != "pending" {
        return Err(ApiError::rule("Esta ficha já foi assinada ou cancelada."));
    }
    let (url, queued) = new_link(&mut ctx, &f, &client, i.send).await?;
    ctx.audit(
        "client_form.link",
        "client",
        Some(client.id),
        NONE,
        Some(&serde_json::json!({"form": id, "queued": queued})),
    )
    .await?;
    let f = repo::form(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(FormLink {
        form: f,
        url,
        queued,
        missing: Vec::new(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CancelInput {
    pub reason: String,
}

#[utoipa::path(post, path = "/api/client-forms/{id}/cancel", tag = "clients", request_body = CancelInput,
    responses((status = 200, body = Form)))]
pub async fn cancel(
    mut ctx: Ctx,
    Path(id): Path<Uuid>,
    Json(i): Json<CancelInput>,
) -> ApiResult<Json<Form>> {
    ctx.require(Module::Clients, Action::Edit)?;
    let (f, client) = load_form(&mut ctx, id).await?;
    let reason = i.reason.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(3..=200).contains(&reason.chars().count()) {
        return Err(ApiError::invalid(
            "reason",
            "Explique o motivo (3 a 200 letras).",
        ));
    }
    repo::lock(&mut ctx.tx, id).await?;
    if !repo::cancel(&mut ctx.tx, id, &reason, Some(ctx.user.id.into_uuid())).await? {
        return Err(ApiError::rule(if f.status == "signed" {
            "Ficha assinada não pode ser cancelada: ela é a prova do que a cliente respondeu."
        } else {
            "Esta ficha já foi cancelada."
        }));
    }
    ctx.audit(
        "client_form.cancelled",
        "client",
        Some(client.id),
        NONE,
        Some(&serde_json::json!({"form": id, "reason": reason})),
    )
    .await?;
    let f = repo::form(&mut ctx.tx, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    ctx.commit().await?;
    Ok(Json(f))
}

// ---------------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------------

fn pdf_bytes(salon: &str, d: &FormDetail, signed_text: &str) -> Vec<u8> {
    let f = &d.form;
    let footer = match &f.content_hash {
        Some(h) => format!("{salon} · {} · código {}", f.title, &h[..16.min(h.len())]),
        None => format!("{salon} · {} · não assinado", f.title),
    };
    let mut p = Pdf::new(&footer);
    p.note(salon);
    p.title(&f.title);
    p.note(&format!("Cliente: {}", f.client_name));
    p.rule();
    if let Some(body) = &d.body {
        p.paragraph(body, 10.5, false);
    } else {
        for l in &d.lines {
            if l.kind == FieldKind::Section {
                p.gap(4.0);
                p.paragraph(&l.label, 12.0, true);
                if !l.help.is_empty() {
                    p.note(&l.help);
                }
                p.gap(2.0);
            } else {
                p.qa(
                    &l.label,
                    if l.answer.is_empty() {
                        "—"
                    } else {
                        &l.answer
                    },
                    l.alert,
                );
            }
        }
    }
    p.gap(12.0);
    match (&f.signature_svg, &f.signed_at) {
        (Some(svg), Some(_)) => {
            p.signature(
                svg,
                &format!(
                    "Assinado por {} em {signed_text}{}",
                    f.signer_name.as_deref().unwrap_or(""),
                    f.ip.as_deref()
                        .map(|ip| format!(" · rede {ip}"))
                        .unwrap_or_default()
                ),
            );
            if let Some(h) = &f.content_hash {
                p.note(&format!("Código do documento (SHA-256): {h}"));
            }
        }
        _ => p.note("Ainda não assinado."),
    }
    p.finish()
}

fn pdf_response(name: &str, bytes: Vec<u8>) -> Response {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    (
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{safe}.pdf\""),
            ),
        ],
        bytes,
    )
        .into_response()
}

#[utoipa::path(get, path = "/api/client-forms/{id}/pdf", tag = "clients",
    responses((status = 200, content_type = "application/pdf")))]
pub async fn pdf(mut ctx: Ctx, Path(id): Path<Uuid>) -> ApiResult<Response> {
    ctx.require(Module::Clients, Action::Access)?;
    let (f, client) = load_form(&mut ctx, id).await?;
    if f.erased_at.is_some() {
        return Err(ApiError::rule(
            "O conteúdo desta ficha foi apagado na anonimização.",
        ));
    }
    let salon = agenda_repo::salon_name(&mut ctx.tx).await?;
    let when = match f.signed_at {
        Some(at) => repo::local_text(&mut ctx.tx, at).await?,
        None => String::new(),
    };
    let d = detail(&ctx.state, &ctx.tx, f)?;
    ctx.audit(
        "client_form.pdf",
        "client",
        Some(client.id),
        NONE,
        Some(&serde_json::json!({"form": id})),
    )
    .await?;
    ctx.commit().await?;
    Ok(pdf_response(
        &format!("ficha-{}", &id.to_string()[..8]),
        pdf_bytes(&salon, &d, &when),
    ))
}

// ---------------------------------------------------------------------------
// Link público: a cliente preenche e assina (AN-02)
// ---------------------------------------------------------------------------

async fn public_tx(state: &AppState, token: &str) -> ApiResult<(TenantTx, Uuid, String)> {
    let hash = hex::encode(crate::auth::token_hash(token));
    let (tenant, id) = agenda_repo::resolve_public_token(&state.pool, &hash, repo::TOKEN_KIND)
        .await?
        .ok_or(ApiError::NotFound)?;
    let tx = TenantTx::begin(&state.pool, tenant.into()).await?;
    Ok((tx, id, hash))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicForm {
    pub salon: String,
    pub title: String,
    pub kind: String,
    pub client_name: String,
    pub status: String,
    #[schema(value_type = Vec<Object>)]
    pub fields: Vec<Field>,
    pub body: Option<String>,
    /// Depois de assinada: respostas em texto para conferir.
    pub lines: Vec<QaLine>,
    pub signer_name: Option<String>,
    pub signature: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub signed_at: Option<OffsetDateTime>,
    pub content_hash: Option<String>,
}

fn public_view(state: &AppState, tx: &TenantTx, salon: String, f: Form) -> ApiResult<PublicForm> {
    let d = detail(state, tx, f)?;
    let signed = d.form.status == "signed";
    Ok(PublicForm {
        salon,
        title: d.form.title.clone(),
        kind: d.form.kind.clone(),
        client_name: d.form.client_name.clone(),
        status: d.form.status.clone(),
        fields: d.form.fields.0.clone(),
        body: d.body,
        lines: if signed { d.lines } else { Vec::new() },
        signer_name: d.form.signer_name.clone(),
        signature: d.form.signature_svg.clone(),
        signed_at: d.form.signed_at,
        content_hash: d.form.content_hash.clone(),
    })
}

#[utoipa::path(get, path = "/api/public/client-form/{token}", tag = "public",
    responses((status = 200, body = PublicForm), (status = 404)))]
pub async fn public_get(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<PublicForm>> {
    let (mut tx, id, _) = public_tx(&state, &token).await?;
    let f = repo::form(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
    if f.erased_at.is_some() || f.status == "cancelled" {
        return Err(ApiError::NotFound);
    }
    let salon = agenda_repo::salon_name(&mut tx).await?;
    let v = public_view(&state, &tx, salon, f)?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PublicSignInput {
    #[serde(default)]
    #[schema(value_type = Object)]
    pub answers: Answers,
    #[serde(flatten)]
    pub sign: SignInput,
}

#[utoipa::path(post, path = "/api/public/client-form/{token}/sign", tag = "public", request_body = PublicSignInput,
    responses((status = 200, body = PublicForm), (status = 400), (status = 404)))]
pub async fn public_sign(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(i): Json<PublicSignInput>,
) -> ApiResult<Json<PublicForm>> {
    let (mut tx, id, _) = public_tx(&state, &token).await?;
    repo::lock(&mut tx, id).await?;
    let f = repo::form(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
    if f.status != "pending" || f.erased_at.is_some() {
        return Err(ApiError::rule("Esta ficha já foi assinada ou cancelada."));
    }
    let (name, signature) = check_signature(&i.sign)?;
    let today = today(&mut tx).await?;
    let t = tenant(&tx);
    let (answers_enc, alert_count, content) = if f.kind == "anamnesis" {
        let answers = dom::check_answers(&f.fields.0, &i.answers, today)
            .map_err(|e| ApiError::invalid("answers", e.message))?;
        let alerts = dom::alerts(&f.fields.0, &answers);
        let content =
            serde_json::to_string(&serde_json::json!({"fields": f.fields.0, "answers": answers}))
                .map_err(|_| ApiError::Internal)?;
        let enc = state.sealer.seal_json(t, id, P_ANSWERS, &answers)?;
        (
            Some(enc),
            i32::try_from(alerts.len()).unwrap_or(i32::MAX),
            content,
        )
    } else {
        let body = open_body(&state, &tx, &f)?.unwrap_or_default();
        (None, 0, body)
    };
    let content_hash = hex::encode(Sha256::digest(
        format!("{content}\n{name}\n{signature}").as_bytes(),
    ));
    let (ip, agent) = client_meta(&headers);
    let ok = repo::sign(
        &mut tx,
        id,
        &Signed {
            answers_enc: answers_enc.as_deref(),
            alert_count,
            hash: &content_hash,
            name: &name,
            svg: &signature,
            ip: ip.as_deref(),
            agent: agent.as_deref(),
        },
    )
    .await?;
    if !ok {
        return Err(ApiError::rule("Esta ficha já foi assinada ou cancelada."));
    }
    if f.kind == "anamnesis" {
        clients_repo::record_consent(&mut tx, f.client_id, "health_data", true, "signature", None)
            .await?;
    }
    // O link continua abrindo até expirar, só para a cliente conferir e baixar o PDF.
    mayas_db::repo::audit::log(
        &mut tx,
        None,
        "client_form.signed",
        "client",
        Some(f.client_id),
        NONE,
        Some(&serde_json::json!({"form": id, "title": f.title, "hash": content_hash, "alerts": alert_count})),
    )
    .await?;
    let f = repo::form(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
    let salon = agenda_repo::salon_name(&mut tx).await?;
    let v = public_view(&state, &tx, salon, f)?;
    tx.commit().await?;
    Ok(Json(v))
}

#[utoipa::path(get, path = "/api/public/client-form/{token}/pdf", tag = "public",
    responses((status = 200, content_type = "application/pdf"), (status = 404)))]
pub async fn public_pdf(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let (mut tx, id, _) = public_tx(&state, &token).await?;
    let f = repo::form(&mut tx, id).await?.ok_or(ApiError::NotFound)?;
    if f.erased_at.is_some() || f.status == "cancelled" {
        return Err(ApiError::NotFound);
    }
    let salon = agenda_repo::salon_name(&mut tx).await?;
    let when = match f.signed_at {
        Some(at) => repo::local_text(&mut tx, at).await?,
        None => String::new(),
    };
    let d = detail(&state, &tx, f)?;
    tx.commit().await?;
    Ok(pdf_response("ficha", pdf_bytes(&salon, &d, &when)))
}
