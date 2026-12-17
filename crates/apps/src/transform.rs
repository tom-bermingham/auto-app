use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{EdgeKind, ResourceClass};
use auto_core::vault::sha256_hex;
use jaq_core::load::{Arena, File, Loader};
use jaq_core::{Compiler, Ctx, Filter, Native, RcIter};
use jaq_json::Val;
use lru::LruCache;
use parking_lot::Mutex;
use serde_json::{json, Value};
use simd_json::{Node, StaticNode};
use std::fs::{self, File as StdFile};
use std::io::{BufRead, BufReader};
use std::num::NonZeroUsize;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

type CompiledFilter = Arc<Filter<Native<Val>>>;

fn filter_cache() -> &'static Mutex<LruCache<String, CompiledFilter>> {
    static CACHE: OnceLock<Mutex<LruCache<String, CompiledFilter>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(LruCache::new(NonZeroUsize::new(256).unwrap())))
}

pub fn compile_jaq_filter(expr: &str) -> Result<CompiledFilter, AppError> {
    let key = sha256_hex(expr.as_bytes());
    if let Some(cached) = filter_cache().lock().get(&key).cloned() {
        return Ok(cached);
    }

    let program = File {
        code: expr,
        path: (),
    };
    let loader = Loader::new(jaq_std::defs().chain(jaq_json::defs()));
    let arena = Arena::default();
    let modules = loader.load(&arena, program).map_err(|errs| {
        let msgs: Vec<String> = errs
            .into_iter()
            .map(|(f, e)| format!("parse error in '{}': {:?}", f.code, e))
            .collect();
        AppError::Validation(format!("invalid jaq expression: {}", msgs.join("; ")))
    })?;

    let filter = Compiler::default()
        .with_funs(jaq_std::funs().chain(jaq_json::funs()))
        .compile(modules)
        .map_err(|errs| {
            let msgs: Vec<String> = errs
                .into_iter()
                .map(|(_, e)| format!("compile error: {:?}", e))
                .collect();
            AppError::Validation(format!("invalid jaq expression: {}", msgs.join("; ")))
        })?;

    let arc = Arc::new(filter);
    filter_cache().lock().put(key, arc.clone());
    Ok(arc)
}

/// Decode directly into jaq values, without a second serde_json object tree.
/// The parser unescapes strings in place; the staging inputs remain immutable.
#[derive(Default)]
pub struct TransformParser(simd_json::Buffers);

impl TransformParser {
    fn parse(&mut self, raw: &mut [u8]) -> Result<Val, AppError> {
        let tape = simd_json::to_tape_with_buffers(raw, &mut self.0)
            .map_err(|e| AppError::Validation(format!("malformed JSON: {e}")))?;
        decode(&mut tape.0.into_iter(), 0)
    }

    pub fn evaluate(
        &mut self,
        filter: &Filter<Native<Val>>,
        raw: &mut [u8],
        deadline: Instant,
        max_outputs: usize,
    ) -> Result<Vec<Value>, AppError> {
        eval_native(filter, self.parse(raw)?, deadline, max_outputs)
    }
}

fn decode<'a>(nodes: &mut impl Iterator<Item = Node<'a>>, depth: usize) -> Result<Val, AppError> {
    if depth > 128 {
        return Err(AppError::Validation(
            "JSON nesting exceeds 128 levels".into(),
        ));
    }
    let invalid = || AppError::Validation("invalid JSON structure".into());
    Ok(match nodes.next().ok_or_else(invalid)? {
        Node::String(s) => Val::from(s.to_owned()),
        Node::Static(StaticNode::Null) => Val::Null,
        Node::Static(StaticNode::Bool(b)) => Val::Bool(b),
        Node::Static(StaticNode::F64(n)) => Val::Float(n),
        Node::Static(StaticNode::I64(n)) => isize::try_from(n)
            .map(Val::Int)
            .unwrap_or_else(|_| Val::Num(n.to_string().into())),
        Node::Static(StaticNode::U64(n)) => isize::try_from(n)
            .map(Val::Int)
            .unwrap_or_else(|_| Val::Num(n.to_string().into())),
        Node::Array { len, .. } => {
            let mut items = Vec::with_capacity(len);
            for _ in 0..len {
                items.push(decode(nodes, depth + 1)?);
            }
            Val::Arr(items.into())
        }
        Node::Object { len, .. } => Val::obj(
            (0..len)
                .map(|_| {
                    let Some(Node::String(key)) = nodes.next() else {
                        return Err(invalid());
                    };
                    Ok((key.to_owned().into(), decode(nodes, depth + 1)?))
                })
                .collect::<Result<_, AppError>>()?,
        ),
    })
}

/// Evaluate a compiled `jaq` filter on a single JSON Value with a cooperative deadline & output cap.
pub fn eval_jaq_value(
    filter: &Filter<Native<Val>>,
    input: Value,
    deadline: Instant,
    max_outputs: usize,
) -> Result<Vec<Value>, AppError> {
    eval_native(filter, input.into(), deadline, max_outputs)
}

fn eval_native(
    filter: &Filter<Native<Val>>,
    val: Val,
    deadline: Instant,
    max_outputs: usize,
) -> Result<Vec<Value>, AppError> {
    let inputs = RcIter::new(core::iter::empty());
    let ctx = Ctx::new([], &inputs);
    let mut results = Vec::new();

    for item in filter.run((ctx, val)) {
        if Instant::now() > deadline {
            return Err(AppError::Permanent {
                code: "transform_timeout".into(),
                message: "jaq expression exceeded execution time limit".into(),
            });
        }
        if results.len() >= max_outputs {
            return Err(AppError::Validation(format!(
                "jaq expression emitted more than {max_outputs} outputs"
            )));
        }
        match item {
            Ok(v) => results.push(Value::from(v)),
            Err(e) => {
                return Err(AppError::Permanent {
                    code: "transform_runtime_error".into(),
                    message: format!("jaq runtime error: {e}"),
                });
            }
        }
    }
    Ok(results)
}

/// Non-destructive low-priority live preview used by `POST /api/boxes/:id/preview`.
pub fn preview_jaq(
    expr: &str,
    input: Value,
    output_format: &str,
    timeout_ms: u64,
) -> Result<(String, u64), AppError> {
    let t0 = Instant::now();
    let filter = compile_jaq_filter(expr)?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.clamp(50, 5000));
    let vals = eval_jaq_value(&filter, input, deadline, 10_000)?;
    let formatted = format_outputs(&vals, output_format)?;
    Ok((formatted, t0.elapsed().as_micros() as u64))
}

fn format_outputs(vals: &[Value], output_format: &str) -> Result<String, AppError> {
    if vals.is_empty() {
        return Ok(String::new());
    }
    match output_format {
        "raw_text" => {
            let mut out = String::new();
            for (i, v) in vals.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                match v {
                    Value::String(s) => out.push_str(s),
                    other => out.push_str(&other.to_string()),
                }
            }
            Ok(out)
        }
        "jsonl" => {
            let mut out = String::new();
            for v in vals {
                let line = serde_json::to_string(v).map_err(|e| AppError::Permanent {
                    code: "json_encode".into(),
                    message: e.to_string(),
                })?;
                out.push_str(&line);
                out.push('\n');
            }
            Ok(out)
        }
        _ => {
            // Single value -> pretty JSON; multiple emitted values -> JSON array
            if vals.len() == 1 {
                serde_json::to_string_pretty(&vals[0]).map_err(|e| AppError::Permanent {
                    code: "json_encode".into(),
                    message: e.to_string(),
                })
            } else {
                serde_json::to_string_pretty(vals).map_err(|e| AppError::Permanent {
                    code: "json_encode".into(),
                    message: e.to_string(),
                })
            }
        }
    }
}

pub struct TransformDataApp;

#[async_trait]
impl BoxApp for TransformDataApp {
    fn id(&self) -> &'static str {
        "transform_data"
    }

    fn name(&self) -> &'static str {
        "Transform Data"
    }

    fn description(&self) -> &'static str {
        "Native in-process SIMD jaq (jq 1.7) transform engine supporting per-file, multi-input edge-aliased collection joins, streaming JSONL, and raw CSV/XML text output."
    }

    fn resource_class(&self) -> ResourceClass {
        ResourceClass::Cpu
    }

    fn ports(&self) -> PortSpec {
        PortSpec {
            inputs: vec![PortDef {
                name: "in".into(),
                kind: EdgeKind::Data,
                required: true,
                min_edges: 1,
                max_edges: None,
                description: "One or more upstream JSON/JSONL data edges (keyed by edge.alias in collection mode)".into(),
            }],
            outputs: vec![PortDef {
                name: "out".into(),
                kind: EdgeKind::Data,
                required: false,
                min_edges: 0,
                max_edges: None,
                description: "Transformed JSON, JSONL, or raw text (CSV/XML/Markdown) file(s)".into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "expression": { "type": "string", "title": "jaq / jq Expression", "default": "." },
                "mode": { "type": "string", "enum": ["per_file", "collection", "jsonl_stream"], "default": "per_file" },
                "output_format": { "type": "string", "enum": ["json", "jsonl", "raw_text"], "default": "json" },
                "output_filename": { "type": "string", "default": "output.json" },
                "output_media_type": { "type": "string", "default": "application/json" },
                "timeout_ms": { "type": "integer", "default": 5000 }
            },
            "required": ["expression"]
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "expression": ".",
            "mode": "per_file",
            "output_format": "json",
            "output_filename": "output.json",
            "output_media_type": "application/json",
            "timeout_ms": 5000
        })
    }

    fn validate_config(&self, raw: &Value) -> Result<Value, AppError> {
        let expr = raw
            .get("expression")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if expr.is_empty() {
            return Err(AppError::Validation(
                "transform_data requires a non-empty 'expression'".into(),
            ));
        }
        compile_jaq_filter(expr)?;
        Ok(raw.clone())
    }

    async fn execute(&self, ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        let expr = ctx
            .config
            .get("expression")
            .and_then(|v| v.as_str())
            .unwrap_or(".")
            .to_string();
        let mode = ctx
            .config
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("per_file")
            .to_string();
        let output_format = ctx
            .config
            .get("output_format")
            .and_then(|v| v.as_str())
            .unwrap_or("json")
            .to_string();
        let output_filename = ctx
            .config
            .get("output_filename")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("output.json")
            .to_string();
        let output_mime = ctx
            .config
            .get("output_media_type")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| match output_format.as_str() {
                "jsonl" => "application/x-ndjson".to_string(),
                "raw_text" => "text/plain".to_string(),
                _ => "application/json".to_string(),
            });
        let timeout_ms = ctx
            .config
            .get("timeout_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(5000)
            .clamp(50, 60_000);

        let filter = compile_jaq_filter(&expr)?;
        let deadline = || Instant::now() + Duration::from_millis(timeout_ms);

        let mut staged_files = Vec::new();

        let csv = ctx.config["input_format"] == "csv";
        match mode.as_str() {
            "collection" => {
                let deadline = deadline();
                // Edge-aliased collection: { "<edge_alias>": { "<filename>": <json>, ... }, ... }
                let mut total_bytes = 0u64;
                let max_collection_bytes = 64 * 1024 * 1024u64;
                let mut inputs = Vec::new();

                for inp in ctx.inputs {
                    if !((csv && inp.file.display_name.ends_with(".csv"))
                        || inp.file.media_type.contains("json")
                        || inp.file.display_name.ends_with(".json"))
                    {
                        continue;
                    }
                    total_bytes += inp.file.byte_size as u64;
                    if total_bytes > max_collection_bytes {
                        return Err(AppError::Validation(
                            "collection mode exceeded 64 MB total input limit".into(),
                        ));
                    }
                    inputs.push((
                        inp.edge_alias.clone(),
                        inp.file.display_name.clone(),
                        inp.abs_path.clone(),
                    ));
                }

                let f_clone = filter.clone();
                let fmt_clone = output_format.clone();
                let formatted = tokio::task::spawn_blocking(move || -> Result<String, AppError> {
                    let mut parser = TransformParser::default();
                    let mut root = std::collections::BTreeMap::new();
                    for (alias, name, path) in inputs {
                        let mut raw = fs::read(path).map_err(|e| AppError::Permanent {
                            code: "input_read".into(),
                            message: e.to_string(),
                        })?;
                        if csv && name.ends_with(".csv") {
                            raw = serde_json::to_vec(
                                &auto_core::views::csv_rows(&raw)
                                    .map_err(|e| AppError::Validation(e.to_string()))?,
                            )
                            .map_err(|e| AppError::Validation(e.to_string()))?;
                        }
                        let doc = parser
                            .parse(&mut raw)
                            .map_err(|e| AppError::Validation(format!("'{name}': {e}")))?;
                        root.entry(alias)
                            .or_insert_with(Vec::new)
                            .push((name.into(), doc));
                    }
                    let root = Val::obj(
                        root.into_iter()
                            .map(|(k, v)| (k.into(), Val::obj(v.into_iter().collect())))
                            .collect(),
                    );
                    let vals = eval_native(&f_clone, root, deadline, 50_000)?;
                    format_outputs(&vals, &fmt_clone)
                })
                .await
                .map_err(|e| AppError::Permanent {
                    code: "cpu_join".into(),
                    message: e.to_string(),
                })??;

                if !formatted.is_empty() {
                    let sf = ctx
                        .staging
                        .write_bytes(&output_filename, Some(&output_mime), formatted.as_bytes())
                        .map_err(|e| AppError::Permanent {
                            code: "staging_write".into(),
                            message: e.to_string(),
                        })?;
                    staged_files.push(sf);
                }
            }
            "jsonl_stream" => {
                for (idx, inp) in ctx.inputs.iter().enumerate() {
                    let deadline = deadline();
                    if ctx.cancel.is_cancelled() {
                        return Err(AppError::Cancelled);
                    }
                    let out_fname = if ctx.inputs.len() == 1 {
                        output_filename.clone()
                    } else {
                        format!("p{idx}_{}", inp.file.display_name)
                    };
                    let mut writer = None;

                    let file = StdFile::open(&inp.abs_path).map_err(|e| AppError::Permanent {
                        code: "input_open".into(),
                        message: e.to_string(),
                    })?;
                    let reader = BufReader::with_capacity(64 * 1024, file);
                    let mut emitted = 0u64;
                    let mut skipped = 0u64;

                    let mut parser = TransformParser::default();
                    for (line_no, line_res) in reader.split(b'\n').enumerate() {
                        if ctx.cancel.is_cancelled() {
                            return Err(AppError::Cancelled);
                        }
                        if Instant::now() > deadline {
                            return Err(AppError::Permanent {
                                code: "transform_timeout".into(),
                                message: format!(
                                    "jsonl_stream exceeded {timeout_ms}ms at line {line_no}"
                                ),
                            });
                        }
                        let mut line = line_res.map_err(|e| AppError::Permanent {
                            code: "read_line".into(),
                            message: e.to_string(),
                        })?;
                        if line.iter().all(u8::is_ascii_whitespace) {
                            continue;
                        }
                        let doc = parser.parse(&mut line).map_err(|e| {
                            AppError::Validation(format!(
                                "malformed JSONL line {} in '{}': {e}",
                                line_no + 1,
                                inp.file.display_name
                            ))
                        })?;
                        let vals = eval_native(&filter, doc, deadline, 1000)?;
                        if vals.is_empty() {
                            skipped += 1;
                            continue;
                        }
                        let writer = match &mut writer {
                            Some(w) => w,
                            None => writer.insert(
                                ctx.staging
                                    .begin_file(&out_fname, Some(&output_mime))
                                    .map_err(|e| AppError::Permanent {
                                        code: "staging_open".into(),
                                        message: e.to_string(),
                                    })?,
                            ),
                        };
                        for v in vals {
                            let s = if output_format == "raw_text" {
                                match v {
                                    Value::String(s) => s,
                                    other => other.to_string(),
                                }
                            } else {
                                serde_json::to_string(&v).map_err(|e| AppError::Permanent {
                                    code: "json_encode".into(),
                                    message: e.to_string(),
                                })?
                            };
                            writer
                                .write_chunk(s.as_bytes())
                                .map_err(|e| AppError::Validation(e.to_string()))?;
                            writer
                                .write_chunk(b"\n")
                                .map_err(|e| AppError::Validation(e.to_string()))?;
                            emitted += 1;
                        }
                    }

                    ctx.stream
                        .emit(
                            StreamChunkKind::Status,
                            format!("jsonl_stream: emitted {emitted} records, skipped {skipped}"),
                        )
                        .await;
                    if let Some(writer) = writer {
                        staged_files.push(writer.finish().map_err(|e| AppError::Permanent {
                            code: "staging_finish".into(),
                            message: e.to_string(),
                        })?);
                    }
                }
            }
            _ => {
                // `per_file` mode
                let json_inputs: Vec<&InputFileHandle> = ctx
                    .inputs
                    .iter()
                    .filter(|i| {
                        (csv && i.file.display_name.ends_with(".csv"))
                            || i.file.media_type.contains("json")
                            || i.file.display_name.ends_with(".json")
                    })
                    .collect();

                for (idx, inp) in json_inputs.iter().enumerate() {
                    let deadline = deadline();
                    if ctx.cancel.is_cancelled() {
                        return Err(AppError::Cancelled);
                    }
                    let path = inp.abs_path.clone();
                    let name = inp.file.display_name.clone();
                    let f_clone = filter.clone();
                    let fmt_clone = output_format.clone();
                    let formatted =
                        tokio::task::spawn_blocking(move || -> Result<String, AppError> {
                            let mut raw = fs::read(path).map_err(|e| AppError::Permanent {
                                code: "input_read".into(),
                                message: e.to_string(),
                            })?;
                            if csv && name.ends_with(".csv") {
                                raw = serde_json::to_vec(
                                    &auto_core::views::csv_rows(&raw)
                                        .map_err(|e| AppError::Validation(e.to_string()))?,
                                )
                                .map_err(|e| AppError::Validation(e.to_string()))?;
                            }
                            let doc = TransformParser::default()
                                .parse(&mut raw)
                                .map_err(|e| AppError::Validation(format!("'{name}': {e}")))?;
                            let vals = eval_native(&f_clone, doc, deadline, 50_000)?;
                            format_outputs(&vals, &fmt_clone)
                        })
                        .await
                        .map_err(|e| AppError::Permanent {
                            code: "cpu_join".into(),
                            message: e.to_string(),
                        })??;

                    if !formatted.is_empty() {
                        let fname = if json_inputs.len() == 1 {
                            output_filename.clone()
                        } else if let Some((stem, ext)) = output_filename.rsplit_once('.') {
                            format!("{stem}_{idx}.{ext}")
                        } else {
                            format!("{output_filename}_{idx}")
                        };
                        let sf = ctx
                            .staging
                            .write_bytes(&fname, Some(&output_mime), formatted.as_bytes())
                            .map_err(|e| AppError::Permanent {
                                code: "staging_write".into(),
                                message: e.to_string(),
                            })?;
                        staged_files.push(sf);
                    }
                }
            }
        }

        Ok(AppOutput {
            staged_files,
            ai: AiTelemetry::default(),
            publication: None,
            clear_asset_drafts: false,
            cache_write: None,
        })
    }
}
