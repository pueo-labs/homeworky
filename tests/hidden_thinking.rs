//! Models that think before they answer must not use up the output limit and hand back nothing.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use homeworky::routes::{
    ChatMessage, ChatRequest, ChatRole, LocalAdapterOptions, LocalOpenAiAdapter, ModelRequest,
    RouteAdapter,
};

const SPENT: &str = r#"{"model":"m","choices":[{"message":{"role":"assistant","content":"","reasoning":"Let me think"},"finish_reason":"length"}],"usage":{"prompt_tokens":10,"completion_tokens":100}}"#;
const ANSWER: &str = r#"{"model":"m","choices":[{"message":{"role":"assistant","content":"The answer."},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":5}}"#;

type Requests = Arc<Mutex<Vec<(String, String)>>>;

/// A local server. `show` is its reply to `/api/show`, and `chat` decides every other reply.
fn serve(
    show: Option<&'static str>,
    chat: impl Fn(&str) -> (u16, &'static str) + Send + 'static,
) -> (String, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Requests = Arc::default();
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0_u8; 4096];
            let (head, body) = loop {
                let n = stream.read(&mut chunk).unwrap();
                raw.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&raw).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    assert!(n > 0, "request ended early");
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if body.len() >= length {
                    break (head.to_owned(), body.to_owned());
                }
            };
            let path = head.split_whitespace().nth(1).unwrap().to_owned();
            let (status, reply) = match (path.as_str(), show) {
                ("/api/show", Some(show)) => (200, show),
                ("/api/show", None) => (404, "{}"),
                _ => chat(&body),
            };
            log.lock().unwrap().push((path, body));
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    (url, seen)
}

fn adapter(url: &str) -> LocalOpenAiAdapter {
    LocalOpenAiAdapter::from_url(url, Duration::from_secs(5)).unwrap()
}

fn request() -> ModelRequest {
    ModelRequest {
        system: "Write.".into(),
        user: "Question".into(),
        model: "m".into(),
        temperature: 0.2,
        max_tokens: Some(100),
        json_schema: None,
    }
}

fn chats(seen: &Requests) -> Vec<String> {
    let seen = seen.lock().unwrap();
    seen.iter()
        .filter(|(path, _)| path != "/api/show")
        .map(|(_, body)| body.clone())
        .collect()
}

fn thinks_unless_told(body: &str) -> (u16, &'static str) {
    if body.contains(r#""reasoning_effort":"none""#) {
        (200, ANSWER)
    } else {
        (200, SPENT)
    }
}

#[test]
fn a_model_that_thinks_by_default_is_told_not_to() {
    let show = r#"{"capabilities":["completion","tools","thinking"]}"#;
    let (url, seen) = serve(Some(show), thinks_unless_told);
    let local = adapter(&url);
    assert_eq!(local.call(&request()).unwrap().text, "The answer.");
    assert_eq!(local.clone().call(&request()).unwrap().text, "The answer.");
    assert_eq!(chats(&seen).len(), 2, "no request was wasted");
    let asked = seen.lock().unwrap();
    assert_eq!(asked.iter().filter(|(p, _)| p == "/api/show").count(), 1);
}

#[test]
fn a_model_that_does_not_think_gets_the_plain_request() {
    let (url, seen) = serve(Some(r#"{"capabilities":["completion"]}"#), |_| {
        (200, ANSWER)
    });
    adapter(&url).call(&request()).unwrap();
    assert!(!chats(&seen)[0].contains("reasoning_effort"));
}

#[test]
fn an_empty_reply_is_asked_again_with_more_room_and_remembered() {
    let (url, seen) = serve(None, thinks_unless_told);
    let local = adapter(&url);
    let reply = local.call(&request()).unwrap();
    assert_eq!(reply.text, "The answer.");
    assert_eq!(reply.completion_tokens, Some(105), "both requests count");
    let sent = chats(&seen);
    assert_eq!(sent.len(), 2);
    assert!(sent[1].contains(r#""max_tokens":400"#));
    assert!(sent[1].contains(r#""enable_thinking":false"#));

    local.call(&request()).unwrap();
    assert_eq!(
        chats(&seen).len(),
        3,
        "the next request starts without thinking"
    );
}

#[test]
fn an_agent_turn_that_says_nothing_is_asked_again() {
    let (url, seen) = serve(None, thinks_unless_told);
    let reply = adapter(&url)
        .call_chat(&ChatRequest {
            model: "m".into(),
            messages: vec![ChatMessage::text(ChatRole::User, "Question")],
            tools: Vec::new(),
            temperature: 0.2,
            max_tokens: Some(100),
        })
        .unwrap();
    assert_eq!(reply.content, "The answer.");
    assert_eq!(chats(&seen).len(), 2);
}

#[test]
fn a_server_that_refuses_the_second_request_keeps_the_first_reply() {
    let (url, _) = serve(None, |body| {
        if body.contains("chat_template_kwargs") {
            (400, r#"{"error":"unknown field"}"#)
        } else {
            (200, SPENT)
        }
    });
    let reply = adapter(&url).call(&request()).unwrap();
    assert_eq!(reply.text, "");
    assert_eq!(reply.finish_reason.as_deref(), Some("length"));
}

#[test]
fn text_that_was_cut_off_is_not_asked_again() {
    let (url, seen) = serve(None, |_| {
        (
            200,
            r#"{"choices":[{"message":{"content":"Half an"},"finish_reason":"length"}]}"#,
        )
    });
    assert_eq!(adapter(&url).call(&request()).unwrap().text, "Half an");
    assert_eq!(chats(&seen).len(), 1);
}

#[test]
fn thinking_stays_on_when_the_user_asks_for_it() {
    let (url, seen) = serve(Some(r#"{"capabilities":["thinking"]}"#), |_| {
        (
            200,
            r#"{"message":{"content":"Done."},"done_reason":"stop"}"#,
        )
    });
    let local = adapter(&url).with_options(LocalAdapterOptions {
        num_ctx: None,
        think: Some(true),
    });
    assert_eq!(local.call(&request()).unwrap().text, "Done.");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].1.contains(r#""think":true"#));
}
