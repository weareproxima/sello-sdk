use futures_util::StreamExt;
use sello_sdk::chat::{Client, Event, Question, Rating};
use sello_sdk::Error;
use serde::Deserialize;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Deserialize)]
struct Fixtures {
    answer: String,
    fail: String,
    answer_text: String,
    answer_fragments: Vec<String>,
    fail_message: String,
}

fn fixtures() -> Fixtures {
    serde_json::from_str(include_str!("../../testdata/chat.json")).unwrap()
}

fn sse(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "text/event-stream")
        .set_body_string(body)
}

fn client(server: &MockServer, key: &str) -> Client {
    Client::builder()
        .api_key(key)
        .base_url(server.uri())
        .build()
}

fn question(text: &str, jurisdiction: Option<&str>) -> Question {
    Question {
        question: text.into(),
        jurisdiction: jurisdiction.map(Into::into),
        ..Default::default()
    }
}

#[tokio::test]
async fn an_answer_whole() {
    let f = fixtures();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/questions"))
        .respond_with(sse(&f.answer))
        .mount(&server)
        .await;
    let answer = client(&server, "sello_key")
        .ask(&question("¿Por qué me rechazaron este e-CF?", Some("DO")))
        .await
        .unwrap();
    assert_eq!(answer.text, f.answer_text);
    assert_eq!(
        answer.fragments.keys().cloned().collect::<Vec<_>>(),
        f.answer_fragments
    );
    assert_eq!(answer.id, answer.question.id);
    assert!(answer.validation.is_some() && answer.citations.is_some() && answer.metrics.is_some());
    let req = &server.received_requests().await.unwrap()[0];
    assert_eq!(req.headers["accept"], "text/event-stream");
    assert_eq!(req.headers["authorization"], "Bearer sello_key");
    let sent: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
    assert_eq!(
        sent,
        serde_json::json!({ "question": "¿Por qué me rechazaron este e-CF?", "jurisdiction": "DO" })
    );
}

#[tokio::test]
async fn its_events_as_they_come() {
    let f = fixtures();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/questions"))
        .respond_with(sse(&f.answer))
        .mount(&server)
        .await;
    let mut events = client(&server, "")
        .stream(&question("x", None))
        .await
        .unwrap();
    let mut names = Vec::new();
    while let Some(e) = events.next().await {
        names.push(match e.unwrap() {
            Event::Question(_) => "question",
            Event::Validation(_) => "validation",
            Event::Fragments(_) => "fragments",
            Event::Token(t) => {
                assert_eq!(t, f.answer_text);
                "token"
            }
            Event::Metrics(_) => "metrics",
            Event::Related(_) => "related",
            Event::Citations(_) => "citations",
            Event::Done => "done",
            _ => "unknown",
        });
    }
    assert_eq!(
        names,
        [
            "question",
            "validation",
            "fragments",
            "token",
            "metrics",
            "citations",
            "done"
        ]
    );
}

#[tokio::test]
async fn an_answer_that_fails() {
    let f = fixtures();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/questions"))
        .respond_with(sse(&f.fail))
        .mount(&server)
        .await;
    match client(&server, "").ask(&question("x", None)).await {
        Err(Error::ChatAnswer(m)) => assert_eq!(m, f.fail_message),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_quota_retried_and_then_refused() {
    let f = fixtures();
    let server = MockServer::start().await;
    let quota = || {
        ResponseTemplate::new(429)
            .insert_header("retry-after", "0")
            .set_body_json(serde_json::json!({
                "type": "https://sello.tax/problems/quota-exceeded",
                "title": "Too Many Requests",
                "status": 429,
            }))
    };
    Mock::given(method("POST"))
        .and(path("/questions"))
        .respond_with(quota())
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/questions"))
        .respond_with(sse(&f.answer))
        .mount(&server)
        .await;
    let chat = client(&server, "sello_key");
    assert_eq!(
        chat.ask(&question("x", None)).await.unwrap().text,
        f.answer_text
    );

    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/questions"))
        .respond_with(quota())
        .mount(&server)
        .await;
    let err = chat.ask(&question("x", None)).await.unwrap_err();
    assert!(
        err.is_problem("https://sello.tax/problems/quota-exceeded"),
        "{err:?}"
    );
    assert_eq!(err.api().unwrap().status, 429);
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn a_visitor_the_configuration_suggestions_and_a_rating() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jurisdictions": [],
            "default_jurisdiction": "sv",
            "max_question_length": 4000,
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/documents/sv-mh%2Fx/suggestions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "slug": "sv-mh/x",
            "title": "X",
            "questions": ["¿De qué trata este documento?"],
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/ratings"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let visitor = client(&server, "");
    assert!(visitor
        .configuration()
        .await
        .unwrap()
        .jurisdictions
        .is_empty());
    assert_eq!(
        visitor
            .suggestions("sv-mh/x")
            .await
            .unwrap()
            .questions
            .len(),
        1
    );
    visitor
        .rate(&Rating {
            id: Some("Q1".into()),
            question: "x".into(),
            helpful: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let received = server.received_requests().await.unwrap();
    assert!(received
        .iter()
        .all(|r| !r.headers.contains_key("authorization")));
    let rated: serde_json::Value = serde_json::from_slice(&received[2].body).unwrap();
    assert_eq!(
        rated,
        serde_json::json!({ "id": "Q1", "question": "x", "helpful": true })
    );
}
