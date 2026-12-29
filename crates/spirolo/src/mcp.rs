//! MCP's newline-delimited JSON-RPC stdio transport; analysis stays in process.

// `StatusInput` has no fields, and serde's derive expands that to an enum without variants.
// An `allow` on the struct does not reach the derive's output.
#![allow(clippy::empty_enums)]

use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{json, Value};

/// Serve until `input` ends. `output` receives only newline-delimited JSON-RPC messages; the
/// command passes stdin and stdout.
pub(crate) fn serve(input: impl BufRead, mut output: impl Write) -> u8 {
    for line in input.split(b'\n') {
        let response = match line {
            Ok(line) if line.iter().all(u8::is_ascii_whitespace) => None,
            Ok(line) => serde_json::from_slice::<Value>(&line).map_or_else(
                |_| Some(error(&Value::Null, -32700, "Parse error")),
                |request| {
                    // A panic fails this request alone: the hook has printed it to stderr, the
                    // client gets an internal error, and the session reads the next line.
                    std::panic::catch_unwind(|| respond(&request)).unwrap_or_else(|_| {
                        Some(error(
                            &request["id"],
                            -32603,
                            "Internal error: spirolo failed on this request",
                        ))
                    })
                },
            ),
            Err(error) => {
                eprintln!("spirolo mcp: cannot read stdin: {error}");
                return super::EXIT_ERROR;
            }
        };
        if let Some(response) = response {
            if let Err(error) = writeln!(output, "{response}").and_then(|()| output.flush()) {
                if error.kind() == std::io::ErrorKind::BrokenPipe {
                    return super::EXIT_OK;
                }
                eprintln!("spirolo mcp: cannot write stdout: {error}");
                return super::EXIT_ERROR;
            }
        }
    }
    super::EXIT_OK
}

fn respond(request: &Value) -> Option<Value> {
    let valid_id = request
        .get("id")
        .is_none_or(|id| id.is_null() || id.is_string() || id.is_i64() || id.is_u64());
    if request["jsonrpc"] != "2.0" || !request["method"].is_string() || !valid_id {
        let id = if valid_id {
            request["id"].clone()
        } else {
            Value::Null
        };
        return Some(error(&id, -32600, "Invalid Request"));
    }
    let id = request.get("id")?.clone();
    let protocol = request["params"]["protocolVersion"]
        .as_str()
        .filter(|version| matches!(*version, "2024-11-05" | "2025-03-26" | "2025-06-18"))
        .unwrap_or("2025-06-18");
    let result = match request["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion":protocol, "capabilities":{"tools":{}},
            "serverInfo":{"name":"spirolo", "version":super::VERSION}
        }),
        Some("tools/list") => json!({"tools":tools()}),
        Some("ping") => json!({}),
        Some("tools/call") => match call(&request["params"]) {
            Ok(result) => result,
            Err(message) => return Some(error(&id, -32602, &message)),
        },
        _ => return Some(error(&id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0", "id":id, "result":result}))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckInput {
    #[serde(alias = "path")]
    root: Option<PathBuf>,
    config: Option<PathBuf>,
    rule: Option<String>,
    /// Every rule's findings, as `check --all`; otherwise only those of rules shown by default.
    #[serde(default)]
    all: bool,
    /// The document without the model's tables, as `check --findings-only`.
    #[serde(default)]
    findings_only: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RootInput {
    #[serde(alias = "path")]
    root: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExplainInput {
    #[serde(alias = "path")]
    root: Option<PathBuf>,
    query: String,
    config: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImpactInput {
    #[serde(alias = "path")]
    root: Option<PathBuf>,
    files: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusInput {}

fn call(params: &Value) -> Result<Value, String> {
    let name = params["name"].as_str().ok_or("expected a tool name")?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let rendered = match name {
        "check" => {
            let input: CheckInput = serde_json::from_value(arguments).map_err(|e| e.to_string())?;
            check(&input)
        }
        "explain" => {
            let input: ExplainInput =
                serde_json::from_value(arguments).map_err(|e| e.to_string())?;
            explain(&input)
        }
        "impact" => {
            let input: ImpactInput =
                serde_json::from_value(arguments).map_err(|e| e.to_string())?;
            impact(&input)
        }
        "list" => {
            let input: RootInput = serde_json::from_value(arguments).map_err(|e| e.to_string())?;
            list(&input)
        }
        "rule_status" => {
            let _: StatusInput = serde_json::from_value(arguments).map_err(|e| e.to_string())?;
            Ok(spirolo_rules::status::json().to_owned())
        }
        _ => return Err(format!("unknown tool '{name}'")),
    };
    Ok(match rendered {
        Ok(text) => json!({"content":[{"type":"text", "text":text}]}),
        Err(message) => json!({"isError":true, "content":[{"type":"text", "text":message}]}),
    })
}

fn list(input: &RootInput) -> Result<String, String> {
    let (model, _) = super::build_list(input.root.as_deref())?;
    Ok(spirolo_report::to_json(&model))
}

fn impact(input: &ImpactInput) -> Result<String, String> {
    let root = super::resolve_root(input.root.as_deref())?;
    let (impact, model) = super::build_impact(&root, &input.files);
    Ok(spirolo_report::impact_to_json(&impact, &model))
}

fn explain(input: &ExplainInput) -> Result<String, String> {
    super::render_explain(&super::ExplainArgs {
        query: input.query.clone(),
        path: input.root.clone(),
        config: input.config.clone(),
        format: super::ExplainFormat::Json,
    })
}

fn check(input: &CheckInput) -> Result<String, String> {
    super::render_check(
        &super::CheckArgs {
            path: input.root.clone(),
            format: super::Format::Json,
            agent: false,
            findings_only: input.findings_only,
            config: input.config.clone(),
            rule: input.rule.clone(),
            all: input.all,
            fail_on_stale_baseline: false,
            churn: None,
        },
        None,
        false,
    )
    .map(|(rendered, _)| rendered)
}

fn tools() -> Value {
    let root = json!({"type":"string", "description":"Project root; defaults to the server's current directory."});
    json!([
        {"name":"check", "description":"Run enabled rules; return check --format json, only rules shown by default unless all is true. Each finding carries rule_status, its rule's measured verdict (PASS, UNADJUDICATED, INSUFFICIENT, SKIPPED, UNMEASURED, FAIL or DROPPED). Set findings_only to true when you want the findings and not every module and test case, which are most of the result on a large project.",
         "inputSchema":{"type":"object", "properties":{"root":root,"config":{"type":"string"},"rule":{"type":"string"},"all":{"type":"boolean"},
            "findings_only":{"type":"boolean", "description":"Return only schema_version, findings, diagnostics and gates, each unchanged; false by default."}}}},
        {"name":"explain", "description":"Explain a finding id or rule name; return explain --format json.",
         "inputSchema":{"type":"object", "properties":{"root":root,"query":{"type":"string"},"config":{"type":"string"}}, "required":["query"]}},
        {"name":"impact", "description":"Rank tests reached by changed files; return impact --format json.",
         "inputSchema":{"type":"object", "properties":{"root":root,"files":{"type":"array","items":{"type":"string"}}}, "required":["files"]}},
        {"name":"list", "description":"Enumerate the test graph; return list --format json.",
         "inputSchema":{"type":"object", "properties":{"root":root}}},
        {"name":"rule_status", "description":"Return the embedded measurement table as rule-status --format json.",
         "inputSchema":{"type":"object", "properties":{}}}
    ])
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code, "message":message}})
}

#[cfg(test)]
mod tests {
    use std::io::{self, BufReader, ErrorKind, Read, Write};

    use serde_json::{json, Value};

    use super::serve;

    const INITIALIZE: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n";

    /// Serve `input` in process; return the exit code and every line written, parsed.
    fn run(input: &[u8]) -> (u8, Vec<Value>) {
        let mut output = Vec::new();
        let code = serve(input, &mut output);
        let lines = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (code, lines)
    }

    /// A reader or a writer whose every call fails with this kind of error.
    struct Fails(ErrorKind);

    impl Read for Fails {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
    }

    impl Write for Fails {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(self.0.into())
        }
    }

    /// A writer that keeps what it is given and counts the bytes its last `flush` pushed out.
    #[derive(Default)]
    struct Flushed {
        written: Vec<u8>,
        flushed: usize,
    }

    impl Write for Flushed {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.written.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushed = self.written.len();
            Ok(())
        }
    }

    #[test]
    fn initialize_is_answered_on_one_line() {
        let mut output = Vec::new();
        serve(INITIALIZE, &mut output);
        let text = String::from_utf8(output).unwrap();
        assert!(text.ends_with('\n'), "{text}");
        assert_eq!(text.matches('\n').count(), 1, "{text}");
        let response: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(response["id"], 1);
        assert_eq!(response["result"]["serverInfo"]["name"], "spirolo");
    }

    #[test]
    fn a_blank_line_is_ignored_and_the_next_request_answered() {
        let (_, lines) = run(b" \t\r\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n");
        assert_eq!(lines, [json!({"jsonrpc":"2.0", "id":2, "result":{}})]);
    }

    #[test]
    fn a_line_that_is_not_utf8_gets_a_parse_error_and_the_next_request_answered() {
        let (_, lines) =
            run(b"{\"id\":\"\xff\"}\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n");
        assert_eq!(
            lines,
            [
                json!({"jsonrpc":"2.0", "id":null, "error":{"code":-32700, "message":"Parse error"}}),
                json!({"jsonrpc":"2.0", "id":3, "result":{}}),
            ]
        );
    }

    #[test]
    fn a_request_with_a_null_id_is_answered() {
        let (_, lines) = run(b"{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"ping\"}\n");
        assert_eq!(lines, [json!({"jsonrpc":"2.0", "id":null, "result":{}})]);
    }

    #[test]
    fn serve_returns_0_when_its_input_ends() {
        let (code, lines) = run(b"{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"ping\"}\n");
        assert_eq!((code, lines.len()), (0, 1));
    }

    #[test]
    fn a_reader_that_fails_makes_serve_return_2() {
        let code = serve(BufReader::new(Fails(ErrorKind::Other)), Vec::new());
        assert_eq!(code, 2);
    }

    #[test]
    fn a_writer_with_a_broken_pipe_makes_serve_return_0() {
        assert_eq!(serve(INITIALIZE, Fails(ErrorKind::BrokenPipe)), 0);
    }

    #[test]
    fn a_writer_that_fails_otherwise_makes_serve_return_2() {
        assert_eq!(serve(INITIALIZE, Fails(ErrorKind::Other)), 2);
    }

    #[test]
    fn an_answer_is_flushed_once_written() {
        // A client waits for each answer, so `serve` cannot leave one in a buffered writer.
        let mut output = Flushed::default();
        serve(INITIALIZE, &mut output);
        assert!(output.flushed > 0);
        assert_eq!(output.flushed, output.written.len());
    }
}
