use std::time::Duration;

use futures_util::TryStreamExt;
use sello_sdk::{
    problem_types, BatchDocument, CancelDocument, Client, CreateDocument, CreateDocumentBatch,
    CreateIntegration, DocumentStatus, DocumentsListParams, Environment, Error, IntegrationType,
    UpdateIntegration, UpdateIntegrationStorage,
};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const KEY: &str = "sello_test_0123456789abcdefghijklmnopqrstuvwxyzABCDEFG";

fn issuer() -> Value {
    json!({"id": "01M4ZPXYG01S1D9JQ8GS4GHR5R", "country": "SV", "tax_id": "06140101001234", "name": "Ejemplo",
        "establishments": [], "credentials": {"test": true, "prod": false}, "state": "TESTING", "environments": [], "logo_supported": true,
        "created_at": "2026-12-01T00:00:00.000Z", "modified_at": "2026-12-01T00:00:00.000Z"})
}

fn doc(status: &str, id: &str) -> Value {
    json!({"id": id, "country": "SV", "environment": "TEST", "issuer_id": "01M4ZPXYG01S1D9JQ8GS4GHR5R", "type": "01",
        "status": status, "identifiers": [], "warnings": [], "artifact_sha256": "35eb",
        "created_at": "2026-12-17T15:04:05.000Z", "modified_at": "2026-12-17T15:04:05.000Z"})
}

fn problem(status: u16, r#type: &str) -> ResponseTemplate {
    ResponseTemplate::new(status)
        .insert_header("content-type", "application/problem+json")
        .set_body_json(json!({"type": r#type, "title": "Error", "status": status}))
}

/// Answers with each response in turn; the last one repeats.
struct Seq(std::sync::Mutex<Vec<ResponseTemplate>>);
impl Respond for Seq {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        let mut v = self.0.lock().unwrap();
        if v.len() > 1 {
            v.remove(0)
        } else {
            v[0].clone()
        }
    }
}
fn seq(v: Vec<ResponseTemplate>) -> Seq {
    Seq(std::sync::Mutex::new(v))
}

async fn setup() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::builder()
        .api_key(KEY)
        .base_url(server.uri())
        .build()
        .unwrap();
    (server, client)
}

fn header(r: &Request, name: &str) -> Option<String> {
    r.headers.get(name).map(|v| v.to_str().unwrap().to_string())
}

#[tokio::test]
async fn the_key_and_the_environment() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/issuers/self"))
        .respond_with(ResponseTemplate::new(200).set_body_json(issuer()))
        .mount(&server)
        .await;
    client
        .organization()
        .retrieve_issuer()
        .flow_id("flow-1")
        .await
        .unwrap();
    let r = &server.received_requests().await.unwrap()[0];
    assert_eq!(header(r, "authorization").unwrap(), format!("Bearer {KEY}"));
    assert!(header(r, "user-agent")
        .unwrap()
        .starts_with("sello-sdk-rust/"));
    assert_eq!(header(r, "x-flow-id").as_deref(), Some("flow-1"));
    assert_eq!(client.environment(), Some(Environment::Test));
    assert_eq!(
        sello_sdk::environment_of("sello_prod_x"),
        Some(Environment::Production)
    );
    assert!(
        matches!(Client::builder().api_key("").build(), Err(Error::Config(_)))
            || std::env::var("SELLO_API_KEY").is_ok()
    );
}

#[tokio::test]
async fn emitting_completes_the_issuer_once() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/issuers/self"))
        .respond_with(ResponseTemplate::new(200).set_body_json(issuer()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/documents"))
        .respond_with(ResponseTemplate::new(201).set_body_json(doc("ACCEPTED", "D")))
        .mount(&server)
        .await;
    let body = CreateDocument {
        content: json!({"a": 1}),
        ..Default::default()
    };
    client
        .documents()
        .create(&body)
        .wait(Duration::from_secs(5))
        .await
        .unwrap();
    client.documents().create(&body).await.unwrap();
    let received = server.received_requests().await.unwrap();
    assert_eq!(
        received
            .iter()
            .filter(|r| r.url.path() == "/issuers/self")
            .count(),
        1
    );
    let posts: Vec<_> = received
        .iter()
        .filter(|r| r.method.as_str() == "POST")
        .collect();
    let sent: Value = serde_json::from_slice(&posts[0].body).unwrap();
    assert_eq!(
        sent,
        json!({"content": {"a": 1}, "country": "SV", "issuer_id": "01M4ZPXYG01S1D9JQ8GS4GHR5R"})
    );
    assert_eq!(header(posts[0], "prefer").as_deref(), Some("wait=5"));
    assert_eq!(header(posts[1], "prefer"), None);
    let (k0, k1) = (
        header(posts[0], "idempotency-key").unwrap(),
        header(posts[1], "idempotency-key").unwrap(),
    );
    assert_eq!(uuid_version(&k0), Some(4));
    assert_ne!(k0, k1);
}

fn uuid_version(s: &str) -> Option<usize> {
    let parts: Vec<_> = s.split('-').collect();
    (parts.len() == 5 && parts[2].len() == 4)
        .then(|| parts[2][..1].parse().ok())
        .flatten()
}

#[tokio::test]
async fn a_503_is_retried_with_the_same_key() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .and(path("/documents"))
        .respond_with(seq(vec![
            problem(503, "about:blank").insert_header("retry-after", "0"),
            ResponseTemplate::new(201).set_body_json(doc("ACCEPTED", "D")),
        ]))
        .mount(&server)
        .await;
    let body = CreateDocument {
        country: Some("SV".into()),
        issuer_id: Some("X".into()),
        content: json!({}),
        ..Default::default()
    };
    let d = client
        .documents()
        .create(&body)
        .idempotency_key("mine")
        .await
        .unwrap();
    assert_eq!(d.status, DocumentStatus::Accepted);
    let keys: Vec<_> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| header(r, "idempotency-key").unwrap())
        .collect();
    assert_eq!(keys, ["mine", "mine"]);
}

#[tokio::test]
async fn a_batch_is_completed() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/issuers/self"))
        .respond_with(ResponseTemplate::new(200).set_body_json(issuer()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/document-batches"))
        .respond_with(ResponseTemplate::new(207).set_body_json(json!({"id": "B", "items": []})))
        .mount(&server)
        .await;
    let body = CreateDocumentBatch {
        documents: vec![
            BatchDocument {
                content: json!({}),
                ..Default::default()
            },
            BatchDocument {
                content: json!({}),
                idempotency_key: Some("k2".into()),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    client.document_batches().create(&body).await.unwrap();
    let sent: Value = serde_json::from_slice(
        &server
            .received_requests()
            .await
            .unwrap()
            .last()
            .unwrap()
            .body,
    )
    .unwrap();
    assert_eq!(sent["country"], "SV");
    assert_eq!(
        sent["documents"][0]["issuer_id"],
        "01M4ZPXYG01S1D9JQ8GS4GHR5R"
    );
    assert_eq!(
        uuid_version(sent["documents"][0]["idempotency_key"].as_str().unwrap()),
        Some(4)
    );
    assert_eq!(sent["documents"][1]["idempotency_key"], "k2");
}

#[tokio::test]
async fn wait_for() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/documents/D"))
        .respond_with(seq(vec![
            ResponseTemplate::new(200).set_body_json(doc("QUEUED", "D")),
            ResponseTemplate::new(200).set_body_json(doc("ACCEPTED", "D")),
        ]))
        .mount(&server)
        .await;
    assert_eq!(
        client
            .documents()
            .wait_for("D", Duration::from_secs(5))
            .await
            .unwrap()
            .status,
        DocumentStatus::Accepted
    );
    Mock::given(method("GET"))
        .and(path("/documents/Q"))
        .respond_with(ResponseTemplate::new(200).set_body_json(doc("QUEUED", "Q")))
        .mount(&server)
        .await;
    match client
        .documents()
        .wait_for("Q", Duration::from_millis(50))
        .await
    {
        Err(Error::WaitTimeout(d)) => assert_eq!(d.id, "Q"),
        other => panic!("got {other:?}"),
    }
}

#[tokio::test]
async fn a_problem() {
    let (server, client) = setup().await;
    Mock::given(method("POST")).and(path("/documents"))
        .respond_with(ResponseTemplate::new(400).insert_header("x-flow-id", "flow-9").set_body_json(json!({
            "type": problem_types::INVALID_DOCUMENT, "title": "Bad Request", "status": 400, "detail": "El documento tiene errores.",
            "findings": [{"field": "resumen", "severity": "ERROR", "message": "Falta.", "source": "SCHEMA"}]
        })))
        .mount(&server).await;
    let body = CreateDocument {
        country: Some("SV".into()),
        issuer_id: Some("X".into()),
        ..Default::default()
    };
    let err = client.documents().create(&body).await.unwrap_err();
    assert!(err.is_problem(problem_types::INVALID_DOCUMENT));
    let api = err.api().unwrap();
    assert_eq!((api.status, api.flow_id.as_deref()), (400, Some("flow-9")));
    assert_eq!(api.problem.findings.as_ref().unwrap()[0].field, "resumen");
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn what_isnt_retried() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .and(path("/documents/D/cancellations"))
        .respond_with(problem(409, problem_types::DOCUMENT_NOT_CANCELLABLE))
        .mount(&server)
        .await;
    let err = client
        .documents()
        .cancel(
            "D",
            &CancelDocument {
                reason: "x".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(err.is_problem(problem_types::DOCUMENT_NOT_CANCELLABLE));
    Mock::given(method("POST"))
        .and(path("/integrations"))
        .respond_with(problem(500, "about:blank"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let integration = CreateIntegration {
        r#type: IntegrationType::Webhook,
        environment: None,
        webhook: None,
        storage: None,
    };
    assert_eq!(
        client
            .integrations()
            .create(&integration)
            .await
            .unwrap_err()
            .api()
            .unwrap()
            .status,
        500
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
    Mock::given(method("GET"))
        .and(path("/integrations/I"))
        .respond_with(problem(500, "about:blank"))
        .mount(&server)
        .await;
    assert!(client
        .integrations()
        .retrieve("I")
        .max_retries(1)
        .await
        .is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
    Mock::given(method("POST"))
        .and(path("/integrations"))
        .respond_with(problem(429, "about:blank").insert_header("retry-after", "3600"))
        .mount(&server)
        .await;
    assert_eq!(
        client
            .integrations()
            .create(&integration)
            .await
            .unwrap_err()
            .api()
            .unwrap()
            .status,
        429
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 5);
    Mock::given(method("GET"))
        .and(path("/issuers/self"))
        .respond_with(ResponseTemplate::new(502).set_body_string("<html>bad gateway</html>"))
        .mount(&server)
        .await;
    let api = client
        .organization()
        .retrieve_issuer()
        .max_retries(0)
        .await
        .unwrap_err();
    assert_eq!(
        (
            api.api().unwrap().status,
            api.api().unwrap().problem.r#type.as_str()
        ),
        (502, "about:blank")
    );
}

#[tokio::test]
async fn pages_and_files() {
    let (server, client) = setup().await;
    Mock::given(method("GET"))
        .and(path("/documents"))
        .respond_with(seq(vec![
            ResponseTemplate::new(200).set_body_json(
                json!({"items": [doc("ACCEPTED", "A"), doc("ACCEPTED", "B")], "next": "c2"}),
            ),
            ResponseTemplate::new(200).set_body_json(json!({"items": [doc("REJECTED", "C")]})),
        ]))
        .mount(&server)
        .await;
    let params = DocumentsListParams {
        status: Some(vec![DocumentStatus::Accepted, DocumentStatus::Rejected]),
        limit: Some(2),
        ..Default::default()
    };
    let docs: Vec<_> = client
        .documents()
        .list(params)
        .into_stream()
        .try_collect()
        .await
        .unwrap();
    assert_eq!(
        docs.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["A", "B", "C"]
    );
    let r = server.received_requests().await.unwrap();
    let query = |i: usize, k: &str| {
        r[i].url
            .query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
    };
    assert_eq!(query(0, "status").as_deref(), Some("ACCEPTED,REJECTED"));
    assert_eq!(query(0, "cursor"), None);
    assert_eq!(
        (query(1, "cursor").as_deref(), query(1, "limit").as_deref()),
        (Some("c2"), Some("2"))
    );

    Mock::given(method("GET"))
        .and(path("/documents/D"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/pdf")
                .insert_header("content-disposition", "attachment; filename=\"DTE-01.pdf\"")
                .set_body_bytes(b"%PDF".to_vec()),
        )
        .mount(&server)
        .await;
    let pdf = client.documents().retrieve_pdf("D").await.unwrap();
    assert_eq!(
        header(
            server.received_requests().await.unwrap().last().unwrap(),
            "accept"
        )
        .as_deref(),
        Some("application/pdf")
    );
    assert_eq!(
        (
            pdf.content_type.as_str(),
            pdf.filename.as_deref(),
            pdf.text().as_str()
        ),
        ("application/pdf", Some("DTE-01.pdf"), "%PDF")
    );
    Mock::given(method("GET"))
        .and(path("/documents/a%2Fb/fiscal-file"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"firmaElectronica": "x"})))
        .mount(&server)
        .await;
    let f: Value = client
        .documents()
        .retrieve_fiscal_file("a/b")
        .await
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(f["firmaElectronica"], "x");
    Mock::given(method("DELETE"))
        .and(path("/integrations/I"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    client.integrations().delete("I").await.unwrap();
}

#[test]
fn a_null_member() {
    let patch = UpdateIntegration {
        storage: Some(UpdateIntegrationStorage {
            bucket: Some("b".into()),
            prefix: Some(None),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(
        serde_json::to_string(&patch).unwrap(),
        r#"{"storage":{"bucket":"b","prefix":null}}"#
    );
    let left_out = UpdateIntegrationStorage::default();
    assert_eq!(serde_json::to_string(&left_out).unwrap(), "{}");
    let back: UpdateIntegrationStorage = serde_json::from_str(r#"{"prefix":null}"#).unwrap();
    assert_eq!(back.prefix, Some(None));
}
