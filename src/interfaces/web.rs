//! Web interface implementation with a lightweight built-in HTTP server.

use crate::config::WebInterfaceConfig;
use crate::core::interface::{EventEmitter, InputHandler, Interface, OutputHandler};
use crate::types::{AppEvent, ChatMessage};
use anyhow::Result;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, mpsc};
use tokio::time::{Duration, sleep};

const INDEX_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>OxideAgent Web</title>
  <style>
    body { font-family: system-ui, sans-serif; margin: 0; background: #0d1117; color: #c9d1d9; }
    .app { display: grid; grid-template-columns: 300px 1fr; min-height: 100vh; }
    .sidebar { border-right: 1px solid #30363d; padding: 12px; }
    .main { display: grid; grid-template-rows: 1fr auto auto; }
    .messages { padding: 12px; overflow: auto; max-height: calc(100vh - 200px); }
    .msg { margin-bottom: 8px; padding: 8px; border-radius: 8px; }
    .user { background: #1f6feb33; }
    .agent { background: #3fb95022; }
    .system { background: #8b949e22; }
    .controls, .input { border-top: 1px solid #30363d; padding: 12px; display: flex; gap: 8px; flex-wrap: wrap; }
    input, button, select { background: #161b22; color: #c9d1d9; border: 1px solid #30363d; border-radius: 6px; padding: 6px 8px; }
    button { cursor: pointer; }
    #prompt { flex: 1; min-width: 320px; }
    .approval { border: 1px solid #d29922; padding: 8px; border-radius: 8px; margin: 8px 0; }
    small { color: #8b949e; }
  </style>
</head>
<body>
<div class="app">
  <aside class="sidebar">
    <h3>OxideAgent Web</h3>
    <small id="sessionName">session: loading...</small>
    <div style="margin-top: 12px;">
      <label>Agent</label>
      <input id="agentName" placeholder="Qwen" />
      <button onclick="switchAgent()">Switch Agent</button>
    </div>
    <div style="margin-top: 12px;">
      <label>Session</label>
      <input id="sessionInput" placeholder="my-session" />
      <button onclick="switchSession()">Switch Session</button>
      <button onclick="listSessions()">List Sessions</button>
    </div>
    <div style="margin-top: 12px;">
      <label>Model</label>
      <input id="modelInput" placeholder="qwen3:4b" />
      <button onclick="switchModel()">Switch Model</button>
    </div>
    <div style="margin-top: 12px;">
      <button onclick="refreshSessions()">Refresh Sessions</button>
    </div>
  </aside>
  <section class="main">
    <div class="messages" id="messages"></div>
    <div class="controls" id="approvals"></div>
    <div class="input">
      <input id="prompt" placeholder="Ask OxideAgent anything" />
      <button onclick="sendPrompt()">Send</button>
    </div>
  </section>
</div>
<script>
const messagesEl = document.getElementById('messages');
const approvalsEl = document.getElementById('approvals');
let pendingToolRequest = null;
let streamBuffer = '';

function appendMessage(kind, text) {
  const el = document.createElement('div');
  el.className = `msg ${kind}`;
  el.textContent = text;
  messagesEl.appendChild(el);
  messagesEl.scrollTop = messagesEl.scrollHeight;
}

async function postEvent(eventPayload) {
  await fetch('/event', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(eventPayload)
  });
}

async function sendPrompt() {
  const input = document.getElementById('prompt');
  const value = input.value.trim();
  if (!value) return;
  appendMessage('user', value);
  input.value = '';
  await postEvent({ UserInput: value });
}

async function switchAgent() {
  const agent = document.getElementById('agentName').value.trim();
  const session = document.getElementById('sessionInput').value.trim() || 'default';
  if (!agent) return;
  await postEvent({ SwitchAgent: [agent, session] });
}

async function switchSession() {
  const session = document.getElementById('sessionInput').value.trim();
  if (!session) return;
  await postEvent({ SwitchSession: session });
}

async function listSessions() {
  await postEvent('ListSessions');
}

async function refreshSessions() {
  await postEvent('RefreshSessions');
}

async function switchModel() {
  const model = document.getElementById('modelInput').value.trim();
  if (!model) return;
  await postEvent({ SwitchModel: model });
}

async function toolDecision(kind) {
  await postEvent({ ToolApproval: kind });
  approvalsEl.innerHTML = '';
  pendingToolRequest = null;
}

function renderApproval(toolRequestPayload) {
  pendingToolRequest = toolRequestPayload;
  approvalsEl.innerHTML = '';
  const wrap = document.createElement('div');
  wrap.className = 'approval';
  wrap.innerHTML = `<div><strong>Tool approval required</strong></div><small>${JSON.stringify(toolRequestPayload)}</small>`;
  const actions = [
    ['Allow', 'Allow'],
    ['Always (global)', 'AlwaysAllow'],
    ['Always (session)', 'AlwaysAllowSession'],
    ['Deny', 'Deny']
  ];
  actions.forEach(([label, kind]) => {
    const b = document.createElement('button');
    b.textContent = label;
    b.onclick = () => toolDecision(kind);
    wrap.appendChild(b);
  });
  approvalsEl.appendChild(wrap);
}

function handleEvent(event) {
  if (event.AgentMessage) {
    appendMessage('agent', event.AgentMessage);
    streamBuffer = '';
    return;
  }
  if (event.AgentStreamChunk) {
    streamBuffer += event.AgentStreamChunk;
    return;
  }
  if (event.AgentStreamEnd !== undefined) {
    if (streamBuffer) appendMessage('agent', streamBuffer);
    streamBuffer = '';
    return;
  }
  if (event.ToolRequest) {
    renderApproval(event.ToolRequest);
    return;
  }
  if (event.Error) {
    appendMessage('system', `Error: ${event.Error}`);
    return;
  }
  if (event.SessionSwitched) {
    document.getElementById('sessionName').textContent = `session: ${event.SessionSwitched}`;
    appendMessage('system', `Switched session to ${event.SessionSwitched}`);
    return;
  }
  if (event.SessionList) {
    appendMessage('system', `Sessions: ${event.SessionList.join(', ')}`);
    return;
  }
  if (event.AgentStatusUpdate) {
    appendMessage('system', `Agent ${event.AgentStatusUpdate[0]}: ${event.AgentStatusUpdate[1]}`);
    return;
  }
  appendMessage('system', `Event: ${JSON.stringify(event)}`);
}

async function init() {
  const session = await fetch('/session').then(r => r.json());
  document.getElementById('sessionName').textContent = `session: ${session.session_name}`;
  (session.session_history || []).forEach(m => appendMessage(m.role === 'user' ? 'user' : 'agent', m.content));

  document.getElementById('prompt').addEventListener('keydown', async (e) => {
    if (e.key === 'Enter') await sendPrompt();
  });

  while (true) {
    try {
      const payload = await fetch('/events/next').then(r => r.json());
      if (payload.event) handleEvent(payload.event);
    } catch (err) {
      appendMessage('system', `Polling error: ${err}`);
      await new Promise(r => setTimeout(r, 1000));
    }
  }
}

init();
</script>
</body>
</html>
"#;

#[derive(Debug, Clone, serde::Serialize)]
struct SessionSnapshot {
    session_name: String,
    session_history: Vec<ChatMessage>,
}

#[derive(Clone)]
struct WebServerState {
    orchestrator_tx: mpsc::Sender<AppEvent>,
    event_queue: Arc<Mutex<VecDeque<AppEvent>>>,
    session_name: String,
    session_history: Vec<ChatMessage>,
}

#[allow(dead_code)]
pub struct WebInterface {
    rx: Option<mpsc::Receiver<AppEvent>>,
    tx: mpsc::Sender<AppEvent>,
    session_name: String,
    session_history: Vec<ChatMessage>,
    config: WebInterfaceConfig,
}

impl WebInterface {
    pub fn new(
        rx: mpsc::Receiver<AppEvent>,
        tx: mpsc::Sender<AppEvent>,
        session_name: String,
        session_history: Vec<ChatMessage>,
        config: WebInterfaceConfig,
    ) -> Self {
        Self {
            rx: Some(rx),
            tx,
            session_name,
            session_history,
            config,
        }
    }

    fn state(&self, event_queue: Arc<Mutex<VecDeque<AppEvent>>>) -> WebServerState {
        WebServerState {
            orchestrator_tx: self.tx.clone(),
            event_queue,
            session_name: self.session_name.clone(),
            session_history: self.session_history.clone(),
        }
    }
}

#[derive(Debug)]
struct ParsedRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

fn content_length(headers: &str) -> usize {
    headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0)
}

fn parse_request(raw: &[u8]) -> Option<ParsedRequest> {
    let header_end = find_header_end(raw)?;
    let header_bytes = &raw[..header_end];
    let headers = String::from_utf8(header_bytes.to_vec()).ok()?;

    let mut lines = headers.lines();
    let first_line = lines.next()?;
    let mut parts = first_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let expected_body_len = content_length(&headers);
    let body = raw
        .get(header_end..header_end.saturating_add(expected_body_len))?
        .to_vec();

    Some(ParsedRequest { method, path, body })
}

fn http_response_with_type(status: &str, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn http_response(status: &str, body: &str) -> String {
    http_response_with_type(status, "application/json", body)
}

async fn pop_event_with_wait(queue: Arc<Mutex<VecDeque<AppEvent>>>) -> Option<AppEvent> {
    for _ in 0..300 {
        let maybe_event = {
            let mut locked = queue.lock().await;
            locked.pop_front()
        };

        if maybe_event.is_some() {
            return maybe_event;
        }

        sleep(Duration::from_millis(100)).await;
    }

    None
}

async fn handle_client(mut stream: TcpStream, state: WebServerState) -> Result<()> {
    let mut buffer = vec![0u8; 1024 * 64];
    let read = stream.read(&mut buffer).await?;
    if read == 0 {
        return Ok(());
    }

    let request = parse_request(&buffer[..read]);
    let Some(request) = request else {
        let response = http_response(
            "400 Bad Request",
            &serde_json::json!({"error":"invalid request"}).to_string(),
        );
        stream.write_all(response.as_bytes()).await?;
        return Ok(());
    };

    let response = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/") => http_response_with_type("200 OK", "text/html; charset=utf-8", INDEX_HTML),
        ("GET", "/health") => {
            http_response("200 OK", &serde_json::json!({"status":"ok"}).to_string())
        }
        ("GET", "/session") => {
            let snapshot = SessionSnapshot {
                session_name: state.session_name.clone(),
                session_history: state.session_history.clone(),
            };
            http_response("200 OK", &serde_json::to_string(&snapshot)?)
        }
        ("GET", "/events/next") => {
            let payload = match pop_event_with_wait(state.event_queue.clone()).await {
                Some(event) => serde_json::json!({"event": event}).to_string(),
                None => serde_json::json!({"event": null}).to_string(),
            };
            http_response("200 OK", &payload)
        }
        ("POST", "/event") => match serde_json::from_slice::<AppEvent>(&request.body) {
            Ok(event) => {
                state.orchestrator_tx.send(event).await?;
                http_response(
                    "202 Accepted",
                    &serde_json::json!({"accepted": true}).to_string(),
                )
            }
            Err(error) => http_response(
                "400 Bad Request",
                &serde_json::json!({"accepted": false, "error": error.to_string()}).to_string(),
            ),
        },
        _ => http_response(
            "404 Not Found",
            &serde_json::json!({"error":"route not found"}).to_string(),
        ),
    };

    stream.write_all(response.as_bytes()).await?;
    Ok(())
}

#[async_trait::async_trait]
impl InputHandler for WebInterface {
    async fn handle_input(&mut self, input: String) -> Result<()> {
        self.tx.send(AppEvent::UserInput(input)).await?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl OutputHandler for WebInterface {
    async fn send_output(&mut self, output: AppEvent) -> Result<()> {
        self.tx.send(output).await?;
        Ok(())
    }
}

impl EventEmitter for WebInterface {
    fn get_event_sender(&self) -> mpsc::Sender<AppEvent> {
        self.tx.clone()
    }

    fn get_event_receiver(&mut self) -> mpsc::Receiver<AppEvent> {
        self.rx.take().unwrap_or_else(|| {
            let (_tx, rx) = mpsc::channel(1);
            rx
        })
    }
}

#[async_trait::async_trait]
impl Interface for WebInterface {
    async fn init(&mut self) -> Result<()> {
        Ok(())
    }

    async fn run(&mut self) -> Result<()> {
        let event_queue = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(mut rx) = self.rx.take() {
            let event_queue_ref = event_queue.clone();
            tokio::spawn(async move {
                while let Some(event) = rx.recv().await {
                    let mut queue = event_queue_ref.lock().await;
                    queue.push_back(event);
                }
            });
        }

        let socket_address: SocketAddr = format!("{}:{}", self.config.host, self.config.port)
            .parse()
            .map_err(|e| anyhow::anyhow!("Invalid web interface socket address: {e}"))?;

        let listener = TcpListener::bind(socket_address).await?;
        let state = self.state(event_queue);

        loop {
            let (stream, _) = listener.accept().await?;
            let connection_state = state.clone();
            tokio::spawn(async move {
                let _ = handle_client(stream, connection_state).await;
            });
        }
    }

    async fn cleanup(&mut self) -> Result<()> {
        Ok(())
    }

    fn get_session_history(&self) -> Vec<ChatMessage> {
        self.session_history.clone()
    }

    fn get_session_name(&self) -> String {
        self.session_name.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{INDEX_HTML, content_length, parse_request};
    use crate::config::WebInterfaceConfig;
    use crate::core::interface::InputHandler;
    use crate::interfaces::web::WebInterface;
    use crate::types::AppEvent;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn handle_input_forwards_user_input_event() {
        let (_orchestrator_tx, interface_rx) = mpsc::channel(8);
        let (interface_tx, mut orchestrator_rx) = mpsc::channel(8);
        let mut interface = WebInterface::new(
            interface_rx,
            interface_tx,
            "session-a".to_string(),
            Vec::new(),
            WebInterfaceConfig::default(),
        );

        interface.handle_input("hello".to_string()).await.unwrap();

        let event = orchestrator_rx.recv().await;
        assert!(matches!(event, Some(AppEvent::UserInput(input)) if input == "hello"));
    }

    #[test]
    fn app_event_roundtrip_json_includes_switching_and_approval_variants() {
        let events = vec![
            AppEvent::SwitchAgent("Qwen".to_string(), "session-a".to_string()),
            AppEvent::SwitchSession("session-b".to_string()),
            AppEvent::SwitchModel("qwen3:8b".to_string()),
            AppEvent::ListSessions,
            AppEvent::RefreshSessions,
            AppEvent::AgentStreamEnd,
        ];

        for event in events {
            let json = serde_json::to_string(&event).unwrap();
            let parsed: AppEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(event, parsed);
        }
    }

    #[test]
    fn index_html_contains_controls() {
        assert!(INDEX_HTML.contains("Switch Session"));
        assert!(INDEX_HTML.contains("Tool approval required"));
        assert!(INDEX_HTML.contains("/events/next"));
    }

    #[test]
    fn parse_request_extracts_content_length_and_body() {
        let raw = b"POST /event HTTP/1.1\r\nHost: localhost\r\nContent-Length: 19\r\n\r\n{\"ListSessions\":{}}";
        let parsed = parse_request(raw).unwrap();

        assert_eq!(parsed.method, "POST");
        assert_eq!(parsed.path, "/event");
        assert_eq!(content_length("Content-Length: 19\r\n"), 19);
        assert_eq!(parsed.body, b"{\"ListSessions\":{}}".to_vec());
    }
}
