use crate::state::slugify_name;
use auto_core::db::queries;
use auto_core::db::Database;
use auto_core::error::CoreResult;
use auto_core::model::{EdgeKind, FanInPolicy, Project};
use serde::Serialize;
use serde_json::json;

#[derive(Debug, Clone, Serialize)]
pub struct StarterTemplate {
    pub slug: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub description: &'static str,
    pub box_count: usize,
}

pub fn list_templates() -> Vec<StarterTemplate> {
    vec![
        StarterTemplate {
            slug: "asset-offer-feed",
            name: "Asset Library + Offer Feed",
            subtitle: "Files & Table -> Publish -> Transform -> Stable JSON Feed",
            description: "Upload arbitrary files (images, PDFs, binaries), map metadata rows in a lookup table, publish assets at public URLs, join manifest.json + table.json via native jaq, and publish a stable JSON feed.",
            box_count: 4,
        },
        StarterTemplate {
            slug: "ai-research-hitl",
            name: "AI Research & HITL Brief",
            subtitle: "Input Form -> AI Search -> Human Approval -> AI Synthesis -> Publish",
            description: "Submit a research topic from canvas or /f/:token, stream live AI web search with citations, pause for human review/approval, synthesize an executive brief, and publish at a stable link.",
            box_count: 5,
        },
        StarterTemplate {
            slug: "subms-scheduled-pipeline",
            name: "Sub-ms Scheduled Pipeline",
            subtitle: "Timer -> Input / Fetch -> Transform Data -> Publish Files",
            description: "Deterministic UTC Timer triggers data ingestion, runs sub-millisecond in-process jaq transforms with live preview, and publishes versioned & stable outputs.",
            box_count: 4,
        },
    ]
}

pub async fn instantiate_template(
    db: &Database,
    slug: &str,
    custom_name: Option<&str>,
) -> CoreResult<Project> {
    let slug_s = slug.to_string();
    let cname = custom_name.map(|s| s.to_string());
    db.write(move |conn| {
        let slug = slug_s.as_str();
        let custom_name = cname.as_deref();
        let make_unique_slug = |base: &str| -> CoreResult<String> {
            let s = slugify_name(base);
            if queries::get_project(conn, &s)?.is_some() {
                Ok(format!("{s}-{}", &auto_core::new_ulid()[20..].to_lowercase()))
            } else {
                Ok(s)
            }
        };

        match slug {
            "asset-offer-feed" => {
                let name = custom_name.unwrap_or("Asset Library + Offer Feed");
                let pslug = make_unique_slug(name)?;
                let proj = queries::create_project(conn, name, &pslug, Some(7))?;

                let (b1, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Offer Assets & Table",
                    "asset_table",
                    1,
                    &json!({
                        "columns": [
                            { "name": "offer_id", "type": "string", "required": true },
                            { "name": "title", "type": "string", "required": true },
                            { "name": "hero_asset", "type": "file_ref", "required": false },
                            { "name": "price_usd", "type": "number", "required": false },
                            { "name": "active", "type": "boolean", "required": false }
                        ],
                        "rows": [
                            { "offer_id": "OFF-101", "title": "Starter Automation Pack", "hero_asset": "", "price_usd": 49, "active": true },
                            { "offer_id": "OFF-102", "title": "Enterprise Node License", "hero_asset": "", "price_usd": 299, "active": true }
                        ]
                    }),
                    -420.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b2, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Publish Assets CDN",
                    "publish_files",
                    1,
                    &json!({
                        "mode": "directory",
                        "include_filter": "*",
                        "exclude_filter": "table.json",
                        "passthrough_files": "table.json",
                        "collision_policy": "error"
                    }),
                    -110.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b3, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Build Offer Feed JSON",
                    "transform_data",
                    1,
                    &json!({
                        "mode": "collection",
                        "output_format": "json",
                        "output_filename": "offers_feed.json",
                        "output_media_type": "application/json",
                        "expression": ".pub as $feed | { generated_at: $feed[\"manifest.json\"].published_at, offers: [$feed[\"table.json\"].rows[] | select(.active != false) | .hero_asset as $name | . + { asset_url: ($feed[\"manifest.json\"].files[$name]?.url? // null) }] }"
                    }),
                    200.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b4, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Public Feed Endpoint",
                    "publish_files",
                    1,
                    &json!({
                        "mode": "stable",
                        "include_filter": "*.json",
                        "slots": [
                            { "slot_name": "offers.json", "source_filter": "offers_feed.json", "content_disposition": "inline" }
                        ]
                    }),
                    510.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                queries::create_edge(conn, &proj.id, &b1.id, "out", &b2.id, "in", EdgeKind::Data, Some("assets"), None, None)?;
                queries::create_edge(conn, &proj.id, &b2.id, "manifest", &b3.id, "in", EdgeKind::Data, Some("pub"), None, None)?;
                queries::create_edge(conn, &proj.id, &b3.id, "out", &b4.id, "in", EdgeKind::Data, Some("feed"), None, None)?;
                Ok(proj)
            }

            "ai-research-hitl" => {
                let name = custom_name.unwrap_or("AI Research & HITL Brief");
                let pslug = make_unique_slug(name)?;
                let proj = queries::create_project(conn, name, &pslug, Some(7))?;

                let (b1, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Research Topic",
                    "input_form",
                    1,
                    &json!({
                        "title": "Submit Research Topic",
                        "description": "Enter a topic to investigate with live cited web search.",
                        "fields": [
                            { "name": "topic", "label": "Topic", "type": "text", "required": true, "default": "Rust WebGL2 spatial rendering architectures" },
                            { "name": "audience", "label": "Target Audience", "type": "select", "options": ["Engineering", "Executive", "Product"], "default": "Engineering" }
                        ],
                        "allow_files": true,
                        "max_files": 5
                    }),
                    -540.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b2, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Live Web Search",
                    "ai_search",
                    1,
                    &json!({
                        "provider": "openrouter","reasoning_effort":"minimal",
                        "model": "meta/muse-ember-1.1",
                        "api_key_secret": "OPENROUTER_API_KEY",
                        "query_template": "Deep technical analysis of: {{inputs.topic}}",
                        "system_prompt": "Provide authoritative, cited findings tailored for {{inputs.audience}}.",
                        "search_depth": "balanced",
                        "max_sources": 8,
                        "cache_ttl_seconds": 3600
                    }),
                    -240.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b3, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Human Review Gate",
                    "input_form",
                    1,
                    &json!({
                        "title": "Approve Research Findings",
                        "description": "Review upstream synthesis.md before generating the final public brief.",
                        "fields": [
                            { "name": "approved", "label": "Approved", "type": "boolean", "default": true },
                            { "name": "editorial_notes", "label": "Editorial Notes", "type": "textarea", "required": false }
                        ],
                        "allow_files": false,
                        "passthrough_upstream": true
                    }),
                    60.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b4, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Synthesize Executive Brief",
                    "ai_prompt",
                    1,
                    &json!({
                        "provider": "openrouter","reasoning_effort":"minimal",
                        "model": "meta/muse-ember-1.1",
                        "api_key_secret": "OPENROUTER_API_KEY",
                        "system_prompt": "Write a crisp, high-signal markdown brief preserving all citations.",
                        "user_prompt_template": "Editorial notes: {{inputs.review.editorial_notes}}\nSynthesize the attached search results into a clear executive brief.",
                        "attach_inputs": "multimodal_auto",
                        "output_mode": "markdown",
                        "output_filename": "brief.md"
                    }),
                    360.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b5, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Publish Brief",
                    "publish_files",
                    1,
                    &json!({
                        "mode": "stable",
                        "include_filter": "*.md",
                        "slots": [
                            { "slot_name": "brief.md", "source_filter": "brief.md", "content_disposition": "inline" }
                        ]
                    }),
                    660.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                queries::create_edge(conn, &proj.id, &b1.id, "out", &b2.id, "in", EdgeKind::Data, Some("topic"), None, None)?;
                queries::create_edge(conn, &proj.id, &b2.id, "out", &b3.id, "in", EdgeKind::Data, Some("research"), None, None)?;
                queries::create_edge(conn, &proj.id, &b3.id, "out", &b4.id, "in", EdgeKind::Data, Some("review"), None, None)?;
                queries::create_edge(conn, &proj.id, &b4.id, "out", &b5.id, "in", EdgeKind::Data, Some("brief"), None, None)?;
                Ok(proj)
            }

            "subms-scheduled-pipeline" => {
                let name = custom_name.unwrap_or("Sub-ms Scheduled Pipeline");
                let pslug = make_unique_slug(name)?;
                let proj = queries::create_project(conn, name, &pslug, Some(7))?;

                let (b1, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "15m UTC Heartbeat",
                    "timer",
                    1,
                    &json!({
                        "enabled": false,
                        "interval_seconds": 900,
                        "offset_seconds": 0,
                        "misfire_policy": "coalesce",
                        "max_replay_ticks": 5
                    }),
                    -420.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b2, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Payload Seed",
                    "input_form",
                    1,
                    &json!({
                        "title": "Seed Telemetry Payload",
                        "fields": [
                            { "name": "service", "label": "Service", "type": "text", "default": "auto-engine" },
                            { "name": "region", "label": "Region", "type": "text", "default": "nyc-1" },
                            { "name": "score", "label": "Health Score", "type": "number", "default": 99.9 }
                        ],
                        "allow_files": false
                    }),
                    -120.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b3, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Normalize & Score (jaq)",
                    "transform_data",
                    1,
                    &json!({
                        "mode": "per_file",
                        "output_format": "json",
                        "output_filename": "normalized.json",
                        "expression": "{ service: (.service // \"unknown\"), region: (.region // \"local\"), score: (.score // 100), status: (if (.score // 100) >= 95 then \"optimal\" else \"degraded\" end) }"
                    }),
                    180.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                let (b4, _) = queries::create_box(
                    conn,
                    &proj.id,
                    "Publish Snapshot",
                    "publish_files",
                    1,
                    &json!({
                        "mode": "directory",
                        "include_filter": "*.json"
                    }),
                    480.0,
                    -40.0,
                    FanInPolicy::Fifo,
                )?;

                queries::create_edge(conn, &proj.id, &b1.id, "tick", &b2.id, "trigger", EdgeKind::Trigger, Some("tick"), None, None)?;
                queries::create_edge(conn, &proj.id, &b2.id, "out", &b3.id, "in", EdgeKind::Data, Some("seed"), None, None)?;
                queries::create_edge(conn, &proj.id, &b3.id, "out", &b4.id, "in", EdgeKind::Data, Some("norm"), None, None)?;
                Ok(proj)
            }
            _=>Err(auto_core::error::CoreError::NotFound("unknown starter template".into()))
        }
    })
    .await
}
