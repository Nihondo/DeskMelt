use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, Write};

const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];
const LATEST_PROTOCOL_VERSION: &str = "2025-11-25";

const ERR_PARSE: i64 = -32700;
const ERR_INVALID_REQUEST: i64 = -32600;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_INTERNAL: i64 = -32603;

/// Definition of a single MCP tool returned in `tools/list`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Value>,
}

/// Content item in a `tools/call` response.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ToolContent {
    Text {
        text: String,
    },
    Image {
        data: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

/// Result returned by a `McpHandler::call_tool` implementation.
#[derive(Debug, Clone)]
pub struct ToolOutcome {
    pub content: Vec<ToolContent>,
    pub is_error: bool,
}

impl ToolOutcome {
    /// Successful plain-text result.
    pub fn ok_text(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent::Text { text: text.into() }],
            is_error: false,
        }
    }

    /// Successful JSON-serialized text result.
    pub fn ok_json<T: Serialize>(value: &T) -> Self {
        match serde_json::to_string_pretty(value) {
            Ok(text) => Self::ok_text(text),
            Err(err) => Self::error(format!("failed to serialize tool response: {err}")),
        }
    }

    /// Successful result combining JSON metadata and a PNG image attachment.
    pub fn ok_json_and_png<T: Serialize>(meta: &T, png_base64: String) -> Self {
        match serde_json::to_string_pretty(meta) {
            Ok(text) => Self {
                content: vec![
                    ToolContent::Text { text },
                    ToolContent::Image {
                        data: png_base64,
                        mime_type: "image/png".to_string(),
                    },
                ],
                is_error: false,
            },
            Err(err) => Self::error(format!("failed to serialize tool metadata: {err}")),
        }
    }

    /// Tool-level error returned with `isError: true`.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent::Text {
                text: message.into(),
            }],
            is_error: true,
        }
    }
}

/// Backend interface plugged into the MCP JSON-RPC stdio server.
pub trait McpHandler {
    fn server_name(&self) -> &str;
    fn server_version(&self) -> &str;
    fn instructions(&self) -> Option<&str> {
        None
    }
    fn list_tools(&self) -> Vec<ToolDefinition>;
    fn call_tool(&mut self, name: &str, arguments: Value) -> ToolOutcome;
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    jsonrpc: String,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitializeParams {
    #[serde(default)]
    protocol_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CallToolParams {
    name: String,
    #[serde(default)]
    arguments: Option<Value>,
}

/// Runs the newline-delimited JSON-RPC 2.0 loop until EOF or I/O error.
pub fn serve_stdio<R: BufRead, W: Write, H: McpHandler>(
    reader: R,
    mut writer: W,
    handler: &mut H,
) -> std::io::Result<()> {
    for line_res in reader.lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(response) = handle_line(trimmed, handler) {
            serde_json::to_writer(&mut writer, &response).map_err(std::io::Error::other)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}

/// Handles a single JSON-RPC line; returns `None` for notifications.
pub fn handle_line<H: McpHandler>(line: &str, handler: &mut H) -> Option<Value> {
    let raw: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(err) => return Some(error_response(Value::Null, ERR_PARSE, format!("parse error: {err}"))),
    };

    if !raw.is_object() {
        return Some(error_response(
            Value::Null,
            ERR_INVALID_REQUEST,
            "request must be a JSON object",
        ));
    }

    let req: JsonRpcRequest = match serde_json::from_value(raw.clone()) {
        Ok(r) => r,
        Err(err) => {
            let id = raw.get("id").cloned().unwrap_or(Value::Null);
            return Some(error_response(
                id,
                ERR_INVALID_REQUEST,
                format!("invalid request: {err}"),
            ));
        }
    };

    if req.jsonrpc != "2.0" {
        let id = req.id.unwrap_or(Value::Null);
        return Some(error_response(
            id,
            ERR_INVALID_REQUEST,
            "jsonrpc must be \"2.0\"",
        ));
    }

    // Notifications omit `id` and expect no reply.
    let id = req.id?;

    if !matches!(id, Value::String(_) | Value::Number(_)) {
        return Some(error_response(
            Value::Null,
            ERR_INVALID_REQUEST,
            "request id must be a string or number",
        ));
    }

    let response = match req.method.as_str() {
        "initialize" => handle_initialize(id, req.params, handler),
        "ping" => ok_response(id, json!({})),
        "tools/list" => ok_response(id, json!({ "tools": handler.list_tools() })),
        "tools/call" => handle_call_tool(id, req.params, handler),
        "resources/list" => ok_response(id, json!({ "resources": [] })),
        "prompts/list" => ok_response(id, json!({ "prompts": [] })),
        other => error_response(id, ERR_METHOD_NOT_FOUND, format!("method not found: {other}")),
    };

    Some(response)
}

fn handle_initialize<H: McpHandler>(id: Value, params: Value, handler: &H) -> Value {
    let parsed: InitializeParams = if params.is_null() {
        InitializeParams {
            protocol_version: None,
        }
    } else {
        match serde_json::from_value(params) {
            Ok(p) => p,
            Err(err) => {
                return error_response(
                    id,
                    ERR_INVALID_PARAMS,
                    format!("invalid initialize params: {err}"),
                )
            }
        }
    };

    let negotiated = parsed
        .protocol_version
        .as_deref()
        .and_then(|requested| {
            SUPPORTED_PROTOCOL_VERSIONS
                .iter()
                .copied()
                .find(|&v| v == requested)
        })
        .unwrap_or(LATEST_PROTOCOL_VERSION);

    let mut result = json!({
        "protocolVersion": negotiated,
        "capabilities": {
            "tools": {
                "listChanged": false
            }
        },
        "serverInfo": {
            "name": handler.server_name(),
            "version": handler.server_version()
        }
    });
    if let Some(instructions) = handler.instructions() {
        result["instructions"] = Value::String(instructions.to_string());
    }
    ok_response(id, result)
}

fn handle_call_tool<H: McpHandler>(id: Value, params: Value, handler: &mut H) -> Value {
    let call: CallToolParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(err) => {
            return error_response(
                id,
                ERR_INVALID_PARAMS,
                format!("invalid tools/call params: {err}"),
            )
        }
    };
    let args = match call.arguments {
        None | Some(Value::Null) => json!({}),
        Some(v) if v.is_object() => v,
        Some(_) => {
            return error_response(
                id,
                ERR_INVALID_PARAMS,
                "tools/call arguments must be an object",
            )
        }
    };

    let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handler.call_tool(&call.name, args)
    })) {
        Ok(o) => o,
        Err(_) => return error_response(id, ERR_INTERNAL, "tool execution panicked"),
    };

    ok_response(
        id,
        json!({
            "content": outcome.content,
            "isError": outcome.is_error
        }),
    )
}

fn ok_response(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn error_response(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct DummyHandler;

    impl McpHandler for DummyHandler {
        fn server_name(&self) -> &str {
            "deskmelt-mcp"
        }

        fn server_version(&self) -> &str {
            "0.1.0"
        }

        fn list_tools(&self) -> Vec<ToolDefinition> {
            vec![ToolDefinition {
                name: "echo",
                description: "Echo input",
                input_schema: json!({
                    "type": "object",
                    "properties": { "msg": { "type": "string" } },
                    "required": ["msg"]
                }),
                annotations: None,
            }]
        }

        fn call_tool(&mut self, name: &str, arguments: Value) -> ToolOutcome {
            match name {
                "echo" => ToolOutcome::ok_text(
                    arguments["msg"].as_str().unwrap_or_default().to_string(),
                ),
                "shot" => ToolOutcome::ok_json_and_png(&json!({"w": 1}), "AAAA".to_string()),
                "fail" => ToolOutcome::error("boom"),
                _ => ToolOutcome::error("unknown tool"),
            }
        }
    }

    #[test]
    fn initialize_ping_tools_and_notification() {
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"echo","arguments":{"msg":"hi"}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"shot","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"fail","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":7,"method":"unknown/method"}"#,
        ]
        .join("\n");

        let mut output = Vec::new();
        let mut handler = DummyHandler;
        serve_stdio(Cursor::new(input.as_bytes()), &mut output, &mut handler).unwrap();

        let text = String::from_utf8(output).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        // Notification produced no response, so 7 lines out of 8 messages.
        assert_eq!(lines.len(), 7);
        assert_eq!(lines[0]["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(lines[1]["id"], 2);
        assert_eq!(lines[1]["result"], json!({}));
        assert_eq!(lines[2]["result"]["tools"][0]["name"], "echo");
        assert_eq!(lines[3]["result"]["isError"], false);
        assert_eq!(lines[3]["result"]["content"][0]["text"], "hi");
        assert_eq!(lines[4]["result"]["content"][1]["type"], "image");
        assert_eq!(lines[4]["result"]["content"][1]["mimeType"], "image/png");
        assert_eq!(lines[5]["result"]["isError"], true);
        assert_eq!(lines[6]["error"]["code"], ERR_METHOD_NOT_FOUND);
    }

    #[test]
    fn parse_error_returns_jsonrpc_error() {
        let mut handler = DummyHandler;
        let res = handle_line("{bad", &mut handler).unwrap();
        assert_eq!(res["error"]["code"], ERR_PARSE);
    }
}
