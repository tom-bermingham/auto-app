use auto_core::{
    db::queries as q,
    error::{CoreError, CoreResult},
    fs_store::FileStore,
    model::{AssetDraft, EdgeKind, FanInPolicy, Project},
};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
const LEASES: &str = include_str!("../../../../examples/leases.csv");
const CONVERT: &str = r#".names["stations.json"] as $names | [.levels["readings.json"][] | {name:$names[.station], m:(.cm / 100)}]"#;
const FILTER: &str =
    r#"[.[]|select((.market=="NYC" or .market=="Albany") and .status=="active")] "#;
fn asset(c: &Connection, fs: &FileStore, b: &str, n: &str, s: &str) -> CoreResult<()> {
    let (id, rel_path, mut w) = fs.begin_draft_file(b, n, None)?;
    w.write_chunk(s.as_bytes())?;
    let f = w.finish()?;
    q::upsert_asset_draft(
        c,
        &AssetDraft {
            id,
            box_id: b.into(),
            display_name: n.into(),
            op: "upsert".into(),
            media_type: f.media_type,
            byte_size: f.byte_size as i64,
            sha256: f.sha256,
            rel_path,
            meta_json: None,
            uploaded_by: None,
            created_at: auto_core::now_ms(),
        },
    )?;
    Ok(())
}
pub fn create(c: &Connection, fs: &FileStore, name: &str, example: &str) -> CoreResult<Project> {
    if name.trim().is_empty() || name.len() > 200 {
        return Err(CoreError::Validation("Enter a project name".into()));
    }
    let slug = crate::state::slugify_name(name);
    let slug = if q::get_project(c, &slug)?.is_some() {
        format!("{slug}-{}", auto_core::new_ulid()[19..].to_lowercase())
    } else {
        slug
    };
    let p = q::create_project(c, name, &slug, None)?;
    c.execute(
        "INSERT INTO project_state(project_id,paused) VALUES(?1,0)",
        [&p.id],
    )?;
    let tool = |name: &str, app: &str, x: f64, y: f64, cfg: Value| -> CoreResult<String> {
        Ok(
            q::create_box(c, &p.id, name, app, 1, &cfg, x, y, FanInPolicy::Fifo)?
                .0
                .id,
        )
    };
    let wire = |src: &str, dest: &str, alias: &str, file: &str| -> CoreResult<()> {
        q::create_edge(
            c,
            &p.id,
            src,
            "out",
            dest,
            "in",
            EdgeKind::Data,
            Some(alias),
            Some(file),
            None,
        )?;
        Ok(())
    };
    let publish = |src: &str, slot: &str, file: &str, review: bool| -> CoreResult<()> {
        let mut from = src.to_owned();
        if review {
            let r = tool(
                "Review",
                "input_form",
                310.,
                0.,
                json!({"fields":[],"review":true,"slot":slot,"allow_files":false,"passthrough_upstream":true}),
            )?;
            wire(src, &r, "candidate", file)?;
            from = r;
        }
        let dest = tool(
            if review {
                "Publish approved file"
            } else {
                "River feed"
            },
            "publish_files",
            if review { 665. } else { 370. },
            0.,
            json!({"mode":"stable","slots":[{"slot_name":slot,"source_filter":file}],"require_review":review,"display":if review {Value::Null}else{json!({"row_key":"name","row_id":"Mill Bridge","field":"m","label":"Mill Bridge"})}}),
        )?;
        // A sample has a dedicated, local publication so its offline fixture works immediately.
        c.execute("UPDATE boxes SET enabled=1 WHERE id=?", [&dest])?;
        wire(&from, &dest, "result", file)
    };
    let mut tests = json!([]);
    let mut items = json!([]);
    let brief = match example {
        "" => "Describe who needs the result, what should happen and how you will verify it.",
        "river-levels" => {
            let a = tool("Stations", "asset_table", -407., -160., json!({"rows":[]}))?;
            let names = json!({"103":"North Weir","207":"Mill Bridge","321":"Lock 12"});
            asset(c, fs, &a, "stations.json", &names.to_string())?;
            let b = tool(
                "Gauge readings",
                "fetch_data",
                -407.,
                130.,
                json!({"display":{"row_key":"station","row_id":"207","field":"cm","label":"Mill Bridge"},"url":"fixture:readings","output_filename":"readings.json","responses":[[{"station":"103","cm":61},{"station":"207","cm":92}],[{"station":"103","cm":64},{"station":"207","cm":"offline"}],[{"station":"103","cm":63},{"station":"207","cm":96}]]}),
            )?;
            let t = tool(
                "Convert",
                "transform_data",
                -20.,
                0.,
                json!({"display":{"row_key":"name","row_id":"Mill Bridge","field":"m","label":"Mill Bridge"},"expression":CONVERT,"mode":"collection","output_filename":"levels.json","inputs":{"names":{"trigger":"reference"}}}),
            )?;
            wire(&a, &t, "names", "stations.json")?;
            wire(&b, &t, "levels", "readings.json")?;
            publish(&t, "river.json", "levels.json", false)?;
            tests = json!([{"name":"Mill Bridge in metres","box_id":t,"input":{"names":{"stations.json":names},"levels":{"readings.json":[{"station":"207","cm":92}]}},"expected":[{"name":"Mill Bridge","m":0.92}]}]);
            "These are sample readings saved on this computer. Run Stations once to load stations.json. Run Gauge readings three times, waiting for each result. Mill Bridge should show 0.92 m, hold that publication through an offline reading and recover to 0.96 m. Inspect the middle failure on the time ruler."
        }
        "lease-offers" => {
            let a = tool("Lease offers", "asset_table", -490., 0., json!({"rows":[]}))?;
            asset(c, fs, &a, "leases.csv", LEASES)?;
            let view = json!({"box":a,"file":"leases.csv","row_key":"id","default_role":"viewer","items":[{"kind":"chart","field":"market"},{"kind":"highlight","field":"expires_at","days":3},{"kind":"table"}]});
            c.execute(
                "INSERT INTO views VALUES(?1,'regional','Regional Operations',?2,1)",
                params![p.id, view.to_string()],
            )?;
            let t = tool(
                "New York leases",
                "transform_data",
                -92.,
                0.,
                json!({"input_format":"csv","expression":format!(r#"{FILTER}| (["id","model","market","monthly","expires_at"], (.[] | [.id,.model,.market,.monthly,.expires_at])) | @csv"#),"output_filename":"offers.csv","output_format":"raw_text","output_media_type":"text/csv"}),
            )?;
            wire(&a, &t, "leases", "leases.csv")?;
            publish(&t, "offers.csv", "offers.csv", true)?;
            let timer = tool(
                "Weekdays at eight",
                "timer",
                -490.,
                -248.,
                json!({"calendar":{"zone":"America/New_York","time":"08:00:00","weekdays":[1,2,3,4,5]}}),
            )?;
            q::create_edge(
                c,
                &p.id,
                &timer,
                "tick",
                &a,
                "trigger",
                EdgeKind::Trigger,
                Some("morning"),
                None,
                None,
            )?;
            items = json!([{"key":"source","question":"Where will fresh offers come from?","capability":"timer"}]);
            "Use the sample leases.csv. New York means the state. Keep active NYC and Albany offers. Hold unknown markets for investigation. Expect IDs 1, 2 and 3. Review before publication. The weekday timer remains disabled until a live source is chosen."
        }
        "inventory-check" => {
            let mut ids = vec![];
            for (name, file, quantity, y) in [
                ("Warehouse receipts", "receipts.json", 31, -145.),
                ("Inventory counts", "counts.json", 29, 140.),
            ] {
                let b = tool(name, "asset_table", -490., y, json!({"rows":[]}))?;
                asset(
                    c,
                    fs,
                    &b,
                    file,
                    &json!({"warehouse_date":"NYC/2026-12-16","quantity":quantity}).to_string(),
                )?;
                ids.push(b)
            }
            let t = tool(
                "Discrepancies",
                "transform_data",
                -76.,
                0.,
                json!({"mode":"collection","expression":r#".counts["counts.json"] as $a | .receipts["receipts.json"] as $b | ["warehouse_date","difference"], (if $a.quantity!=$b.quantity then [$a.warehouse_date,($a.quantity-$b.quantity)] else empty end) | @csv"#,"output_filename":"stock.csv","output_format":"raw_text","output_media_type":"text/csv","inputs":{"counts":{"resolution":"matching"},"receipts":{"resolution":"matching","trigger":"reference"}},"matching":{"key":"warehouse_date","ttl_ms":86400000,"late":"new_bucket"}}),
            )?;
            wire(&ids[0], &t, "receipts", "receipts.json")?;
            wire(&ids[1], &t, "counts", "counts.json")?;
            publish(&t, "stock.csv", "stock.csv", true)?;
            let stock = json!({"source":format!("asset:{}/counts.json",ids[1]),"row_key":"warehouse_date","evaluator":"jaq-1","items":[
                {"key":"counted","kind":"table","label":"Counted","select":"delivery","select_field":"warehouse_date"},
                {"key":"received","kind":"table","label":"Received","source":format!("asset:{}/receipts.json",ids[0]),"row_key":"warehouse_date","filter":"$selection.delivery == null or .warehouse_date == $selection.delivery"}]});
            c.execute(
                "INSERT INTO views VALUES(?1,'warehouse','Stock check',?2,1)",
                params![p.id, stock.to_string()],
            )?;
            "Run Warehouse receipts and Inventory counts. Only the same warehouse and business date may be compared. Investigate a difference of two units before approving stock.csv."
        }
        _ => return Err(CoreError::NotFound("sample".into())),
    };
    c.execute(
        "INSERT OR REPLACE INTO briefs VALUES(?,?,?,?)",
        params![
            p.id,
            format!("# {name}\n\n{brief}\n"),
            tests.to_string(),
            items.to_string()
        ],
    )?;
    Ok(q::get_project(c, &p.id)?.unwrap())
}
