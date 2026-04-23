# Web Interface Guide

This document explains how to run and extend OxideAgent's built-in web interface.

## Run the web interface

```bash
cargo run -- --interface web
```

By default it binds to `127.0.0.1:8080`.

Open: `http://127.0.0.1:8080/`

## What the web UI supports

- Chat input (`UserInput`)
- Streamed output rendering (`AgentStreamChunk` + `AgentStreamEnd`)
- Tool approval actions:
  - Allow once
  - Always allow globally
  - Always allow for session
  - Deny
- Session workflows:
  - Switch session
  - List/refresh sessions
- Agent and model switching actions
- Session history bootstrap on load

## Configuration

`OxideConfig` supports optional transport config sections.

```toml
interface = "Web"

[web]
host = "127.0.0.1"
port = 8080
enable_cors = false
max_payload_bytes = 1048576
```

## HTTP endpoints

- `GET /` - Browser client (HTML + JS)
- `GET /health` - Health check
- `GET /session` - Session snapshot
- `GET /events/next` - Long-poll next outbound event
- `POST /event` - Submit an `AppEvent` command as JSON

## Event payload examples

Send a message:

```json
{"UserInput":"Hello"}
```

Switch session:

```json
{"SwitchSession":"project-a"}
```

Switch agent:

```json
{"SwitchAgent":["Qwen","project-a"]}
```

Approve tool once:

```json
{"ToolApproval":"Allow"}
```

## Updating the interface

### Add a new UI action

1. Add the UI control in `INDEX_HTML` (button/input).
2. Emit the corresponding `AppEvent` via `POST /event`.
3. Update `handleEvent(...)` in the JS client if there is a new event rendering path.
4. Add/extend Rust tests in `src/interfaces/web.rs`.

### Add a new backend route

1. Extend `handle_client(...)` route matching.
2. Return response with `http_response(...)` / `http_response_with_type(...)`.
3. Add parser/route tests.

### Add a new cross-interface feature

1. Add the event/behavior in core/orchestrator.
2. Expose it via `AppEvent`.
3. Wire it in TUI and Web handlers for parity.
4. Update docs (`README.md` + this guide).
