//! 作品スナップショット・文脈ソース・単一ファイルの決定論的フィンガープリント計算。

use std::path::Path;

use scn_core::Project;
use scn_core::ai;

fn fnv_feed(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    *hash ^= 0x1f;
    *hash = hash.wrapping_mul(0x0100_0000_01b3);
}

/// 作品本文・設定 DB・AI 定義の現在スナップショットに対する決定論的フィンガープリント。
pub fn compute_project_fingerprint(project: &Project) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for f in &project.files {
        fnv_feed(&mut hash, b"file");
        fnv_feed(&mut hash, f.path.as_bytes());
        fnv_feed(&mut hash, f.text.as_bytes());
    }
    for e in &project.bible.entries {
        fnv_feed(&mut hash, b"entry");
        fnv_feed(&mut hash, e.path.as_bytes());
        fnv_feed(&mut hash, e.type_id.as_bytes());
        fnv_feed(&mut hash, e.id.as_bytes());
        fnv_feed(&mut hash, e.body.as_bytes());
        if let Ok(fields_json) = serde_json::to_vec(&e.fields) {
            fnv_feed(&mut hash, &fields_json);
        }
    }
    for t in &project.ai_tasks {
        fnv_feed(&mut hash, b"task");
        if let Ok(task_json) = serde_json::to_vec(t) {
            fnv_feed(&mut hash, &task_json);
        }
    }
    for d in &project.settings.ai {
        fnv_feed(&mut hash, b"ai_decl");
        fnv_feed(&mut hash, d.name.as_bytes());
        fnv_feed(&mut hash, d.provider.as_deref().unwrap_or("").as_bytes());
        fnv_feed(&mut hash, d.base_url.as_deref().unwrap_or("").as_bytes());
        fnv_feed(&mut hash, d.model.as_deref().unwrap_or("").as_bytes());
    }
    for b in &project.settings.broken_ai {
        fnv_feed(&mut hash, b"broken_ai");
        fnv_feed(&mut hash, b.as_bytes());
    }
    format!("proj-{hash:016x}")
}

/// `.cache/summaries.json` を除いた文脈ソース（`concept.md`・`style.md`・`ideas`・`plot`）のフィンガープリント。
pub fn compute_non_summary_sources_fingerprint(sources: &ai::ContextSources) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if let Some(c) = &sources.concept {
        fnv_feed(&mut hash, b"concept");
        fnv_feed(&mut hash, c.as_bytes());
    }
    if let Some(s) = &sources.style {
        fnv_feed(&mut hash, b"style");
        fnv_feed(&mut hash, s.as_bytes());
    }
    for idea in &sources.ideas {
        fnv_feed(&mut hash, b"idea");
        fnv_feed(&mut hash, idea.file.as_bytes());
        fnv_feed(&mut hash, idea.status.as_bytes());
        for tag in &idea.tags {
            fnv_feed(&mut hash, tag.as_bytes());
        }
        fnv_feed(&mut hash, idea.body.as_bytes());
    }
    for syn in &sources.synopses.synopses {
        fnv_feed(&mut hash, b"synopsis");
        fnv_feed(&mut hash, syn.file.as_bytes());
        if let Some(r) = &syn.route {
            fnv_feed(&mut hash, r.as_bytes());
        }
        fnv_feed(&mut hash, syn.body.as_bytes());
    }
    format!("src-{hash:016x}")
}

/// 単一ファイル（`i18n/<lang>.yaml` 等）の内容フィンガープリント（シンボリックリンク拒否・不在は `"missing"`）。
pub fn compute_file_fingerprint(root: &Path, rel: &str) -> Result<String, String> {
    let mut segments = Vec::new();
    for comp in Path::new(rel).components() {
        let std::path::Component::Normal(seg) = comp else {
            return Err(format!("安全でないパス {rel} のため確認できません"));
        };
        segments.push(seg);
    }
    if segments.is_empty() {
        return Err("相対パスが空のため確認できません".to_owned());
    }
    let mut cur = root.to_path_buf();
    let last_idx = segments.len() - 1;
    let mut missing = false;
    for (idx, seg) in segments.into_iter().enumerate() {
        cur.push(seg);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(format!(
                        "{rel}（または途中のフォルダ）がシンボリックリンクのため読めません"
                    ));
                }
                if idx < last_idx && !meta.is_dir() {
                    return Err(format!("{rel} の親パスがフォルダではありません"));
                }
                if idx == last_idx && !meta.file_type().is_file() {
                    return Err(format!("{rel} が通常ファイルではありません"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing = true;
                break;
            }
            Err(e) => return Err(format!("{rel} を確認できません：{e}")),
        }
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if missing {
        fnv_feed(&mut hash, b"missing");
    } else {
        let bytes = std::fs::read(&cur).map_err(|e| format!("{rel} を読めません：{e}"))?;
        fnv_feed(&mut hash, b"present");
        fnv_feed(&mut hash, &bytes);
    }
    Ok(format!("file-{hash:016x}"))
}
