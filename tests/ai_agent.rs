//! Agen AI di aplikasi melawan tiruan Messages API lokal.
//!
//! Yang diuji: bentuk permintaan, putaran alat sungguhan terhadap proyek,
//! hasil alat yang dikirim balik, dan riwayat yang hanya ditambah (blok
//! `thinking` dikembalikan persis). Yang TIDAK diuji: perilaku model Claude
//! yang sebenarnya; itu butuh kunci API dan biaya.

use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
use drone_studio::server::{App, serve};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Seen = Arc<Mutex<Vec<(HeaderMap, Value)>>>;

async fn messages(State(seen): State<Seen>, h: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
    let n = {
        let mut s = seen.lock().unwrap();
        s.push((h, body));
        s.len()
    };
    let (stop, content) = if n == 1 {
        (
            "tool_use",
            json!([
                { "type": "thinking", "thinking": "", "signature": "sig-abc" },
                { "type": "text", "text": "Saya tambahkan cincin." },
                { "type": "tool_use", "id": "toolu_1", "name": "add_scene",
                  "input": { "scene": { "name": "Cincin uji", "shape": { "type": "ring" }, "altitude": 55 } } },
                { "type": "tool_use", "id": "toolu_2", "name": "remove_scene", "input": { "scene_id": "tidak-ada" } }
            ]),
        )
    } else {
        ("end_turn", json!([{ "type": "text", "text": format!("Jawaban {n}.") }]))
    };
    Json(json!({
        "id": format!("msg_{n}"), "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "stop_reason": stop, "content": content, "usage": { "input_tokens": 1, "output_tokens": 1 }
    }))
}

fn call(url: &str, body: Option<Value>) -> Value {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let mut r = match body {
        Some(b) => agent.post(url).send_json(b).unwrap(),
        None => agent.post(url).send_empty().unwrap(),
    };
    r.body_mut().read_json().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_runs_tools_and_keeps_history_append_only() {
    let seen: Seen = Default::default();
    let mock = Router::new().route("/v1/messages", post(messages)).with_state(seen.clone());
    let ml = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_url = format!("http://127.0.0.1:{}", ml.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(ml, mock).await.unwrap() });
    // Nilai uji untuk tiruan lokal; tidak ada permintaan yang keluar dari komputer ini.
    unsafe {
        std::env::set_var("ANTHROPIC_API_KEY", "test-key-local-mock");
        std::env::set_var("DRONE_STUDIO_API_URL", &mock_url);
    }

    let dir = std::env::temp_dir().join(format!("ds-ai-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let app = App::new(dir.clone()).unwrap();
    let al = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", al.local_addr().unwrap().port());
    tokio::spawn(serve(app, al));

    let b = base.clone();
    let (first, second) = tokio::task::spawn_blocking(move || {
        let list: Value = ureq::get(&format!("{b}/api/projects")).call().unwrap().body_mut().read_json().unwrap();
        let id = list[0]["id"].as_str().unwrap().to_string();
        call(&format!("{b}/api/projects/{id}"), None);
        let first = call(&format!("{b}/api/ai"), Some(json!({ "conversation": null, "text": "Tambah cincin", "images": [] })));
        let conv = first["conversation"].as_str().unwrap().to_string();
        let second = call(&format!("{b}/api/ai"), Some(json!({ "conversation": conv, "text": "Terima kasih", "images": [] })));
        (first, second)
    })
    .await
    .unwrap();

    // Jawaban untuk antarmuka.
    assert_eq!(first["actions"][0]["tool"], "add_scene");
    assert_eq!(first["actions"][0]["ok"], true);
    assert!(first["actions"][0]["safe"].is_boolean());
    assert_eq!(first["actions"][1]["ok"], false, "babak yang tidak ada harus jadi galat alat, bukan galat permintaan");
    assert_eq!(first["changed"], true);
    assert!(first["project"]["scenes"].as_array().unwrap().iter().any(|s| s["name"] == "Cincin uji"));
    assert!(first["reply"].as_str().unwrap().contains("Saya tambahkan cincin."));
    assert!(first["reply"].as_str().unwrap().contains("Jawaban 2."));
    assert_eq!(second["changed"], false);

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    let (h, req) = &seen[0];
    assert_eq!(h["x-api-key"], "test-key-local-mock");
    assert_eq!(h["anthropic-version"], "2026-10-21");
    assert_eq!(req["model"], "claude-opus-5-5");
    assert_eq!(req["thinking"]["type"], "adaptive");
    assert!(req.get("temperature").is_none());
    let names: Vec<&str> = req["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"add_scene"));
    assert!(!names.iter().any(|n| ["launch", "takeoff", "land", "arm", "start"].contains(n)), "tidak boleh ada alat terbang: {names:?}");

    // Permintaan kedua: user, assistant (persis seperti yang dikirim tiruan), hasil alat.
    let m1 = seen[1].1["messages"].as_array().unwrap();
    assert_eq!(m1.len(), 3);
    assert_eq!(m1[1]["content"][0], json!({ "type": "thinking", "thinking": "", "signature": "sig-abc" }));
    let results = m1[2]["content"].as_array().unwrap();
    assert_eq!(results.len(), 2, "semua hasil alat dalam satu pesan");
    assert_eq!(results[0]["tool_use_id"], "toolu_1");
    assert_eq!(results[0]["is_error"], false);
    assert_eq!(results[1]["tool_use_id"], "toolu_2");
    assert_eq!(results[1]["is_error"], true);
    let summary: Value = serde_json::from_str(results[0]["content"].as_str().unwrap()).unwrap();
    assert!(summary["safe"].is_boolean() && summary["issues"].is_array());

    // Percakapan berikutnya hanya menambah di ujung.
    let m2 = seen[2].1["messages"].as_array().unwrap();
    assert_eq!(m2.len(), 5);
    assert_eq!(&m2[..3], &m1[..]);
    assert_eq!(m2[3]["role"], "assistant");
    assert_eq!(m2[4]["content"][0]["text"], "Terima kasih");
    let _ = std::fs::remove_dir_all(&dir);
}
