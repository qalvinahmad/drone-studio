//! Server MCP (Model Context Protocol), transport Streamable HTTP di `/mcp`.
//!
//! Hanya menjawab POST JSON-RPC dengan `application/json`; tidak ada aliran
//! dari server, jadi GET dan DELETE dijawab 405. Penjaga di `server.rs` sudah
//! menolak host asing, origin situs lain, dan perubahan dari luar komputer ini.
//!
//! `drone-studio mcp` menjembatani klien yang hanya mengenal stdio ke server
//! HTTP yang sedang berjalan.

use super::tools::{self, Caller};
use crate::server::S;
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::sync::Arc;

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const READ_ONLY: [&str; 4] = ["list_projects", "get_project", "get_show", "get_live_status"];

const INSTRUCTIONS: &str = "Drone Studio designs drone light shows. Use these tools to read and edit projects and scenes. \
Every edit is recomputed and validated; read `safe` and `issues` in each result and report them. \
These tools cannot fly or command drones: flying is done by the operator in the app.";

fn tool_list() -> Value {
    let tools: Vec<Value> = tools::definitions()
        .into_iter()
        .map(|d| {
            let name = d["name"].as_str().unwrap_or("").to_string();
            let ro = READ_ONLY.contains(&name.as_str());
            json!({
                "name": name,
                "description": d["description"],
                "inputSchema": d["input_schema"],
                "annotations": { "readOnlyHint": ro, "destructiveHint": name == "remove_scene", "openWorldHint": false },
            })
        })
        .collect();
    json!({ "tools": tools })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Satu pesan JSON-RPC. `None` untuk notifikasi dan balasan.
pub async fn handle(app: &Arc<crate::server::App>, m: &Value) -> Option<Value> {
    let Some(method) = m.get("method").and_then(Value::as_str) else {
        // Balasan dari klien (kita tidak pernah bertanya) atau pesan rusak.
        return m.get("id").filter(|_| m.get("result").is_none() && m.get("error").is_none()).map(|id| error(id.clone(), -32600, "Invalid Request"));
    };
    let id = m.get("id").cloned()?; // notifikasi: tidak dijawab
    let params = m.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let version = if VERSIONS.contains(&asked) { asked } else { VERSIONS[1] };
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "drone-studio", "title": "Drone Studio", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => tool_list(),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            if !tools::definitions().iter().any(|d| d["name"] == name) {
                return Some(error(id, -32602, &format!("Unknown tool: {name}")));
            }
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match tools::call(app, name, &args, Caller::Mcp).await {
                Ok(v) => json!({ "content": [{ "type": "text", "text": v.to_string() }], "isError": false }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            }
        }
        "resources/list" => json!({ "resources": [] }),
        "prompts/list" => json!({ "prompts": [] }),
        _ => return Some(error(id, -32601, &format!("Method not found: {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

pub async fn post(State(a): S, body: Bytes) -> Response {
    let Ok(m) = serde_json::from_slice::<Value>(&body) else {
        return Json(error(Value::Null, -32700, "Parse error")).into_response();
    };
    match &m {
        Value::Array(batch) => {
            let mut out = vec![];
            for m in batch {
                out.extend(handle(&a, m).await);
            }
            if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(Value::Array(out)).into_response() }
        }
        _ => match handle(&a, &m).await {
            Some(r) => Json(r).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        },
    }
}

/// Tidak ada aliran SSE dari server dan tidak ada sesi untuk ditutup.
pub async fn stream() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

/// `drone-studio mcp`: stdin/stdout ⇄ `http://127.0.0.1:<port>/mcp`.
pub fn bridge(port: u16) -> anyhow::Result<()> {
    use std::io::{BufRead, Write};
    let url = format!("http://127.0.0.1:{port}/mcp");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(900)))
        .build()
        .into();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let id = serde_json::from_str::<Value>(&line).ok().and_then(|v| v.get("id").cloned());
        let reply = match agent.post(&url).header("content-type", "application/json").header("accept", "application/json").send(line.as_bytes()) {
            Ok(r) if r.status() == 202 => None,
            Ok(mut r) => Some(r.body_mut().read_to_string().unwrap_or_default()),
            Err(e) => id.map(|id| {
                error(id, -32000, &format!("Drone Studio tidak berjalan di port {port} ({e}). Buka aplikasinya dulu.")).to_string()
            }),
        };
        if let Some(r) = reply.filter(|r| !r.trim().is_empty()) {
            writeln!(out, "{}", r.trim())?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_list_uses_mcp_field_names() {
        let l = tool_list();
        let t = &l["tools"][0];
        assert!(t["inputSchema"].is_object());
        assert!(t.get("input_schema").is_none());
        assert!(l["tools"].as_array().unwrap().iter().all(|t| t["name"] != "launch"));
    }
}
