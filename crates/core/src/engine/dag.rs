use crate::error::{CoreError, CoreResult};
use crate::model::{Edge, FileRecord};
use std::collections::{HashMap, HashSet, VecDeque};

/// Convert any human box name into a clean identifier slug usable in templates and `jaq` keys.
pub fn slugify_alias(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_underscore = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_underscore = false;
        } else if !last_underscore && !out.is_empty() {
            out.push('_');
            last_underscore = true;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "input".to_string()
    } else if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("n_{trimmed}")
    } else {
        trimmed
    }
}

/// Generate a unique alias among `existing` aliases on the destination box.
pub fn unique_edge_alias(desired: &str, existing: &HashSet<String>) -> String {
    let base = slugify_alias(desired);
    if !existing.contains(&base) {
        return base;
    }
    for i in 2..1000 {
        let cand = format!("{base}_{i}");
        if !existing.contains(&cand) {
            return cand;
        }
    }
    format!("{base}_{}", crate::new_ulid().to_lowercase())
}

/// Strict DAG validation across ALL active edges (both `data` and `trigger`).
/// Rejects self-loops and any directed cycle that would be created by adding `(src -> dst)`.
pub fn validate_no_cycle(
    existing_edges: &[Edge],
    new_source_box_id: &str,
    new_dest_box_id: &str,
) -> CoreResult<()> {
    if new_source_box_id == new_dest_box_id {
        return Err(CoreError::CycleDetected(
            "self-loop edge is not permitted in a DAG".into(),
        ));
    }

    // Build adjacency list and check if `new_source_box_id` is reachable from `new_dest_box_id`.
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in existing_edges {
        if e.deleted_at.is_none() {
            adj.entry(e.source_box_id.as_str())
                .or_default()
                .push(e.dest_box_id.as_str());
        }
    }

    let mut visited: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    visited.insert(new_dest_box_id);
    queue.push_back(new_dest_box_id);

    while let Some(curr) = queue.pop_front() {
        if let Some(neighbors) = adj.get(curr) {
            for &next in neighbors {
                if next == new_source_box_id {
                    return Err(CoreError::CycleDetected(format!(
                        "adding edge {} -> {} would create a directed cycle",
                        new_source_box_id, new_dest_box_id
                    )));
                }
                if visited.insert(next) {
                    queue.push_back(next);
                }
            }
        }
    }

    Ok(())
}

/// Match a file against optional filename glob and media_type prefix filter on a data edge.
pub fn file_matches_edge_filter(
    file: &FileRecord,
    filename_filter: Option<&str>,
    media_type_filter: Option<&str>,
) -> bool {
    if let Some(pat) = filename_filter {
        let pat = pat.trim();
        if !pat.is_empty() && pat != "*" {
            match glob::Pattern::new(pat) {
                Ok(p) => {
                    if !p.matches(&file.display_name) {
                        return false;
                    }
                }
                Err(_) => {
                    if !file.display_name.contains(pat) {
                        return false;
                    }
                }
            }
        }
    }

    if let Some(mt) = media_type_filter {
        let mt = mt.trim();
        if !mt.is_empty() && mt != "*/*" && mt != "*" {
            if let Some(prefix) = mt.strip_suffix("/*") {
                if !file.media_type.starts_with(&format!("{prefix}/")) {
                    return false;
                }
            } else if file.media_type != mt {
                return false;
            }
        }
    }

    true
}
